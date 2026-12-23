//! Relay client: the home server dials **out** to a Prism relay and holds the
//! socket open, so the library is reachable from anywhere without an inbound
//! port or a port-forward on the home router.
//!
//! The relay is an opaque pipe. Every frame is AES-256-GCM encrypted with a
//! key derived from `PRISM_RELAY_SECRET`, a secret shared only between the
//! home server and its remote clients — the relay never sees it, never sees a
//! path, a session token, or a photo. The relay knows `PRISM_RELAY_TOKEN` for
//! tunnel registration, and checks the `client_auth` digest we present against
//! the digest presented by remote clients.
//!
//! Replayed requests against the local backend deliberately **lose loopback
//! trust**: `x-prism-relay-bridge: 1` is injected here, after decryption, so a
//! remote client cannot strip it. The auth gate refuses loopback machine-owner
//! rights on requests carrying that header, so a relayed request must present
//! a real session or API key. Relay settings are off by default.

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;

const NONCE_LEN: usize = 12;

#[derive(Deserialize)]
struct IncomingFrame {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    body: String,
}

#[derive(Serialize)]
struct ResponseStartFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    body: String,
}

#[derive(Serialize)]
struct ResponseChunkFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    body: String,
    final_chunk: bool,
}

#[derive(Deserialize)]
struct RequestEnvelope {
    method: String,
    path: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: String,
}

#[derive(Serialize)]
struct ResponseStartEnvelope {
    status: u16,
    headers: HashMap<String, String>,
}

/// What the relay connection needs to know.
pub struct RelayConfig {
    /// e.g. `wss://relay.example.com` or `ws://127.0.0.1:8270`
    pub url: String,
    /// Shared with the relay, authenticates the tunnel and client requests.
    pub token: String,
    /// Never sent to the relay; derives the E2E key and `client_auth` digest.
    pub secret: String,
    /// The device id the relay keys this tunnel under.
    pub device: String,
    /// Where the local backend listens.
    pub local_port: u16,
}

