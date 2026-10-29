//! Cluster derivation (media-graph M2, docs/spec/media-graph.md §3.3).
//!
//! The agent returns **seeds only** (D3); this module turns the seed set into
//! deterministic clusters: pairwise cosine edges within the seed set, union-find
//! components, and a first-match-wins label cascade. Every step is a closed
//! function of the staged data — no clock, no RNG, no LLM — so the output is
//! table-testable (§3.3 determinism + §7).

use chrono::{DateTime, Datelike, Utc};
use sqlx::QueryBuilder;

use crate::models::PHOTO_LIST_COLUMNS;
use crate::services::agent_search::{dot_product_simd, fetch_blobs};
use crate::AppState;

/// EDGE_SIM — the cosine edge threshold for the derivation graph (spec §3.3).
/// Sits above the hard semantic floor 0.15 (`agent_search::KNN_SIM_FLOOR`,
/// which retrieval already applies): only clearly-related photos reinforce
/// each other. Named constant per spec §10, tuned only by test evidence.
pub const EDGE_SIM: f32 = 0.28;

/// MAX_CLUSTERS — legibility cap (spec §3.3): beyond this, keep the largest
/// and emit one aggregated pseudo-cluster so nothing is silently dropped.
pub const MAX_CLUSTERS: usize = 16;

/// A derived cluster: the agent-facing shape of spec §3.6 (`{id, label,
/// seed_ids}`); `hubs`, when attached, is the persistence-time top-3 summary
/// (§3.6 persistence payload).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Cluster {
    pub id: String,
    pub label: String,
    pub seed_ids: Vec<i64>,
}

/// One graph hub summary, shared by derivation and the expansion endpoint
/// (spec §3.5 hubs / §3.6 persistence `hubs: [{hub,label,members}]`). The
/// persisted payload picks `hub`/`label`/`members` explicitly; `member_ids`
/// feeds the expansion endpoint's photo→hub edge set (§3.5 step 2).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct HubSummary {
    /// Vocabulary id: `person:{id}` | `event:{id}` | `place:{city}_{cc}`.
    pub hub: String,
    pub label: String,
    pub members: usize,
    /// Photo ids (ascending) carrying this hub within the queried universe.
    pub member_ids: Vec<i64>,
    /// Geographic hint for place hubs (smallest member id's coordinates).
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

