//! prism — thin command-line client for the Prism Rust backend.
//!
//! Talks to the running backend's REST API (default http://127.0.0.1:8269).
//! This is the *thin* REST-client CLI; a fuller offline (direct-DB) port is
//! planned to follow this one.

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use comfy_table::{ContentArrangement, Table};
use serde::{Deserialize, Serialize};

// ─── CLI definition ──────────────────────────────────────────────────────────

#[derive(Parser, Debug)]
#[command(
    name = "prism",
    version,
    about = "Thin command-line client for the Prism Rust backend (REST API)",
    long_about = None
)]
struct Cli {
    /// Backend base URL (e.g. http://127.0.0.1:8269). Env: PRISM_API_URL
    #[arg(long, env = "PRISM_API_URL", global = true)]
    api_url: Option<String>,

    /// API key for authentication when connecting remotely. Env: PRISM_API_KEY
    #[arg(long, env = "PRISM_API_KEY", global = true)]
    api_key: Option<String>,

    /// Session bearer token for authentication. Env: PRISM_AUTH_TOKEN
    #[arg(long, env = "PRISM_AUTH_TOKEN", global = true)]
    auth_token: Option<String>,

    /// Print raw JSON instead of human-readable tables/text
    #[arg(long, global = true)]
    json: bool,