impl RelayConfig {
    /// Reads the relay settings from the DB-backed advanced config + encrypted
    /// `relay_token` and `relay_secret` secrets. Returns None unless all three
    /// of URL, token and secret are set.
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
        let secret = crate::services::secrets::get_secret(db, master_key, "relay_secret")
            .await
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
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
            secret,
            device,
            local_port,
        })
    }

    /// Reads the relay settings from the environment. Returns None when the
    /// relay is not configured, which is the default.
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("PRISM_RELAY_URL").ok()?;
        let token = std::env::var("PRISM_RELAY_TOKEN").ok()?;
        let secret = std::env::var("PRISM_RELAY_SECRET").ok()?;
        if url.trim().is_empty() || token.trim().is_empty() || secret.trim().is_empty() {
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
            secret,
            device,
            local_port,
        })
    }

    fn client_auth(&self) -> String {
        hex::encode(Sha256::digest(
            format!("prism-relay-auth-v1:{}", self.secret).as_bytes(),
        ))
    }

    fn e2e_key(&self) -> [u8; 32] {
        let digest = Sha256::digest(format!("prism-relay-e2e-v1:{}", self.secret).as_bytes());
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        key
    }

    fn aad(&self, id: &str, seq: u32) -> String {
        format!("prism-relay-v2|{}|{id}|{seq}", self.device)
    }

    fn connect_url(&self) -> String {
        let base = self.url.trim_end_matches('/');
        format!(
            "{base}/relay/connect?device={}&token={}&client_auth={}",
            urlencode(&self.device),
            urlencode(&self.token),
            self.client_auth()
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

fn encrypt(key: &[u8; 32], aad: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use rand::RngCore;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), aes_gcm::aead::Payload { msg: plaintext, aad: aad.as_bytes() })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn decrypt(key: &[u8; 32], aad: &str, sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err("frame too short".to_string());
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    cipher
        .decrypt(
            Nonce::from_slice(&sealed[..NONCE_LEN]),
            aes_gcm::aead::Payload {
                msg: &sealed[NONCE_LEN..],
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "frame failed authentication".to_string())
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

type SplitSink = futures::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    Message,
>;

async fn send_frame(sink: &Arc<Mutex<SplitSink>>, frame: String) -> Result<(), String> {
    sink.lock()
        .await
        .send(Message::Text(frame.into()))
        .await
        .map_err(|e| e.to_string())
}

async fn connect_once(config: &RelayConfig) -> Result<(), String> {
    let url = config.connect_url();
    let (socket, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!("relay tunnel established to {}", config.url);

    let (sink, mut stream) = socket.split();
    let sink = Arc::new(Mutex::new(sink));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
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
        let cfg = Arc::new(RelayConfig {
            url: config.url.clone(),
            token: config.token.clone(),
            secret: config.secret.clone(),
            device: config.device.clone(),
            local_port: config.local_port,
        });
        let sink = Arc::clone(&sink);
        let client = client.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_request(&client, &cfg, &sink, &frame).await {
                tracing::warn!("relay request {} failed: {e}", frame.id);
            }
        });
    }
    Ok(())
}

async fn handle_request(
    client: &reqwest::Client,
    config: &RelayConfig,
    sink: &Arc<Mutex<SplitSink>>,
    frame: &IncomingFrame,
) -> Result<(), String> {
    let key = config.e2e_key();
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(&frame.body)
        .map_err(|_| "invalid base64 frame".to_string())?;

    // Decrypt the request envelope. If authentication fails, answer with an
    // encrypted 401 so a legitimate client gets a clean error rather than a
    // timeout.
    let envelope = match decrypt(&key, &config.aad(&frame.id, 0), &sealed)
        .ok()
        .and_then(|plain| serde_json::from_slice::<RequestEnvelope>(&plain).ok())
    {
        Some(env) => env,
        None => {
            return send_error(sink, config, &frame.id, 401, "unauthorized").await;
        }
    };

    if !envelope.path.starts_with("/api/") && envelope.path != "/health" {
        return send_error(sink, config, &frame.id, 404, "not found").await;
    }

    let url = format!("http://127.0.0.1:{}{}", config.local_port, envelope.path);
    let method = reqwest::Method::from_bytes(envelope.method.as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let body = base64::engine::general_purpose::STANDARD
        .decode(&envelope.body)
        .unwrap_or_default();

    let mut request = client.request(method, &url).body(body);
    for (name, value) in &envelope.headers {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host" | "content-length" | "connection" | "transfer-encoding" | "x-prism-relay-bridge"
        ) {
            continue;
        }
        request = request.header(name, value);
    }
    // Injected after decryption: the auth gate refuses loopback-trust
    // machine-owner rights on relayed requests.
    request = request.header("x-prism-relay-bridge", "1");

    let response = match request.send().await {
        Ok(response) => response,
        Err(e) => {
            return send_error(
                sink,
                config,
                &frame.id,
                502,
                &format!("local backend unreachable: {e}"),
            )
            .await;
        }
    };

    let status = response.status().as_u16();
    let mut headers = HashMap::new();
    for (name, value) in response.headers().iter() {
        if let Ok(v) = value.to_str() {
            if !matches!(
                name.as_str(),
                "content-length" | "transfer-encoding" | "connection"
            ) {
                headers.insert(name.as_str().to_string(), v.to_string());
            }
        }
    }
    let start = serde_json::to_vec(&ResponseStartEnvelope { status, headers })
        .map_err(|e| e.to_string())?;
    let start_sealed = encrypt(&key, &config.aad(&frame.id, 0), &start)?;
    let start_frame = ResponseStartFrame {
        kind: "response_start",
        id: frame.id.clone(),
        body: base64::engine::general_purpose::STANDARD.encode(&start_sealed),
    };
    send_frame(sink, serde_json::to_string(&start_frame).map_err(|e| e.to_string())?).await?;

    let mut seq: u32 = 1;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| e.to_string())?;
        let sealed = encrypt(&key, &config.aad(&frame.id, seq), &bytes)?;
        let out = ResponseChunkFrame {
            kind: "response_chunk",
            id: frame.id.clone(),
            body: base64::engine::general_purpose::STANDARD.encode(&sealed),
            final_chunk: false,
        };
        send_frame(sink, serde_json::to_string(&out).map_err(|e| e.to_string())?).await?;
        seq += 1;
    }
    // Always terminate with an explicit final (possibly empty) frame.
    let sealed = encrypt(&key, &config.aad(&frame.id, seq), b"")?;
    let out = ResponseChunkFrame {
        kind: "response_chunk",
        id: frame.id.clone(),
        body: base64::engine::general_purpose::STANDARD.encode(&sealed),
        final_chunk: true,
    };
    send_frame(sink, serde_json::to_string(&out).map_err(|e| e.to_string())?).await?;
    Ok(())
}