/// snake - URL/JSON-safe snake_case fragment used in composite node ids
/// (`place:{city}_{cc}`): lowercase, non-alphanumerics folded to `_`,
/// runs collapsed, trimmed.
pub fn snake(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash {
            out.push('_');
            prev_dash = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// photo_node_id - `p:{id}` (spec §3.5 id discipline).
pub fn photo_node_id(id: i64) -> String {
    format!("p:{id}")
}

/// person_node_id - `person:{id}` (spec §3.5 id discipline).
pub fn person_node_id(id: i64) -> String {
    format!("person:{id}")
}

/// event_node_id - `event:{id}` (spec §3.5 id discipline).
pub fn event_node_id(id: i64) -> String {
    format!("event:{id}")
}

/// place_node_id - `place:{city}_{cc}` in snake_case (spec §3.5: URL/JSON
/// safe composite of normalized city and country code).
pub fn place_node_id(city: &str, country: &str) -> String {
    format!("place:{}_{}", snake(city), snake(country))
}

/// A staged photos projection used for hub math and labels — the fields the
/// derivation cascade reads, plus what hubs need to attribute members.
#[derive(Debug, Clone)]
struct SeedRow {
    id: i64,
    city: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    date_taken: Option<DateTime<Utc>>,
    event_id: Option<i64>,
    ai_summary: Option<String>,
    auto_tags: Option<String>,
}

async fn load_seed_rows(state: &AppState, ids: &[i64]) -> Vec<SeedRow> {
    if ids.is_empty() {
        return vec![];
    }
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(&format!(
        "SELECT {PHOTO_LIST_COLUMNS} FROM photos WHERE is_trash = 0 AND is_locked = 0 AND id IN ("
    ));
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(*id);
    }
    qb.push(")");
    let rows = qb
        .build_query_as::<crate::models::Photo>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
    rows.into_iter()
        .map(|p| SeedRow {
            id: p.id,
            city: p.city,
            country: p.country,
            latitude: p.latitude,
            longitude: p.longitude,
            date_taken: p.date_taken,
            event_id: p.event_id,
            ai_summary: p.ai_summary,
            auto_tags: p.auto_tags,
        })
        .collect()
}

/// parse_day - Day index of a stored datetime, via `num_days_from_ce` (no
/// locale, no timezone table — a closed function of the parsed value).
fn parse_day(day: Option<DateTime<Utc>>) -> Option<i64> {
    day.map(|d| i64::from(d.date_naive().num_days_from_ce()))
}

/// month_year_label - "July 2025" from a datetime (median bucket of §3.3
/// rule 4). Fixed month names — environment/locale independent.
fn month_year_label(day: Option<DateTime<Utc>>) -> Option<String> {
    let naive = day?;
    let label = match naive.month() {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => return None,
    };
    Some(format!("{label} {}", naive.year()))
}

/// people_hub_counts - (person id, person name, member count in `ids`).
/// One join over `photo_people`; members are counted against the
/// hard-predicates-filtered rows only, so locked/trashed photos never raise
/// a hub's count (D7).
pub async fn people_hub_counts(state: &AppState, ids: &[i64]) -> Vec<(i64, String, Vec<i64>)> {
    if ids.is_empty() {
        return vec![];
    }
    let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT pp.person_id, pe.name, pp.photo_id FROM photo_people pp \
         JOIN people pe ON pe.id = pp.person_id \
         JOIN photos p ON p.id = pp.photo_id \
         WHERE p.is_trash = 0 AND p.is_locked = 0 AND pp.photo_id IN (",
    );
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(*id);
    }
    qb.push(")");
    let mut grouped: std::collections::HashMap<(i64, String), Vec<i64>> =
        std::collections::HashMap::new();
    for (pid, name, photo_id) in qb
        .build_query_as::<(i64, String, i64)>()
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
    {
        grouped.entry((pid, name)).or_default().push(photo_id);
    }
    grouped
        .into_iter()
        .map(|((pid, name), mut members)| {
            members.sort_unstable();
            members.dedup();
            (pid, name, members)
        })
        .collect()
}