    /// Verbose: show the request URL and full error detail
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Safe mode: make no request at all, only print what would be called.
    /// Useful when a plugin or script drives the CLI and might misbehave.
    #[arg(long, global = true)]
    safe_mode: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Backend health + library stats
    Status,
    /// Library statistics
    Stats,
    /// List recent photos
    Photos {
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// Show a single photo's metadata (by id or uuid)
    Photo { id: String },
    /// Fused metadata search
    Search {
        /// Search query (omit to list recent photos)
        query: Option<String>,
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// List known people
    People,
    /// List albums
    Albums,
    /// Import directory tree and scan for photos
    Import {
        /// Directory path to import
        path: String,
        /// Recursively scan subdirectories
        #[arg(short, long, default_value_t = true)]
        recursive: bool,
    },
    /// Export photos to an output directory
    Export {
        /// Optional album ID to export
        #[arg(long)]
        album_id: Option<i64>,
        /// Optional comma-separated photo IDs to export
        #[arg(long, value_delimiter = ',')]
        photo_ids: Vec<i64>,
        /// Output directory path
        #[arg(short, long)]
        output_dir: String,
    },
    /// Read or update backend settings
    Config {
        /// Setting key (omit to view all settings)
        key: Option<String>,
        /// Setting value (provide key and value to update)
        value: Option<String>,
    },
    /// Permanently purge trashed photos
    PurgeTrash,
    /// Fetch system diagnostics and metrics
    Diagnostics,
    /// Quick Look preview for an image or video in a standalone window
    View {
        /// File path of media to preview
        path: String,
    },
    /// Check for a newer Prism release (explicit, never automatic)
    Update,
}

// ─── Response shapes (mirror the Rust backend models) ────────────────────────

#[derive(Debug, Serialize, Deserialize)]
struct PhotoStats {
    total_photos: i64,
    total_videos: i64,
    favorites_count: i64,
    trash_count: i64,
    locked_count: i64,
    storage_used_bytes: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct HealthStatus {
    status: String,
    service: String,
    version: String,
    database: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Photo {
    id: i64,
    uuid: Option<String>,
    filename: String,
    #[serde(default)]
    caption: Option<String>,
    city: Option<String>,
    state: Option<String>,
    country: Option<String>,
    #[serde(default)]
    is_favorite: bool,
    #[serde(default)]
    is_trash: bool,
    #[serde(default)]
    is_locked: bool,
    file_type: Option<String>,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    file_size: Option<i64>,
    date_taken: Option<String>,
    #[serde(default)]
    exif_make: Option<String>,
    #[serde(default)]
    exif_model: Option<String>,
    #[serde(default)]
    width: Option<i64>,
    #[serde(default)]
    height: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Person {
    id: i64,
    uuid: Option<String>,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Album {
    id: i64,
    uuid: Option<String>,
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    is_smart: bool,
    smart_type: Option<String>,
    #[serde(default)]
    photo_count: i64,
}

#[derive(Debug, Deserialize, Serialize)]
struct FusedSearchResult {
    results: Vec<serde_json::Value>,
    total: usize,
}

// ─── HTTP client ──────────────────────────────────────────────────────────────

struct PrismClient {
    base: String,
    http: reqwest::Client,
    verbose: bool,
    api_key: Option<String>,
    auth_token: Option<String>,
}

impl PrismClient {
    /// new - Creates a new PrismClient instance.
    fn new(
        api_url: Option<String>,
        verbose: bool,
        api_key: Option<String>,
        auth_token: Option<String>,
    ) -> Self {
        let base = api_url
            .unwrap_or_else(|| "http://127.0.0.1:8269".to_string())
            .trim_end_matches('/')
            .to_string();
        Self {
            base,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("failed to build HTTP client"),
            verbose,
            api_key,
            auth_token,
        }
    }

    /// get_json - Retrieves get json.
    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        if self.verbose {
            eprintln!("→ GET {url}");
        }
        let mut req = self.http.get(&url);
        if let Some(key) = &self.api_key {
            req = req.header("X-API-Key", key);
        }
        if let Some(token) = &self.auth_token {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("failed to reach backend at {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("backend returned {status}: {body}");
        }
        let value = resp
            .json::<serde_json::Value>()
            .await
            .context("response was not valid JSON")?;
        serde_json::from_value(value).with_context(|| "response did not match expected shape")
    }

    /// post_json - Performs post json.
    async fn post_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        if self.verbose {
            eprintln!("→ POST {url}");
        }
        let mut req = self.http.post(&url).json(body);
        if let Some(key) = &self.api_key {
            req = req.header("X-API-Key", key);
        }
        if let Some(token) = &self.auth_token {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("failed to reach backend at {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            bail!("backend returned {status}: {text}");
        }
        let value = resp
            .json::<serde_json::Value>()
            .await
            .context("response was not valid JSON")?;
        serde_json::from_value(value).with_context(|| "response did not match expected shape")
    }
}

/// What `--safe-mode` prints instead of running the command: the exact
/// invocation, minus the flag, with secrets left out.
fn safe_mode_notice<I: IntoIterator<Item = String>>(args: I) -> String {
    let rest: Vec<String> = args.into_iter().filter(|arg| arg != "--safe-mode").collect();
    format!("[safe mode] no request sent: prism {}", rest.join(" "))
}

// ─── Main ────────────────────────────────────────────────────────────────────

#[tokio::main]
/// main - Entry point for the Prism CLI.
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.safe_mode {
        // No client is built and no request is sent: safe mode exists so a
        // plugin or script driving the CLI cannot change anything by accident.
        println!("{}", safe_mode_notice(std::env::args().skip(1)));
        return Ok(());
    }
    let client = PrismClient::new(cli.api_url, cli.verbose, cli.api_key, cli.auth_token);

    match &cli.command {
        Command::Status => cmd_status(&client, cli.json).await,
        Command::Stats => cmd_stats(&client, cli.json).await,
        Command::Photos { limit } => cmd_photos(&client, *limit, cli.json).await,
        Command::Photo { id } => cmd_photo(&client, id, cli.json).await,
        Command::Search { query, limit } => {
            cmd_search(&client, query.as_deref(), *limit, cli.json).await
        }
        Command::People => cmd_people(&client, cli.json).await,
        Command::Albums => cmd_albums(&client, cli.json).await,
        Command::Import { path, recursive } => {
            cmd_import(&client, path, *recursive, cli.json).await
        }
        Command::Export {
            album_id,
            photo_ids,
            output_dir,
        } => {
            cmd_export(&client, *album_id, photo_ids, output_dir, cli.json).await
        }
        Command::Config { key, value } => {
            cmd_config(&client, key.as_deref(), value.as_deref(), cli.json).await
        }
        Command::PurgeTrash => cmd_purge_trash(&client, cli.json).await,
        Command::Diagnostics => cmd_diagnostics(&client, cli.json).await,
        Command::View { path } => cmd_view(path).await,
        Command::Update => cmd_update(&client, cli.json).await,
    }
}

// ─── Command handlers ─────────────────────────────────────────────────────────

/// cmd_view - Launches the ultra-fast Quick Look viewer for a photo or video.
async fn cmd_view(path: &str) -> Result<()> {
    let target = std::path::PathBuf::from(path);
    if !target.exists() {
        bail!("File not found: {}", path);
    }
    let abs_path = target
        .canonicalize()
        .context("Could not resolve absolute path")?;

    let script = std::path::PathBuf::from("scripts/prism-view");
    if script.exists() {
        let _ = std::process::Command::new("bash")
            .arg(script)
            .arg(&abs_path)
            .spawn()
            .context("Failed to launch prism-view script")?;
        return Ok(());
    }

    let path_str = abs_path.to_string_lossy();
    let encoded = urlencoding::encode(&path_str);
    let url = format!("http://localhost:3005/?view=quicklook&path={}", encoded);

    for browser in &["brave", "google-chrome", "chromium", "xdg-open"] {
        if std::process::Command::new(browser)
            .arg(format!("--app={}", url))
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }

    println!("[prism view] Quick Look URL: {}", url);
    Ok(())
}

/// cmd_status - Executes status command.
async fn cmd_status(c: &PrismClient, json: bool) -> Result<()> {
    let health: HealthStatus = c.get_json("/health").await?;
    let stats: PhotoStats = c.get_json("/api/v1/photos/stats").await?;

    if json {
        let combined = serde_json::json!({ "health": health, "stats": stats });
        println!("{}", serde_json::to_string_pretty(&combined)?);
        return Ok(());
    }

    println!("Prism backend: {}", paint_status(&health.status));
    println!("  service      : {}", health.service);
    println!("  version      : {}", health.version);
    println!("  database     : {}", health.database);
    println!();
    print_stats_table(&stats);
    Ok(())
}

/// cmd_stats - Executes stats command.
async fn cmd_stats(c: &PrismClient, json: bool) -> Result<()> {
    let stats: PhotoStats = c.get_json("/api/v1/photos/stats").await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&stats)?);
    } else {
        print_stats_table(&stats);
    }
    Ok(())
}

/// print_stats_table - Prints stats table to stdout.
fn print_stats_table(s: &PhotoStats) {
    let mut t = Table::new();
    t.set_content_arrangement(ContentArrangement::Disabled);
    t.set_header(vec!["Metric".to_string(), "Value".to_string()]);
    t.add_row(vec!["Photos".to_string(), s.total_photos.to_string()]);
    t.add_row(vec!["Videos".to_string(), s.total_videos.to_string()]);
    t.add_row(vec!["Favorites".to_string(), s.favorites_count.to_string()]);
    t.add_row(vec!["In trash".to_string(), s.trash_count.to_string()]);
    t.add_row(vec!["Locked".to_string(), s.locked_count.to_string()]);
    t.add_row(vec![
        "Storage used".to_string(),
        fmt_bytes(s.storage_used_bytes),
    ]);
    println!("{t}");
}

/// cmd_photos - Executes photos command.
async fn cmd_photos(c: &PrismClient, limit: u32, json: bool) -> Result<()> {
    let photos: Vec<Photo> = c.get_json(&format!("/api/v1/photos?limit={limit}")).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&photos)?);
    } else {
        print_photos_table(&photos);
    }
    Ok(())
}