async fn send_error(
    sink: &Arc<Mutex<SplitSink>>,
    config: &RelayConfig,
    id: &str,
    status: u16,
    message: &str,
) -> Result<(), String> {
    let key = config.e2e_key();
    let start = serde_json::to_vec(&ResponseStartEnvelope {
        status,
        headers: HashMap::from([("content-type".to_string(), "text/plain".to_string())]),
    })
    .map_err(|e| e.to_string())?;
    let start_sealed = encrypt(&key, &config.aad(id, 0), &start)?;
    let chunk_sealed = encrypt(&key, &config.aad(id, 1), message.as_bytes())?;
    for json in [
        serde_json::to_string(&ResponseStartFrame {
            kind: "response_start",
            id: id.to_string(),
            body: base64::engine::general_purpose::STANDARD.encode(&start_sealed),
        })
        .map_err(|e| e.to_string())?,
        serde_json::to_string(&ResponseChunkFrame {
            kind: "response_chunk",
            id: id.to_string(),
            body: base64::engine::general_purpose::STANDARD.encode(&chunk_sealed),
            final_chunk: true,
        })
        .map_err(|e| e.to_string())?,
    ] {
        send_frame(sink, json).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> RelayConfig {
        RelayConfig {
            url: "wss://relay.example.com/".to_string(),
            token: "a b/c".to_string(),
            secret: "a-secret-never-sent-to-the-relay".to_string(),
            device: "home".to_string(),
            local_port: 8269,
        }
    }

    #[test]
    fn connect_url_encodes_credentials_and_carries_client_auth() {
        let cfg = config();
        let url = cfg.connect_url();
        assert!(url.starts_with("wss://relay.example.com/relay/connect?device=home&token="));
        assert!(url.contains("a%20b%2Fc"), "token must be percent-encoded: {url}");
        assert!(
            url.contains(&format!("client_auth={}", cfg.client_auth())),
            "client_auth digest must be present"
        );
        assert!(!url.contains("a-secret-never-sent-to-the-relay"));
    }

    #[test]
    fn encryption_is_authenticated_and_bound_to_request() {
        let cfg = config();
        let key = cfg.e2e_key();
        let sealed = encrypt(&key, &cfg.aad("req-1", 0), b"hello").unwrap();
        assert_eq!(decrypt(&key, &cfg.aad("req-1", 0), &sealed).unwrap(), b"hello");
        assert!(decrypt(&key, &cfg.aad("req-2", 0), &sealed).is_err());
        assert!(decrypt(&key, &cfg.aad("req-1", 1), &sealed).is_err());
        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(decrypt(&key, &cfg.aad("req-1", 0), &tampered).is_err());
    }

    #[test]
    fn from_env_is_none_without_settings() {
        std::env::remove_var("PRISM_RELAY_URL");
        std::env::remove_var("PRISM_RELAY_TOKEN");
        std::env::remove_var("PRISM_RELAY_SECRET");
        assert!(RelayConfig::from_env().is_none());
    }

    #[tokio::test]
    async fn from_db_reads_url_device_and_sealed_secrets() {
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let key = [7u8; 32];
        let mut cfg = crate::services::app_config::AdvancedConfig::default();
        cfg.relay_url = Some("wss://relay.example.com".to_string());
        cfg.relay_device = Some("studio".to_string());
        crate::services::app_config::save(&pool, &cfg).await.unwrap();
        crate::services::secrets::set_secret(&pool, &key, "relay_token", "tok-123")
            .await
            .unwrap();
        crate::services::secrets::set_secret(&pool, &key, "relay_secret", "e2e-456")
            .await
            .unwrap();

        let relay = RelayConfig::from_db(&pool, &key, 8269).await.expect("configured");
        assert_eq!(relay.url, "wss://relay.example.com");
        assert_eq!(relay.device, "studio");
        assert_eq!(relay.token, "tok-123");
        assert_eq!(relay.secret, "e2e-456");
        assert_eq!(relay.local_port, 8269);
    }

    #[tokio::test]
    async fn from_db_is_none_without_secret() {
        let pool = crate::db::init_db("sqlite::memory:").await.unwrap();
        let mut cfg = crate::services::app_config::AdvancedConfig::default();
        cfg.relay_url = Some("wss://relay.example.com".to_string());
        crate::services::app_config::save(&pool, &cfg).await.unwrap();
        crate::services::secrets::set_secret(&pool, &[7u8; 32], "relay_token", "tok-123")
            .await
            .unwrap();
        assert!(RelayConfig::from_db(&pool, &[7u8; 32], 8269)
            .await
            .is_none());
    }

    /// Shared wire-format vector. The browser and mobile clients assert the
    /// same numbers, so a change on either side that breaks the format
    /// fails here too. Source: docs/relay-test-vectors.json.
    #[test]
    fn matches_the_shared_relay_test_vectors() {
        let cfg = RelayConfig {
            url: "wss://relay.example.com/".to_string(),
            token: "test-token".to_string(),
            secret: "prism-relay-test-secret".to_string(),
            device: "prism".to_string(),
            local_port: 8269,
        };
        let id = "11111111-2222-4333-8444-555555555555";

        assert_eq!(
            cfg.client_auth(),
            "0be9d7b80b6895d410b650fd6e09c74dde5003a10672fb4815c2edebe47d9bb9"
        );
        assert_eq!(
            hex::encode(cfg.e2e_key()),
            "2535a5ca4747bd8dfc87480fc123ccaacdfe8ffb6caee4f92fa7c183c1ce4e0a"
        );
        assert_eq!(
            cfg.aad(id, 0),
            "prism-relay-v2|prism|11111111-2222-4333-8444-555555555555|0"
        );

        let sealed = hex::decode(
            "000102030405060708090a0b20f5ec1a3371cc7018e6b53e49afe96dc0ae211bdeb\
             c823879447d477df5025c00a9cf44b438990a7d1a7f765d628d7635f6478a212a7fb\
             066207ecb732b6e049b549cbcf7e12fa971ba82877d341e2c1d24813436121673b12\
             12b0d37553fd3352be8e6e5cfc664cb02b51d6b5f7e80e845df0f",
        )
        .expect("hex");
        let plain = decrypt(&cfg.e2e_key(), &cfg.aad(id, 0), &sealed).expect("decrypts");
        assert_eq!(
            String::from_utf8(plain).expect("utf8"),
            r#"{"method":"GET","path":"/api/v1/photos?limit=1","headers":{"authorization":"Bearer test"},"body":""}"#
        );

        // The AAD binds the frame to its device and sequence, so a frame
        // replayed under a different id or seq must not authenticate.
        assert!(decrypt(&cfg.e2e_key(), &cfg.aad(id, 1), &sealed).is_err());
        assert!(decrypt(&cfg.e2e_key(), &cfg.aad("other-id", 0), &sealed).is_err());
    }
}