/// events_hub_list - `(event id, title, start_date, end_date)` for every
/// event row; date-window attribution (§3.5 step 2) happens in Rust against
/// the member rows so it is a closed deterministic function of the data.
pub async fn events_hub_list(
    state: &AppState,
) -> Vec<(i64, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>)> {
    sqlx::query_as::<_, (i64, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
        "SELECT id, title, start_date, end_date FROM events",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
}

/// hubs_for_ids - All hubs over a filtered photo-id set (spec §3.5 step 2):
/// people (via `photo_people`), events (explicit `event_id` plus date-window
/// matches for members without one), and places (normalized city+state+
/// country with coordinates from the smallest member id). Ordered by member
/// count desc, then hub id asc — deterministic, and the same contract the
/// expansion endpoint and the persistence top-3 share.
pub async fn hubs_for_ids(state: &AppState, ids: &[i64]) -> Vec<HubSummary> {
    if ids.is_empty() {
        return vec![];
    }
    let rows = load_seed_rows(state, ids).await;

    // People hubs.
    let mut hubs: Vec<HubSummary> = people_hub_counts(state, ids)
        .await
        .into_iter()
        .map(|(pid, name, member_ids)| HubSummary {
            hub: person_node_id(pid),
            label: name,
            members: member_ids.len(),
            member_ids,
            lat: None,
            lng: None,
        })
        .collect();

    // Event hubs: explicit event_id attribution first; date windows then
    // absorb members without an explicit id (spec §3.5 step 2).
    let events = events_hub_list(state).await;
    if !events.is_empty() {
        let mut counts: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
        for row in &rows {
            if let Some(eid) = row.event_id {
                counts.entry(eid).or_default().push(row.id);
            }
        }
        // Window pass: members without an explicit event_id join any event
        // whose [start, end] day range contains their date_taken day.
        for (eid, _, start, end) in &events {
            if let (Some(sd), Some(ed)) = (parse_day(*start), parse_day(*end)) {
                for row in &rows {
                    if row.event_id.is_none() {
                        if let Some(day) = parse_day(row.date_taken) {
                            if day >= sd && day <= ed {
                                counts.entry(*eid).or_default().push(row.id);
                            }
                        }
                    }
                }
            }
        }
        for (eid, title, _, _) in &events {
            if let Some(mut members) = counts.remove(eid) {
                members.sort_unstable();
                members.dedup();
                if !members.is_empty() {
                    hubs.push(HubSummary {
                        hub: event_node_id(*eid),
                        label: title.clone(),
                        members: members.len(),
                        member_ids: members,
                        lat: None,
                        lng: None,
                    });
                }
            }
        }
    }

    // Place hubs: normalized (city, state, country) keys over members.
    let mut place_members: std::collections::HashMap<String, Vec<&SeedRow>> =
        std::collections::HashMap::new();
    for row in &rows {
        if let Some(city) = row.city.as_deref().filter(|c| !c.trim().is_empty()) {
            let country = row.country.as_deref().unwrap_or_default();
            let key = place_node_id(city, country);
            place_members.entry(key.clone()).or_default().push(row);
        }
    }
    for (key, members) in place_members {
        let mut members = members;
        // Deterministic coordinate pick: smallest member id carries them.
        members.sort_by_key(|r| r.id);
        let first = members.first().expect("place key has ≥1 member");
        let city_label = first.city.clone().expect("place members carry a city");
        let country_label = first.country.clone().unwrap_or_default();
        let member_ids: Vec<i64> = members.iter().map(|r| r.id).collect();
        let lat = members.first().and_then(|r| r.latitude);
        let lng = members.first().and_then(|r| r.longitude);
        hubs.push(HubSummary {
            hub: key,
            label: format!("{city_label}, {country_label}"),
            members: member_ids.len(),
            member_ids,
            lat,
            lng,
        });
    }

    // Degree-ordered (member count desc, hub id asc) — the id tie-break
    // keeps the ordering total, independent of map iteration order.
    hubs.sort_by(|a, b| b.members.cmp(&a.members).then_with(|| a.hub.cmp(&b.hub)));
    hubs
}

/// top_hubs - The persistence summary of §3.6: degree-ordered top-3 hubs
/// (people/event/place joins), bounding the `graph_context_json` column size.
pub async fn top_hubs(state: &AppState, ids: &[i64]) -> Vec<HubSummary> {
    hubs_for_ids(state, ids).await.into_iter().take(3).collect()
}

/// dominant_token - Comma-token counter for the label cascade's tag rule:
/// trimmed lowercase tokens, count desc then alphabetical (deterministic
/// when tokens tie).
fn dominant_token(texts: Vec<Option<String>>, stop: &[&str]) -> Option<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for text in texts {
        for token in text.unwrap_or_default().split(',') {
            let t = token.trim().to_lowercase();
            if t.is_empty() || t.len() < 3 || stop.contains(&t.as_str()) {
                continue;
            }
            *counts.entry(t).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(k, v)| (*v, std::cmp::Reverse(k.clone())))
        .map(|(k, _)| k)
}

/// dominant_word - Whitespace-token counterpart for the caption rule (rule 6):
/// free prose has no commas, so words are counted instead of comma phrases.
/// Same stop-list and tie-breaks; identical determinism.
fn dominant_word(texts: Vec<Option<String>>, stop: &[&str]) -> Option<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for text in texts {
        for token in text.unwrap_or_default().split_whitespace() {
            let t = token
                .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                .to_lowercase();
            if t.len() < 3 || stop.contains(&t.as_str()) {
                continue;
            }
            *counts.entry(t).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(k, v)| (*v, std::cmp::Reverse(k.clone())))
        .map(|(k, _)| k)
}

/// union-find with path compression over the seed ids (derivation graph).
fn find(parent: &mut std::collections::HashMap<i64, i64>, x: i64) -> i64 {
    let mut root = x;
    while let Some(p) = parent.get(&root) {
        if *p == root {
            break;
        }
        root = *p;
    }
    // Path compression second pass.
    let mut node = x;
    while node != root {
        let next = *parent.get(&node).unwrap_or(&root);
        parent.insert(node, root);
        node = next;
    }
    root
}

fn union(parent: &mut std::collections::HashMap<i64, i64>, a: i64, b: i64) {
    let ra = find(parent, a);
    let rb = find(parent, b);
    if ra != rb {
        // Smaller root wins — deterministic direction regardless of visit order.
        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
        parent.insert(hi, lo);
    }
}

/// derive_clusters - §3.3: pairwise cosine within the seed set via
/// `dot_product_blob` over `fetch_blobs` (the §3.4 loader), union-find
/// components at `>= EDGE_SIM`, then the first-match-wins label cascade:
/// 1. one people hub ≥ 60 % of members → person name,
/// 2. ≥ 60 % share an event (explicit id or date window) → event title,
/// 3. ≥ 60 % share normalized city+country → place,
/// 4. month+year of the median (by index) date_taken bucket,
/// 5. dominant auto_tags token; 6. dominant caption keyword;
/// 7. "Mixed · N photos".
///
/// More than [MAX_CLUSTERS] components: the largest ones are kept (member
/// count desc, smallest member id asc) and one final pseudo-cluster
/// `"{N} more · aggregated"` carries the rest — nothing is silently dropped.
///
/// Determinism: ids are visited in ascending order, tie-breaks prefer the
/// smaller id/tag lexicographically, and no environment state (clock, RNG,
/// LLM) is ever consulted. Locked/trashed seeds vanish (D7) before edges.
pub async fn derive_clusters(state: &AppState, seed_ids: &[i64]) -> Vec<Cluster> {
    if seed_ids.is_empty() {
        return vec![];
    }

    // D7 first: hard-predicates rows only.
    let rows = load_seed_rows(state, seed_ids).await;
    if rows.is_empty() {
        return vec![];
    }
    let mut ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    ids.sort_unstable();

    // Edges: pairwise cosine within S via the shared blob loader.
    let blobs = fetch_blobs(&state.db, &ids).await;
    let mut parent: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for id in &ids {
        parent.insert(*id, *id);
    }
    for i in 0..ids.len() {
        for j in (i + 1)..ids.len() {
            let (a, b) = (ids[i], ids[j]);
            let (Some(ba), Some(bb)) = (blobs.get(&a), blobs.get(&b)) else {
                continue;
            };
            if ba.len() != bb.len() {
                continue;
            }
            let sim = dot_product_simd(ba, bb);
            if sim >= EDGE_SIM {
                union(&mut parent, a, b);
            }
        }
    }

    // Components → member lists (BTreeMap keeps ascending id order).
    let mut components: std::collections::BTreeMap<i64, Vec<i64>> =
        std::collections::BTreeMap::new();
    for id in &ids {
        components
            .entry(find(&mut parent, *id))
            .or_default()
            .push(*id);
    }
    let mut groups: Vec<Vec<i64>> = components.into_values().collect();

    // Legibility cap (§3.3): keep the largest by member count, aggregate the
    // tail into one pseudo-cluster at the end (spec: never dropped).
    if groups.len() > MAX_CLUSTERS {
        groups.sort_by(|a, b| {
            b.len()
                .cmp(&a.len())
                .then_with(|| a.first().unwrap_or(&0).cmp(b.first().unwrap_or(&0)))
        });
        let tail: Vec<i64> = groups[MAX_CLUSTERS..].concat();
        groups.truncate(MAX_CLUSTERS);
        groups.sort_by(|a, b| {
            b.len()
                .cmp(&a.len())
                .then_with(|| a.first().unwrap_or(&0).cmp(b.first().unwrap_or(&0)))
        });
        groups.push(tail);
    }

    let mut out = Vec::with_capacity(groups.len());
    for (idx, members) in groups.iter().enumerate() {
        let is_pseudo = groups.len() == MAX_CLUSTERS + 1 && idx == MAX_CLUSTERS;
        out.push(Cluster {
            id: format!("c{}", idx + 1),
            label: label_for_component(state, members, is_pseudo).await,
            seed_ids: members.clone(),
        });
    }
    // `Cluster` carries only {id,label,seed_ids}; hub summaries (§3.6
    // persistence) derive on demand via `top_hubs`.
    out
}

/// label_for_component - The §3.3 cascade for one component (or the tail).
async fn label_for_component(state: &AppState, members: &[i64], is_pseudo: bool) -> String {
    let n = members.len();
    if is_pseudo {
        return format!("{n} more · aggregated");
    }

    // Rule 1: one people hub dominating ≥ 60 % of members.
    let people = people_hub_counts(state, members).await;
    if let Some((_, name, _)) = people
        .iter()
        .filter(|(_, _, members)| members.len() * 5 >= n * 3)
        .max_by_key(|(pid, _, members)| (members.len(), std::cmp::Reverse(*pid)))
    {
        return format!("{name} · {n} photos");
    }

    // Rule 2: ≥ 60 % share an event (explicit event_id, or a date window for
    // members without one).
    let rows = load_seed_rows(state, members).await;
    let events = events_hub_list(state).await;
    for (eid, title, start, end) in &events {
        let window = parse_day(*start).zip(parse_day(*end));
        let shared = rows
            .iter()
            .filter(|r| {
                if Some(*eid) == r.event_id {
                    return true;
                }
                match (window, parse_day(r.date_taken)) {
                    (Some((sd, ed)), Some(day)) => day >= sd && day <= ed,
                    _ => false,
                }
            })
            .count();
        if shared * 5 >= n * 3 {
            return format!("{title} · {n} photos");
        }
    }

    // Rule 3: ≥ 60 % share normalized city+country.
    let mut by_place: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for r in &rows {
        if let Some(city) = r.city.as_deref().filter(|c| !c.trim().is_empty()) {
            let country = r.country.as_deref().unwrap_or_default();
            let key = place_node_id(city, country);
            *by_place.entry(key.clone()).or_insert(0) += 1;
        }
    }
    if let Some((place, count)) = by_place.into_iter().max_by_key(|(_, c)| *c) {
        if count * 5 >= n * 3 {
            // Display label: the stored city + country of any member of that
            // place key (first by id — but rows were loaded in id order, so
            // the first match is deterministic).
            if let Some(r) = rows.iter().find(|r| {
                place
                    == place_node_id(
                        r.city.as_deref().unwrap_or_default(),
                        r.country.as_deref().unwrap_or_default(),
                    )
            }) {
                let city = r.city.clone().unwrap_or_default();
                let country = r.country.clone().unwrap_or_default();
                return format!("{city}, {country} · {n} photos");
            }
        }
    }

    // Rule 4: month+year of the median (by index) date_taken bucket.
    let mut days: Vec<(i64, Option<DateTime<Utc>>)> = rows
        .iter()
        .filter_map(|r| parse_day(r.date_taken).map(|d| (d, r.date_taken)))
        .collect();
    if !days.is_empty() {
        days.sort_by_key(|(d, _)| *d);
        if let Some(label) = month_year_label(days[days.len() / 2].1) {
            return format!("{label} · {n} photos");
        }
    }

    // Rule 5: dominant auto_tags token.
    if let Some(tag) = dominant_token(rows.iter().map(|r| r.auto_tags.clone()).collect(), &[]) {
        return format!("{tag} · {n} photos");
    }

    // Rule 6: dominant caption keyword (ai_summary text).
    const CAPTION_STOP: &[&str] = &[
        "the", "and", "with", "for", "from", "this", "that", "near", "on", "in", "at", "of", "a",
        "an", "his", "her", "its", "one", "two", "day",
    ];
    if let Some(word) = dominant_word(
        rows.iter().map(|r| r.ai_summary.clone()).collect(),
        CAPTION_STOP,
    ) {
        return format!("{word} · {n} photos");
    }

    // Rule 7.
    format!("Mixed · {n} photos")
}
