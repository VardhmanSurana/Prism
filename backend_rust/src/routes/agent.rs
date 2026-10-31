use axum::{
    extract::{Multipart, Path, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::fs;
use uuid::Uuid;

use crate::models::{
    AgentChatRequest, AgentMessage, AgentMessageRow, AgentSession, AgentUploadResponse, Photo,
};
use crate::routes::agent_retrieval;
use crate::AppState;

/// percent_encode - Performs percent encode.
fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{:02X}", b),
        })
        .collect()
}

#[derive(Deserialize)]
pub struct CreateSessionPayload {
    pub title: Option<String>,
}

#[derive(Deserialize)]
pub struct RenameSessionPayload {
    pub title: String,
}

/// GET /api/v1/agent/sessions - List all agent sessions
pub async fn list_sessions(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<AgentSession>>, (StatusCode, String)> {
    let sessions = sqlx::query_as::<_, AgentSession>(
        "SELECT id, uuid, title, created_at, updated_at FROM agent_sessions ORDER BY updated_at DESC"
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    Ok(Json(sessions))
}

/// POST /api/v1/agent/sessions - Create new agent session
pub async fn create_session(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateSessionPayload>,
) -> Result<Json<AgentSession>, (StatusCode, String)> {
    let session_uuid = Uuid::new_v4().to_string();
    let title = payload.title.unwrap_or_else(|| "New Chat".to_string());

    sqlx::query("INSERT INTO agent_sessions (uuid, title) VALUES (?, ?)")
        .bind(&session_uuid)
        .bind(&title)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let session = sqlx::query_as::<_, AgentSession>(
        "SELECT id, uuid, title, created_at, updated_at FROM agent_sessions WHERE uuid = ?",
    )
    .bind(&session_uuid)
    .fetch_one(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(session))
}

/// GET /api/v1/agent/sessions/:id - Get session messages
pub async fn get_session(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let session = sqlx::query_as::<_, AgentSession>(
        "SELECT id, uuid, title, created_at, updated_at FROM agent_sessions WHERE uuid = ? OR CAST(id AS TEXT) = ?"
    )
    .bind(&session_id)
    .bind(&session_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if session.is_none() {
        return Err((StatusCode::NOT_FOUND, "Session not found".to_string()));
    }

    let rows = sqlx::query_as::<_, AgentMessageRow>(
        "SELECT id, session_id, role, content, photos_json, plan_json, tools_json, attached_image_json, graph_context_json, created_at FROM agent_messages WHERE session_id = ? ORDER BY id ASC"
    )
    .bind(&session_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut messages: Vec<AgentMessage> = Vec::new();
    for r in rows {
        let photos: Option<Vec<Photo>> = r.photos_json.and_then(|s| serde_json::from_str(&s).ok());
        let plan: Option<Value> = r.plan_json.and_then(|s| serde_json::from_str(&s).ok());
        let tools: Option<Vec<Value>> = r.tools_json.and_then(|s| serde_json::from_str(&s).ok());
        let attached_image: Option<Value> = r
            .attached_image_json
            .and_then(|s| serde_json::from_str(&s).ok());
        // Media-graph context (M2 §3.6): lenient decode mirroring photos_json —
        // NULL/absent/malformed → None rather than a failed request.
        let graph_context: Option<Value> = r
            .graph_context_json
            .and_then(|s| serde_json::from_str(&s).ok());

        messages.push(AgentMessage {
            id: Some(r.id),
            uuid: Some(r.session_id),
            role: r.role,
            content: r.content,
            photos,
            plan,
            tools,
            total_candidates: None,
            attached_image,
            graph_context,
        });
    }

    Ok(Json(json!({
        "session": session,
        "messages": messages
    })))
}

/// PATCH /api/v1/agent/sessions/:id - Rename session
pub async fn rename_session(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Json(payload): Json<RenameSessionPayload>,
) -> Result<StatusCode, (StatusCode, String)> {
    sqlx::query(
        "UPDATE agent_sessions SET title = ?, updated_at = CURRENT_TIMESTAMP WHERE uuid = ? OR CAST(id AS TEXT) = ?"
    )
    .bind(&payload.title)
    .bind(&session_id)
    .bind(&session_id)
    .execute(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(StatusCode::OK)
}

/// DELETE /api/v1/agent/sessions/:id - Delete session
pub async fn delete_session(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    sqlx::query("DELETE FROM agent_messages WHERE session_id = ?")
        .bind(&session_id)
        .execute(&state.db)
        .await
        .ok();

    sqlx::query("DELETE FROM agent_sessions WHERE uuid = ? OR CAST(id AS TEXT) = ?")
        .bind(&session_id)
        .bind(&session_id)
        .execute(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(StatusCode::OK)
}

/// POST /api/v1/agent/upload_image - Upload single image for Ask Image mode
pub async fn upload_image(
    State(_state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<Json<AgentUploadResponse>, (StatusCode, String)> {
    let mut file_path = String::new();
    let mut file_url = String::new();

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            let filename = field
                .file_name()
                .unwrap_or("uploaded_image.jpg")
                .to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

            let target_dir = std::path::Path::new("uploads/agent");
            fs::create_dir_all(target_dir).await.ok();

            let unique_name = format!("{}_{}", Uuid::new_v4().simple(), filename);
            let dest_path = target_dir.join(&unique_name);
            fs::write(&dest_path, &data)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

            file_path = dest_path.to_string_lossy().to_string();
            file_url = format!(
                "http://127.0.0.1:8269/local?path={}",
                percent_encode(&file_path)
            );
            break;
        }
    }

    if file_path.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "No file uploaded".to_string()));
    }

    Ok(Json(AgentUploadResponse {
        image_path: file_path,
        image_url: file_url,
    }))
}

/// POST /api/v1/agent/preload - Model warming
pub async fn preload_model(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.ml_client.llm.preload_agent().await {
        Ok(_) => Ok(Json(json!({ "status": "preloaded", "model": "gemma-4b" }))),
        Err(e) => {
            tracing::warn!("[Agent] Preload model notice: {}", e);
            Ok(Json(
                json!({ "status": "unavailable", "model": "gemma-4b", "error": e }),
            ))
        }
    }
}

/// POST /api/v1/agent/chat - Dual-mode multimodal agent endpoint (Ask Image vs Search Prism)
pub async fn chat(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AgentChatRequest>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let session_id = payload
        .session_id
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let query = payload.message.trim().to_string();
    let query_lower = query.to_lowercase();
    let has_image = payload.image_path.is_some();

    // Store User Message
    sqlx::query(
        "INSERT INTO agent_messages (session_id, role, content, attached_image_json) VALUES (?, 'user', ?, ?)"
    )
    .bind(&session_id)
    .bind(&query)
    .bind(payload.image_path.as_ref().map(|p| json!({"path": p}).to_string()))
    .execute(&state.db)
    .await
    .ok();

    // Auto-update session title if default. Truncate by characters, not bytes:
    // slicing at a fixed byte offset panics on multi-byte UTF-8 input.
    let title_preview: String = query.chars().take(30).collect();
    let session_title = if query.chars().count() > 30 {
        format!("{}...", title_preview)
    } else {
        query.clone()
    };
    sqlx::query(
        "UPDATE agent_sessions SET title = ?, updated_at = CURRENT_TIMESTAMP WHERE uuid = ? AND (title = 'New Chat' OR title IS NULL)"
    )
    .bind(session_title)
    .bind(&session_id)
    .execute(&state.db)
    .await
    .ok();

    let mut body_chunks = Vec::new();

    /// push_clarification - Ships the clarify contract (spec §3.2, chunks from the
    /// former inline ambiguity block): a `progress` chunk with
    /// `plan.intent = "ambiguity_check"`, a `result` chunk with `photos: []`, and
    /// the clarification persistence insert. Shared verbatim by the router probe
    /// and the empty-retrieval fallback — never duplicated.
    async fn push_clarification(
        state: &Arc<AppState>,
        session_id: &str,
        body_chunks: &mut Vec<String>,
    ) {
        let detail_chunk = json!({
            "type": "progress",
            "detail": "Analyzing user prompt for parameters...",
            "plan": { "intent": "ambiguity_check", "status": "ambiguous" },
            "tools": []
        })
        .to_string()
            + "\n";
        body_chunks.push(detail_chunk);

        let clarification_text = "I notice your search query is broad. Could you clarify:\n1. Which year or date range are you looking for?\n2. Is there a specific location (e.g. Hawaii, Paris) or person identity you'd like to filter by?";
        let result_chunk = json!({
            "type": "result",
            "text": clarification_text,
            "photos": []
        })
        .to_string()
            + "\n";
        body_chunks.push(result_chunk);

        // Save Assistant Clarification Message
        sqlx::query(
            "INSERT INTO agent_messages (session_id, role, content) VALUES (?, 'assistant', ?)",
        )
        .bind(session_id)
        .bind(clarification_text)
        .execute(&state.db)
        .await
        .ok();
    }

    // MODE 1: Ask Image (Single-Image Interrogation)
    if has_image
        || query_lower.contains("inspect")
        || query_lower.contains("analyze photo")
        || query_lower.contains("describe this image")
    {
        let progress_chunk = json!( {
            "type": "progress",
            "detail": "Interrogating single image via YOLO detection, SAM segmentation, OCR, and EXIF analysis...",
            "plan": { "mode": "ask_image", "tools": ["detect_objects", "segment_region", "extract_ocr_regions", "extract_exif_metadata"] },
            "tools": ["detect_objects", "segment_region", "extract_ocr_regions", "extract_exif_metadata"]
        }).to_string() + "\n";
        body_chunks.push(progress_chunk);

        let img_ref = payload.image_path.as_deref().unwrap_or("attached photo");
        let mut text_parts: Vec<String> = Vec::new();
        text_parts.push(format!("Single-Image Analysis for `{}`:\n", img_ref));

        match crate::services::interrogate::run_interrogate(
            img_ref,
            Some(&query),
            &state.ml_client.llm,
            &state.db,
        )
        .await
        {
            Ok(result) => {
                let data = serde_json::to_value(result).unwrap_or(serde_json::json!({}));
                if let Some(exif) = data.get("exif").and_then(|v| v.as_object()) {
                    if !exif.is_empty() {
                        text_parts.push("**EXIF Metadata**:".into());
                        for (k, v) in exif {
                            text_parts.push(format!("- {}: {}", k, v));
                        }
                    }
                }
                if let Some(objects) = data.get("objects").and_then(|v| v.as_array()) {
                    if !objects.is_empty() {
                        text_parts.push(format!("\n**Detected Objects** ({}):", objects.len()));
                        for obj in objects.iter().take(10) {
                            let label = obj
                                .get("label")
                                .and_then(|v| v.as_str())
                                .unwrap_or("object");
                            let conf = obj
                                .get("confidence")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0);
                            text_parts.push(format!("- {} ({:.0}%)", label, conf * 100.0));
                        }
                    }
                }
                if let Some(ocr) = data.get("ocr").and_then(|v| v.as_object()) {
                    if let Some(status) = ocr.get("status").and_then(|v| v.as_str()) {
                        if status == "success" || status == "empty" {
                            if let Some(text) = ocr.get("text").and_then(|v| v.as_str()) {
                                if !text.trim().is_empty() {
                                    text_parts.push(format!("\n**OCR Text**:\n> {}", text.trim()));
                                }
                            }
                        }
                    }
                }
                if let Some(vision) = data.get("vision").and_then(|v| v.as_object()) {
                    if let Some(caption) = vision.get("caption").and_then(|v| v.as_str()) {
                        if !caption.is_empty() {
                            text_parts.push(format!("\n**Caption**: {}", caption));
                        }
                    }
                    if let Some(tags) = vision.get("tags").and_then(|v| v.as_array()) {
                        if !tags.is_empty() {
                            let tag_str: Vec<String> = tags
                                .iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect();
                            text_parts.push(format!("\n**Tags**: {}", tag_str.join(", ")));
                        }
                    }
                }
            }
            Err(err) => {
                text_parts.push(format!("\n_Interrogation backend unavailable: {}_", err));
            }
        }

        let response_text = text_parts.join("\n");
        let result_chunk = json!( {
            "type": "result",
            "text": response_text,
            "photos": []
        })
        .to_string()
            + "\n";
        body_chunks.push(result_chunk);

        sqlx::query(
            "INSERT INTO agent_messages (session_id, role, content) VALUES (?, 'assistant', ?)",
        )
        .bind(&session_id)
        .bind(&response_text)
        .execute(&state.db)
        .await
        .ok();

        return Ok((
            [("Content-Type", "application/x-ndjson")],
            body_chunks.join(""),
        ));
    }

    // MODE 2: Search Prism — orchestrated multi-tool retrieval
    // (docs/spec/media-graph.md §3.1–3.2).
    // Enforce strictly: is_locked = 0 (Zero-Trust Privacy Protocol) — hard
    // predicates live inside `execute_retrieval` (spec D7).
    let is_summary_request = query_lower.contains("summarize")
        || query_lower.contains("summary")
        || query_lower.contains("timeline")
        || query_lower.contains("how many")
        || query_lower.contains("count");

    // Mode router (§3.2): deterministic-first. A summary request goes to
    // summary mode; otherwise a cheap probe (fused limit 5 + semantic 8) must
    // demonstrate a hit, or we down-shift to the clarify contract.
    //
    // ── Media-graph M4 (§3.7): focus-context injection ──
    // A follow-up turn resolves against the session's persisted CLUSTERS, not
    // the transcript (Intent §2.3): pure-attribute queries get the device
    // aggregation, everything else semantic ranking inside the cluster
    // universe. Summary turns never consume focus (summary stays graph-free,
    // §3.6); an unknown/stale active_cluster_id degrades to the unfocused
    // path — never an error.
    let mut focus_seeds: Option<Vec<i64>> = None;
    let mut focused_turn: Option<(agent_retrieval::Retrieval, Option<String>)> = None;
    if !is_summary_request {
        let focus =
            agent_retrieval::load_focus(&state, &session_id, payload.active_cluster_id.as_deref())
                .await;
        if let Some(focus) = focus {
            focus_seeds = Some(focus.seed_ids.clone());
            if agent_retrieval::is_device_attribute_followup(&query_lower) {
                focused_turn = Some({
                    let (retrieval, text) =
                        agent_retrieval::device_answer(&state, &focus, &query).await;
                    (retrieval, Some(text))
                });
            } else {
                focused_turn =
                    agent_retrieval::focused_retrieval(&state, &query, &query_lower, &focus, 30)
                        .await
                        .map(|retrieval| (retrieval, None));
            }
        }
    }
    let focus_turn = focused_turn.is_some();

    let (retrieval, text_override) = match focused_turn {
        // Focused turn: the focus-scoped retrieval already ran; the router
        // probe is skipped (§3.7 — a focus hit must never down-shift to
        // clarify) and the global pass below does not run.
        Some((retrieval, text)) => (retrieval, text),
        None => {
            if !is_summary_request {
                let probe = agent_retrieval::probe_retrieval(&state, &query).await;
                if probe.photos.is_empty()
                    && probe.top_semantic_score < agent_retrieval::CLARIFY_SCORE_FLOOR
                {
                    push_clarification(&state, &session_id, &mut body_chunks).await;
                    return Ok((
                        [("Content-Type", "application/x-ndjson")],
                        body_chunks.join(""),
                    ));
                }
            }

            // Note: the old inline query's `is_favorite` semantics (agent.rs:450-452:
            // query contains "favorite"/"starred" → results must be favorites) are
            // preserved centrally — `execute_retrieval` pins `is_favorite = 1` at the
            // final row fetch, with `search_content` supplying the attribute facets.
            let retrieval =
                agent_retrieval::execute_retrieval(&query, &query_lower, &state, 30).await;
            (retrieval, None)
        }
    };

    // §3.2: an empty retrieval is the only hard down-shift signal — clarify
    // instead of fabricating a summary row count. A focused device turn may
    // legitimately answer "nothing recorded" without photos; it never
    // down-shifts (the focus scope already said what it could).
    if !is_summary_request && retrieval.photos.is_empty() && !focus_turn {
        push_clarification(&state, &session_id, &mut body_chunks).await;
        return Ok((
            [("Content-Type", "application/x-ndjson")],
            body_chunks.join(""),
        ));
    }

    // Honest tools chunk (§3.1): statuses reflect what each tool actually did.
    body_chunks.push(
        agent_retrieval::tools_progress_chunk(&retrieval, is_summary_request).to_string() + "\n",
    );

    let photo_count = retrieval.photos.len();
    let response_text = if let Some(text) = text_override {
        // §3.7 pure-attribute answer (device aggregation): ready-made text.
        text
    } else if is_summary_request {
        format!(
            "### Prism AI Library Summary & Timeline\n\nFound **{}** media items matching your search criteria (`{}`).\n\n- **Distribution**: Most photos were captured between recent trips and key events.\n- **Top Highlights**: Spatiotemporal clusters identify distinct photo groupings with complete metadata.",
            photo_count, query
        )
    } else {
        let mut text = format!(
            "Found {} photos matching your request for `{}`.",
            photo_count, query
        );
        if let Some(suggestion) = agent_retrieval::soft_clarify_suggestion(&retrieval, &query) {
            // §3.2 soft ambiguity: single-tool hit on a broad query — suggest,
            // never block.
            text.push_str(&suggestion);
        }
        text
    };

    let universe_size = retrieval.total_candidates();
    let photos = retrieval.photos;

    // Media-graph M2 (§3.6): focus mode derives clusters in-process
    // (spec budget < 30 ms) and adds `clusters` + `graph_mode: true` to the
    // result chunk — summary/clarify stay graph-free by contract.
    let is_focus = !is_summary_request;
    let photo_ids: Vec<i64> = photos.iter().map(|p| p.id).collect();
    let clusters = if is_focus {
        crate::services::cluster::derive_clusters(&state, &photo_ids).await
    } else {
        vec![]
    };

    let result_chunk = if is_focus {
        json!({
            "type": "result",
            "text": response_text,
            "photos": photos,
            "clusters": clusters,
            "graph_mode": true
        })
    } else {
        json!({
            "type": "result",
            "text": response_text,
            "photos": photos
        })
    };
    let result_chunk = result_chunk.to_string() + "\n";
    body_chunks.push(result_chunk);

    // Save Assistant Response to Session. Focus turns persist the versioned
    // graph context (§3.6, D6): {v:1, graph_mode, active_cluster_id,
    // clusters[top-3 hubs], universe_size}; clarify/summary rows leave the
    // column NULL.
    let photos_json: Option<String> = serde_json::to_string(&photos).ok();
    // M4 (§3.7): on a focus turn the pointer rides the persisted payload.
    // Cluster ids are per-derivation (c1..cN), so the CLIENT's id maps to the
    // NEW cluster sharing the highest seed overlap with the resolved focus's
    // seeds (documented §3.7 deviation — a naive pointer copy would dangle on
    // the next turn). Overlap 0 / non-focus turns → null.
    let active_pointer: Option<String> = if focus_turn {
        focus_seeds.as_ref().and_then(|seeds| {
            let mut best: Option<(&crate::services::cluster::Cluster, usize)> = None;
            for c in &clusters {
                let overlap = c.seed_ids.iter().filter(|s| seeds.contains(s)).count();
                if overlap > 0 && best.map(|(_, b)| overlap > b).unwrap_or(true) {
                    best = Some((c, overlap));
                }
            }
            best.map(|(c, _)| c.id.clone())
        })
    } else {
        None
    };
    let graph_context_json: Option<String> = if is_focus {
        let mut persisted: Vec<Value> = Vec::with_capacity(clusters.len());
        for c in &clusters {
            let hubs = crate::services::cluster::top_hubs(&state, &c.seed_ids).await;
            persisted.push(json!({
                "id": c.id,
                "label": c.label,
                "seed_ids": c.seed_ids,
                "hubs": hubs
                    .iter()
                    .take(3)
                    .map(|h| json!({"hub": h.hub, "label": h.label, "members": h.members}))
                    .collect::<Vec<_>>()
            }));
        }
        let graph_context = json!({
            "v": 1,
            "graph_mode": true,
            "active_cluster_id": active_pointer,
            "clusters": persisted,
            "universe_size": universe_size
        });
        Some(graph_context.to_string())
    } else {
        None
    };
    sqlx::query(
        "INSERT INTO agent_messages (session_id, role, content, photos_json, graph_context_json) VALUES (?, 'assistant', ?, ?, ?)"
    )
    .bind(&session_id)
    .bind(&response_text)
    .bind(photos_json)
    .bind(graph_context_json)
    .execute(&state.db)
    .await
    .ok();

    Ok((
        [("Content-Type", "application/x-ndjson")],
        body_chunks.join(""),
    ))
}

/// GET /api/v1/agent/uploads/:filename — Serve an uploaded agent image.
pub async fn serve_agent_upload(
    Path(filename): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: invalid filename".to_string(),
        ));
    }

    let upload_dir = std::env::var("AGENT_UPLOAD_DIR")
        .unwrap_or_else(|_| "/tmp/prism_agent_uploads".to_string());

    let dir_path = std::path::Path::new(&upload_dir);
    if !dir_path.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            "Upload directory not found".to_string(),
        ));
    }
    let canonical_dir = dir_path.canonicalize().map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Invalid upload directory".to_string(),
        )
    })?;

    let file_path = dir_path.join(&filename);
    let canonical_file = file_path
        .canonicalize()
        .map_err(|_| (StatusCode::NOT_FOUND, "File not found".to_string()))?;

    if !canonical_file.starts_with(&canonical_dir) {
        return Err((
            StatusCode::FORBIDDEN,
            "Access denied: path traversal detected".to_string(),
        ));
    }

    if !canonical_file.exists() {
        return Err((StatusCode::NOT_FOUND, "File not found".to_string()));
    }

    Ok(Json(json!({
        "status": "success",
        "filename": filename,
        "path": file_path.to_string_lossy(),
    })))
}
