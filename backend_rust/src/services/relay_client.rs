//! Relay client: the home server dials **out** to a Prism relay and holds the
//! socket open, so the library is reachable from anywhere without an inbound
//! port or a port-forward on the home router.
//!
//! The relay forwards opaque HTTP frames; this side replays each one against
//! the local backend on `127.0.0.1:<port>` and sends the answer back. Nothing
//! is decrypted or inspected here beyond what the local server already does,
//! and the relay never sees a vault item in the clear: a locked photo answers
//! 404 to the local server exactly as it would to a LAN client.
//!
//! Enabled by setting `PRISM_RELAY_URL` and `PRISM_RELAY_TOKEN` in the
//! environment (or the matching advanced settings). Off by default.

use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

#[derive(Deserialize)]
struct IncomingFrame {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    method: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: String,
}

#[derive(Serialize)]
struct ResponseFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

/// What the relay connection needs to know.
pub struct RelayConfig {
    /// e.g. `wss://relay.example.com` or `ws://127.0.0.1:8270`
    pub url: String,
    pub token: String,
    /// The device id the relay keys this tunnel under.
    pub device: String,
    /// Where the local backend listens.
    pub local_port: u16,
}

impl RelayConfig {
    /// Reads the relay settings from the DB-backed advanced config + encrypted
    /// `relay_token` secret. Returns None unless both URL and token are set.
    pub async fn from_db(
        db: &sqlx::SqlitePool,
        master_key: &[u8; 32],
        local_port: u16,
    ) -> Option<Self> {
        let cfg = crate::services::app_config::load(db).await;
        let url = cfg
            .relay_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())?
            .to_string();
        let token = crate::services::secrets::get_secret(db, master_key, "relay_token")
            .await
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())?;
        let device = cfg
            .relay_device
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .unwrap_or("prism")
            .to_string();
        Some(Self {
            url,
            token,
            device,
            local_port,
        })
    }

    /// Reads the relay settings from the environment. Returns None when the
    /// relay is not configured, which is the default.
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("PRISM_RELAY_URL").ok()?;
        let token = std::env::var("PRISM_RELAY_TOKEN").ok()?;
        if url.trim().is_empty() || token.trim().is_empty() {
            return None;
        }
        let device = std::env::var("PRISM_RELAY_DEVICE")
            .ok()
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "prism".to_string());
        let local_port = std::env::var("PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(8269);
        Some(Self {
            url,
            token,
            device,
            local_port,
        })
    }

    fn connect_url(&self) -> String {
        let base = self.url.trim_end_matches('/');
        format!(
            "{base}/relay/connect?device={}&token={}",
            urlencode(&self.device),
            urlencode(&self.token)
        )
    }
}

/// Minimal percent-encoding for the query string values.
fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Runs the tunnel forever, reconnecting with backoff when the socket drops.
pub async fn run(config: RelayConfig) {
    let mut backoff = Duration::from_secs(1);
    loop {
        match connect_once(&config).await {
            Ok(()) => {
                tracing::info!("relay tunnel closed; reconnecting");
                backoff = Duration::from_secs(1);
            }
            Err(e) => {
                tracing::warn!("relay tunnel error: {e}");
            }
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn connect_once(config: &RelayConfig) -> Result<(), String> {
    let url = config.connect_url();
    let (socket, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!("relay tunnel established to {}", config.url);

    let (mut sink, mut stream) = socket.split();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;

    while let Some(msg) = stream.next().await {
        let msg = msg.map_err(|e| e.to_string())?;
        let Message::Text(text) = msg else { continue };
        let Ok(frame) = serde_json::from_str::<IncomingFrame>(&text) else {
            continue;
        };
        if frame.kind != "request" {
            continue;
        }
        let response = forward_to_local(&client, config.local_port, &frame).await;
        let payload = serde_json::to_string(&response).map_err(|e| e.to_string())?;
        sink.send(Message::Text(payload.into()))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Replays one relayed request against the local backend and packages the
/// answer. A path that is not an API path is refused, so the tunnel cannot be
/// used to reach anything else on the machine.
async fn forward_to_local(
    client: &reqwest::Client,
    local_port: u16,
    frame: &IncomingFrame,
) -> ResponseFrame {
    if !frame.path.starts_with("/api/") && frame.path != "/health" {
        return ResponseFrame {
            kind: "response",
            id: frame.id.clone(),
            status: 404,
            headers: HashMap::new(),
            body: String::new(),
        };
    }
    let url = format!("http://127.0.0.1:{local_port}{}", frame.path);
    let method = reqwest::Method::from_bytes(frame.method.as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let body = base64::engine::general_purpose::STANDARD
        .decode(&frame.body)
        .unwrap_or_default();

    let mut request = client.request(method, &url).body(body);
    for (name, value) in &frame.headers {
        // Hop-by-hop and host headers are rewritten by the local client.
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host" | "content-length" | "connection" | "transfer-encoding"
        ) {
            continue;
        }
        request = request.header(name, value);
    }

    match request.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let mut headers = HashMap::new();
            for (name, value) in response.headers().iter() {
                if let Ok(v) = value.to_str() {
                    headers.insert(name.as_str().to_string(), v.to_string());
                }
            }
            let bytes = response.bytes().await.unwrap_or_default();
            ResponseFrame {
                kind: "response",
                id: frame.id.clone(),
                status,
                headers,
                body: base64::engine::general_purpose::STANDARD.encode(&bytes),
            }
        }
        Err(e) => ResponseFrame {
            kind: "response",
            id: frame.id.clone(),
            status: 502,
            headers: HashMap::new(),
            body: base64::engine::general_purpose::STANDARD
                .encode(format!("local backend unreachable: {e}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_url_encodes_the_token() {
        let config = RelayConfig {
            url: "wss://relay.example.com/".to_string(),
            token: "a b/c".to_string(),
            device: "home".to_string(),
            local_port: 8269,
        };
        let url = config.connect_url();
        assert!(url.starts_with("wss://relay.example.com/relay/connect?device=home&token="));
        assert!(url.contains("a%20b%2Fc"), "token must be percent-encoded: {url}");
    }

    #[test]
    fn from_env_is_none_without_settings() {
        std::env::remove_var("PRISM_RELAY_URL");
        std::env::remove_var("PRISM_RELAY_TOKEN");
        assert!(RelayConfig::from_env().is_none());
    }

    #[tokio::test]
    async fn from_db_reads_url_device_and_sealed_token() {
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let key = [7u8; 32];
        let mut cfg = crate::services::app_config::AdvancedConfig::default();
        cfg.relay_url = Some("wss://relay.example.com".to_string());
        cfg.relay_device = Some("studio".to_string());
        crate::services::app_config::save(&pool, &cfg).await.unwrap();
        crate::services::secrets::set_secret(&pool, &key, "relay_token", "tok-123")
            .await
            .unwrap();

        let relay = RelayConfig::from_db(&pool, &key, 8269).await.expect("configured");
        assert_eq!(relay.url, "wss://relay.example.com");
        assert_eq!(relay.device, "studio");
        assert_eq!(relay.token, "tok-123");
        assert_eq!(relay.local_port, 8269);
    }

    #[tokio::test]
    async fn from_db_is_none_without_token() {
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let mut cfg = crate::services::app_config::AdvancedConfig::default();
        cfg.relay_url = Some("wss://relay.example.com".to_string());
        crate::services::app_config::save(&pool, &cfg).await.unwrap();
        assert!(RelayConfig::from_db(&pool, &[7u8; 32], 8269).await.is_none());
    }
}