/// cmd_photo - Executes photo command.
async fn cmd_photo(c: &PrismClient, id: &str, json: bool) -> Result<()> {
    let photo: Photo = c
        .get_json(&format!("/api/v1/photos/{id}"))
        .await
        .with_context(|| format!("photo '{id}' not found"))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&photo)?);
    } else {
        print_photo_detail(&photo);
    }
    Ok(())
}

/// cmd_search - Executes search command.
async fn cmd_search(c: &PrismClient, query: Option<&str>, limit: u32, json: bool) -> Result<()> {
    let path = match query {
        Some(q) if !q.is_empty() => {
            let qe = urlencoding::encode(q);
            format!("/api/v1/utilities/search/fused?q={qe}&limit={limit}")
        }
        _ => format!("/api/v1/utilities/search/fused?limit={limit}"),
    };
    let res: FusedSearchResult = c.get_json(&path).await?;

    if json {
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }
    if res.results.is_empty() {
        println!("No results.");
        return Ok(());
    }

    let mut t = Table::new();
    t.set_header(vec![
        "ID".to_string(),
        "Filename".to_string(),
        "Date".to_string(),
        "Location".to_string(),
        "Caption".to_string(),
    ]);
    for item in &res.results {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let filename = item.get("filename").and_then(|v| v.as_str()).unwrap_or("");
        let date = item
            .get("date_taken")
            .and_then(|v| v.as_str())
            .map(short_date)
            .unwrap_or_else(|| "—".into());
        let loc = format_location(
            item.get("city").and_then(|v| v.as_str()),
            item.get("state").and_then(|v| v.as_str()),
            item.get("country").and_then(|v| v.as_str()),
        );
        let caption = item.get("caption").and_then(|v| v.as_str()).unwrap_or("");
        t.add_row(vec![
            id.to_string(),
            filename.to_string(),
            date,
            loc,
            caption.to_string(),
        ]);
    }
    println!("{t}");
    println!("\n{} result(s).", res.total);
    Ok(())
}

/// cmd_people - Executes people command.
async fn cmd_people(c: &PrismClient, json: bool) -> Result<()> {
    let people: Vec<Person> = c.get_json("/api/v1/people").await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&people)?);
    } else if people.is_empty() {
        println!("No people found.");
    } else {
        let mut t = Table::new();
        t.set_header(vec![
            "ID".to_string(),
            "UUID".to_string(),
            "Name".to_string(),
        ]);
        for p in &people {
            t.add_row(vec![
                p.id.to_string(),
                p.uuid.clone().unwrap_or_else(|| "—".to_string()),
                p.name.clone(),
            ]);
        }
        println!("{t}");
        println!("\n{} person(s).", people.len());
    }
    Ok(())
}

/// cmd_albums - Executes albums command.
async fn cmd_albums(c: &PrismClient, json: bool) -> Result<()> {
    let albums: Vec<Album> = c.get_json("/api/v1/albums").await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&albums)?);
    } else if albums.is_empty() {
        println!("No albums found.");
    } else {
        let mut t = Table::new();
        t.set_header(vec![
            "ID".to_string(),
            "Name".to_string(),
            "Type".to_string(),
            "Photos".to_string(),
        ]);
        for a in &albums {
            let kind = if a.is_smart {
                format!("smart ({})", a.smart_type.as_deref().unwrap_or("?"))
            } else {
                a.kind.clone()
            };
            t.add_row(vec![
                a.id.to_string(),
                a.name.clone(),
                kind,
                a.photo_count.to_string(),
            ]);
        }
        println!("{t}");
        println!("\n{} album(s).", albums.len());
    }
    Ok(())
}

/// cmd_import - Executes import command.
async fn cmd_import(c: &PrismClient, path: &str, recursive: bool, json: bool) -> Result<()> {
    let payload = serde_json::json!({
        "file_path": path,
        "recursive": recursive,
    });
    let res: serde_json::Value = c
        .post_json("/api/v1/photos/expand-directory", &payload)
        .await?;

    let files: Vec<&str> = res
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    if files.is_empty() {
        println!("No photos or media files found in '{path}'.");
        return Ok(());
    }

    // expand-directory only lists files; index them in one batch request.
    let import: serde_json::Value = c
        .post_json(
            "/api/v1/photos/import-batch",
            &serde_json::json!({ "paths": files }),
        )
        .await?;

    if json {
        println!("{}", serde_json::to_string_pretty(&import)?);
        return Ok(());
    }

    let imported = import.get("imported").and_then(|v| v.as_u64()).unwrap_or(0);
    let skipped = import.get("skipped").and_then(|v| v.as_u64()).unwrap_or(0);
    let failed = import.get("failed").and_then(|v| v.as_u64()).unwrap_or(0);

    let mut t = Table::new();
    t.set_header(vec!["Outcome".to_string(), "Files".to_string()]);
    t.add_row(vec!["Imported".to_string(), imported.to_string()]);
    t.add_row(vec!["Already in library".to_string(), skipped.to_string()]);
    t.add_row(vec!["Failed".to_string(), failed.to_string()]);
    println!("{t}");
    println!(
        "\nIndexed {} of {} file(s) from '{path}' (recursive: {recursive}).",
        imported + skipped,
        files.len()
    );
    Ok(())
}

/// Photo ids to export: the album's photos when `album_id` is given, else the
/// explicit `photo_ids`.
async fn resolve_export_ids(
    c: &PrismClient,
    album_id: Option<i64>,
    photo_ids: &[i64],
) -> Result<Vec<i64>> {
    if let Some(album_id) = album_id {
        let photos: Vec<serde_json::Value> = c
            .get_json(&format!("/api/v1/albums/{album_id}/photos"))
            .await?;
        return Ok(photos
            .iter()
            .filter_map(|p| p.get("id").and_then(|id| id.as_i64()))
            .collect());
    }
    Ok(photo_ids.to_vec())
}

/// cmd_export - Executes export command.
async fn cmd_export(
    c: &PrismClient,
    album_id: Option<i64>,
    photo_ids: &[i64],
    output_dir: &str,
    json: bool,
) -> Result<()> {
    if album_id.is_none() && photo_ids.is_empty() {
        anyhow::bail!("provide --album-id or --photo-ids (comma-separated) to export");
    }

    let ids = resolve_export_ids(c, album_id, photo_ids).await?;
    if ids.is_empty() {
        println!("Nothing to export: the selection contains no photos.");
        return Ok(());
    }

    // The server resolves ids to existing files and returns their paths.
    let payload = serde_json::json!({ "photo_ids": ids });
    let res: serde_json::Value = c.post_json("/api/v1/photos/export", &payload).await?;
    let paths: Vec<String> = res
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    // Copy locally: the CLI has filesystem access, the server only lists paths.
    let out_dir = std::path::Path::new(output_dir);
    std::fs::create_dir_all(out_dir)?;
    let mut copied = 0usize;
    for path in &paths {
        let src = std::path::Path::new(path);
        let Some(name) = src.file_name() else {
            continue;
        };
        let mut dst = out_dir.join(name);
        if dst.exists() {
            let stem = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("photo");
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("");
            let suffix = if ext.is_empty() {
                format!("_{copied}")
            } else {
                format!("_{copied}.{ext}")
            };
            dst = out_dir.join(format!("{stem}{suffix}"));
        }
        if std::fs::copy(src, &dst).is_ok() {
            copied += 1;
        }
    }

    if json {
        let out = serde_json::json!({
            "output_dir": output_dir,
            "requested": ids.len(),
            "available": paths.len(),
            "copied": copied,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    let mut t = Table::new();
    t.set_header(vec!["Property".to_string(), "Value".to_string()]);
    t.add_row(vec!["Output Directory".to_string(), output_dir.to_string()]);
    t.add_row(vec![
        "Album ID".to_string(),
        album_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "-".to_string()),
    ]);
    t.add_row(vec!["Requested".to_string(), ids.len().to_string()]);
    t.add_row(vec!["Available".to_string(), paths.len().to_string()]);
    t.add_row(vec!["Copied".to_string(), copied.to_string()]);
    println!("{t}");
    Ok(())
}

/// cmd_config - Executes config command.
async fn cmd_config(
    c: &PrismClient,
    key: Option<&str>,
    value: Option<&str>,
    json: bool,
) -> Result<()> {
    match (key, value) {
        (None, _) => {
            let settings: serde_json::Value = c.get_json("/api/v1/settings/general").await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&settings)?);
            } else if let Some(obj) = settings.as_object() {
                let mut t = Table::new();
                t.set_header(vec!["Setting Key".to_string(), "Value".to_string()]);
                for (k, v) in obj {
                    t.add_row(vec![k.clone(), v.to_string()]);
                }
                println!("{t}");
            } else {
                println!("{}", settings);
            }
        }
        (Some(k), None) => {
            let settings: serde_json::Value = c.get_json("/api/v1/settings/general").await?;
            let val = settings.get(k);
            if json {
                let res = serde_json::json!({ k: val });
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                match val {
                    Some(v) => println!("{k} = {v}"),
                    None => println!("Setting '{k}' not found."),
                }
            }
        }
        (Some(k), Some(v)) => {
            // /settings/general replaces the whole blob, so merge into the
            // current settings instead of posting a lone key.
            let mut settings: serde_json::Value =
                c.get_json("/api/v1/settings/general").await?;
            let obj = settings
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("settings payload is not a JSON object"))?;
            obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
            let res: serde_json::Value = c.post_json("/api/v1/settings/general", &settings).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                println!("Updated setting: {k} = {v}");
            }
        }
    }
    Ok(())
}

/// cmd_purge_trash - Executes purge trash command.
async fn cmd_purge_trash(c: &PrismClient, json: bool) -> Result<()> {
    let payload = serde_json::json!({ "older_than_days": 0 });
    let res: serde_json::Value = c
        .post_json("/api/v1/utilities/purge-trash", &payload)
        .await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }

    let status = res
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("success");
    let purged = res.get("purged").and_then(|v| v.as_i64()).unwrap_or(0);

    let mut t = Table::new();
    t.set_header(vec!["Metric".to_string(), "Value".to_string()]);
    t.add_row(vec!["Status".to_string(), status.to_string()]);
    t.add_row(vec!["Purged Photos".to_string(), purged.to_string()]);
    println!("{t}");
    println!("\nPurged {} trashed item(s).", purged);
    Ok(())
}

/// cmd_diagnostics - Executes diagnostics command.
async fn cmd_diagnostics(c: &PrismClient, json: bool) -> Result<()> {
    let diag: serde_json::Value = c.get_json("/api/v1/utilities/diagnostics").await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&diag)?);
        return Ok(());
    }

    if let Some(obj) = diag.as_object() {
        let mut t = Table::new();
        t.set_header(vec!["Diagnostic Metric".to_string(), "Value".to_string()]);
        for (k, v) in obj {
            let val_str = match v {
                serde_json::Value::Number(num) if k.ends_with("_bytes") => {
                    fmt_bytes(num.as_i64().unwrap_or(0))
                }
                serde_json::Value::String(s) => s.clone(),
                _ => v.to_string(),
            };
            t.add_row(vec![k.clone(), val_str]);
        }
        println!("{t}");
    } else {
        println!("{}", diag);
    }
    Ok(())
}

/// cmd_update - Checks the backend's `/system/update-check` endpoint for a
/// newer tagged Prism release than the one currently running. This is the
/// only code path that makes this request: it only runs when the user types
/// `prism update`, never on a timer or on every CLI invocation.
async fn cmd_update(c: &PrismClient, json: bool) -> Result<()> {
    let info: serde_json::Value = c.get_json("/api/v1/system/update-check").await?;

    if json {
        println!("{}", serde_json::to_string_pretty(&info)?);
        return Ok(());
    }

    let checked = info.get("checked").and_then(|v| v.as_bool()).unwrap_or(false);
    if !checked {
        let err = info
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown error");
        println!("Could not check for updates: {err}");
        return Ok(());
    }

    let current = info.get("current_version").and_then(|v| v.as_str()).unwrap_or("?");
    let latest = info.get("latest_version").and_then(|v| v.as_str()).unwrap_or("?");
    let available = info.get("update_available").and_then(|v| v.as_bool()).unwrap_or(false);

    if available {
        let url = info.get("release_url").and_then(|v| v.as_str()).unwrap_or("");
        println!("A newer Prism release is available: {current} → {latest}");
        if !url.is_empty() {
            println!("Download it from: {url}");
        }
        println!("Docker/self-hosted server: `docker compose pull && docker compose up -d`");
        println!("Desktop app: the built-in auto-updater will offer this release on next launch.");
    } else {
        println!("You're on the latest version ({current}).");
    }
    Ok(())
}

// ─── helpers ──────────────────────────────────────────────────────────────────

/// print_photos_table - Prints photos table to stdout.
fn print_photos_table(photos: &[Photo]) {
    if photos.is_empty() {
        println!("No photos.");
        return;
    }
    let mut t = Table::new();
    t.set_header(vec![
        "ID".to_string(),
        "Filename".to_string(),
        "Date".to_string(),
        "Location".to_string(),
        "Type".to_string(),
        "Fav".to_string(),
    ]);
    for p in photos {
        let date = p
            .date_taken
            .as_deref()
            .map(short_date)
            .unwrap_or_else(|| "—".into());
        let loc = format_location(p.city.as_deref(), p.state.as_deref(), p.country.as_deref());
        t.add_row(vec![
            p.id.to_string(),
            p.filename.clone(),
            date,
            loc,
            p.file_type.clone().unwrap_or_else(|| "?".to_string()),
            if p.is_favorite {
                "★".to_string()
            } else {
                "".to_string()
            },
        ]);
    }
    println!("{t}");
    println!("\n{} photo(s).", photos.len());
}

/// print_photo_detail - Prints photo detail to stdout.
fn print_photo_detail(p: &Photo) {
    let mut t = Table::new();
    t.set_header(vec!["Field".to_string(), "Value".to_string()]);
    t.add_row(vec!["ID".to_string(), p.id.to_string()]);
    t.add_row(vec![
        "UUID".to_string(),
        p.uuid.clone().unwrap_or_else(|| "—".to_string()),
    ]);
    t.add_row(vec!["Filename".to_string(), p.filename.clone()]);
    t.add_row(vec![
        "Caption".to_string(),
        p.caption.clone().unwrap_or_else(|| "—".to_string()),
    ]);
    t.add_row(vec![
        "Dimensions".to_string(),
        format!("{}×{}", p.width.unwrap_or(0), p.height.unwrap_or(0)),
    ]);
    t.add_row(vec![
        "File type".to_string(),
        p.file_type.clone().unwrap_or_else(|| "?".to_string()),
    ]);
    t.add_row(vec![
        "Content type".to_string(),
        p.content_type.clone().unwrap_or_else(|| "?".to_string()),
    ]);
    t.add_row(vec![
        "File size".to_string(),
        fmt_bytes(p.file_size.unwrap_or(0)),
    ]);
    t.add_row(vec![
        "Date taken".to_string(),
        p.date_taken.clone().unwrap_or_else(|| "—".to_string()),
    ]);
    t.add_row(vec![
        "Location".to_string(),
        format_location(p.city.as_deref(), p.state.as_deref(), p.country.as_deref()),
    ]);
    t.add_row(vec![
        "Camera".to_string(),
        format!(
            "{} {}",
            p.exif_make.as_deref().unwrap_or(""),
            p.exif_model.as_deref().unwrap_or("")
        )
        .trim()
        .to_string(),
    ]);
    t.add_row(vec![
        "Favorite".to_string(),
        if p.is_favorite {
            "yes".to_string()
        } else {
            "no".to_string()
        },
    ]);
    t.add_row(vec![
        "Locked".to_string(),
        if p.is_locked {
            "yes".to_string()
        } else {
            "no".to_string()
        },
    ]);
    t.add_row(vec![
        "Trashed".to_string(),
        if p.is_trash {
            "yes".to_string()
        } else {
            "no".to_string()
        },
    ]);
    println!("{t}");
}

/// fmt_bytes - Formats fmt bytes.
fn fmt_bytes(n: i64) -> String {
    let mut n = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if n.abs() < 1024.0 || unit == "TB" {
            return format!("{:.1} {unit}", n);
        }
        n /= 1024.0;
    }
    format!("{:.1} PB", n)
}

/// short_date - Performs short date.
fn short_date(iso: &str) -> String {
    // Backend returns RFC3339; trim to YYYY-MM-DD for compact display.
    if let Some((d, _)) = iso.split_once('T') {
        return d.to_string();
    }
    iso.to_string()
}

/// format_location - Formats format location.
fn format_location(city: Option<&str>, state: Option<&str>, country: Option<&str>) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(c) = city {
        parts.push(c);
    }
    if let Some(s) = state {
        parts.push(s);
    }
    if let Some(c) = country {
        parts.push(c);
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(", ")
    }
}

/// paint_status - Performs paint status.
fn paint_status(s: &str) -> String {
    // No color escapes (terminal-agnostic); keep it plain but readable.
    match s.to_lowercase().as_str() {
        "ok" => format!("{s} ✅"),
        "degraded" => format!("{s} ⚠"),
        _ => format!("{s} ●"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_view_command_parsing() {
        // Test `prism view /tmp/photo.jpg`
        let parsed = Cli::try_parse_from(["prism", "view", "/tmp/photo.jpg"]).unwrap();
        match parsed.command {
            Command::View { path } => assert_eq!(path, "/tmp/photo.jpg"),
            _ => panic!("Expected Command::View"),
        }
    }

    #[test]
    fn test_safe_mode_is_a_global_flag() {
        let parsed = Cli::try_parse_from(["prism", "--safe-mode", "status"]).unwrap();
        assert!(parsed.safe_mode);
        assert!(!Cli::try_parse_from(["prism", "status"]).unwrap().safe_mode);
    }

    #[test]
    fn test_safe_mode_notice_echoes_the_invocation_without_the_flag() {
        let notice = safe_mode_notice(
            ["--safe-mode", "photos", "delete", "12"]
                .iter()
                .map(|arg| arg.to_string()),
        );
        assert_eq!(notice, "[safe mode] no request sent: prism photos delete 12");
    }
}
