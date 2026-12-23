//! Prism Relay — an opaque reverse tunnel.
//!
//! A Prism server on a home network dials **out** to this process and holds a
//! WebSocket open. A remote client (phone off Wi-Fi, browser anywhere) posts an
//! encrypted request to `/relay/<device>` and receives a streamed encrypted
//! response, without any inbound port on the home network.
//!
//! The relay is deliberately dumb: it never decrypts a frame, never sees a
//! path, a session token, or a photo. It routes by device id and request id.
//!
//! ## Two independent secrets
//!
//! * `PRISM_RELAY_TOKEN` authenticates the home server's tunnel **and** the
//!   remote client's HTTP request to the relay. The relay knows this secret.
//! * `PRISM_RELAY_SECRET` is shared only between the home server and its
//!   remote clients. It is **never** sent to the relay. The home server sends
//!   `client_auth = hex(SHA256("prism-relay-auth-v1:" || secret))` when it
//!   connects, and remote clients send the same value in `x-prism-relay-auth`.
//!   The relay checks the two hashes match in constant time. All frames are
//!   AES-256-GCM encrypted with `SHA256("prism-relay-e2e-v1:" || secret)`.
//!
//! ## Wire protocol
//!
//! Home -> relay:
//!   GET /relay/connect?device=<id>&token=<relay_token>&client_auth=<hex>
//! Relay -> home (WS JSON):
//!   { "type": "request", "id": "<uuid>", "body": "<b64 of nonce||ciphertext>" }
//! Home -> relay (WS JSON):
//!   { "type": "response_start", "id": "<uuid>", "body": "<b64>" }
//!   { "type": "response_chunk", "id": "<uuid>", "body": "<b64>", "final": bool }
//!
//! Client -> relay:
//!   POST /relay/<device> with `x-prism-relay-token`, `x-prism-relay-auth`
//!   and `x-prism-relay-request-id` (the client's own request id, which is
//!   part of every frame's AAD and therefore has to survive the relay).
//!   body = nonce || ciphertext of the request envelope.
//! Relay -> client:
//!   200 application/octet-stream, body = a sequence of length-prefixed
//!   (u32 big-endian) `nonce || ciphertext` frames: one `response_start`
//!   envelope followed by `response_chunk` frames. The HTTP stream ends when
//!   the home server sends `final: true`.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use base64::Engine as _;
use bytes::{BufMut, Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot, RwLock};

/// Upper bound on one encrypted request body (64 MiB). Responses are streamed
/// and have no total size cap.
const MAX_REQUEST_BODY: usize = 64 * 1024 * 1024;
/// Upper bound on one length-prefixed response frame (4 MiB).
const MAX_FRAME_BODY: usize = 4 * 1024 * 1024;

/// One connected home server and the client-auth hash it presented.
#[derive(Clone)]
struct Tunnel {
    tx: mpsc::Sender<Message>,
    client_auth: String,
}

/// Where a client's response frames are being streamed.
struct Pending {
    started: Option<oneshot::Sender<()>>,
    chunks: mpsc::Sender<Result<Bytes, std::io::Error>>,
}

#[derive(Default)]
struct RelayState {
    tunnels: RwLock<HashMap<String, Tunnel>>,
    pending: RwLock<HashMap<String, Pending>>,
}

#[derive(Deserialize)]
struct ConnectQuery {
    device: String,
    token: String,
    client_auth: String,
}

#[derive(Serialize)]
struct RequestFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    body: String,
}

#[derive(Deserialize)]
struct HomeFrame {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    final_chunk: bool,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "prism_relay=info".into()),
        )
        .init();

    let port: u16 = std::env::var("PRISM_RELAY_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8270);

    if std::env::var("PRISM_RELAY_TOKEN")
        .ok()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
    {
        eprintln!("PRISM_RELAY_TOKEN must be set to a strong shared secret before starting the relay");
        std::process::exit(2);
    }

    let app = build_app(Arc::new(RelayState::default()));
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("bind relay port");
    tracing::info!("Prism relay listening on {addr}");
    axum::serve(listener, app).await.expect("relay server");
}

/// The relay's routes, separated from `main` so tests can serve them on an
/// ephemeral port.
fn build_app(state: Arc<RelayState>) -> Router {
    Router::new()
        .route("/health", axum::routing::get(|| async { "ok" }))
        .route("/relay/connect", axum::routing::get(connect_home))
        .route("/relay/:device", any(forward))
        .with_state(state)
}

fn relay_token() -> Option<String> {
    std::env::var("PRISM_RELAY_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// The home server connects here and holds the socket open.
async fn connect_home(
    State(state): State<Arc<RelayState>>,
    Query(query): Query<ConnectQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(expected) = relay_token() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "relay not configured").into_response();
    };
    if !ct_eq(&query.token, &expected) {
        return (StatusCode::UNAUTHORIZED, "bad relay token").into_response();
    }
    // client_auth is the hex SHA-256 of the E2E secret; the relay never sees
    // the secret itself, only this digest.
    if query.client_auth.len() != 64 || !query.client_auth.bytes().all(|b| b.is_ascii_hexdigit()) {
        return (StatusCode::BAD_REQUEST, "client_auth must be a sha256 hex digest").into_response();
    }
    if query.device.is_empty() || query.device.len() > 128 {
        return (StatusCode::BAD_REQUEST, "invalid device id").into_response();
    }
    let device = query.device.clone();
    let client_auth = query.client_auth.clone();
    ws.on_upgrade(move |socket| handle_home(socket, state, device, client_auth))
}

async fn handle_home(
    socket: WebSocket,
    state: Arc<RelayState>,
    device: String,
    client_auth: String,
) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Message>(64);

    state.tunnels.write().await.insert(
        device.clone(),
        Tunnel {
            tx,
            client_auth: client_auth.clone(),
        },
    );
    tracing::info!("device '{device}' connected");

    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    // Read encrypted frames from the home server and hand them to the waiting
    // client's streaming response.
    while let Some(Ok(msg)) = stream.next().await {
        let Message::Text(text) = msg else { continue };
        let Ok(frame) = serde_json::from_str::<HomeFrame>(&text) else {
            continue;
        };
        let body = match base64::engine::general_purpose::STANDARD.decode(&frame.body) {
            Ok(bytes) => Bytes::from(bytes),
            Err(_) => continue,
        };
        if body.len() > MAX_FRAME_BODY {
            continue;
        }
        let (started, chunks, remove) = {
            let mut pending = state.pending.write().await;
            let Some(entry) = pending.get_mut(&frame.id) else {
                continue;
            };
            let started = match frame.kind.as_str() {
                "response_start" => entry.started.take(),
                _ => None,
            };
            let chunks = entry.chunks.clone();
            let remove = frame.final_chunk
                && matches!(frame.kind.as_str(), "response_chunk" | "response_start");
            (started, chunks, remove)
        };
        if let Some(started) = started {
            let _ = started.send(());
        }
        if matches!(frame.kind.as_str(), "response_start" | "response_chunk") {
            let _ = chunks.send(Ok(prefix_frame(&body))).await;
        }
        if remove {
            state.pending.write().await.remove(&frame.id);
        }
    }

    state.tunnels.write().await.remove(&device);
    send_task.abort();

    // Drop every pending client stream so nobody hangs on a dead tunnel.
    let abandoned: Vec<String> = state.pending.read().await.keys().cloned().collect();
    for id in abandoned {
        state.pending.write().await.remove(&id);
    }
    tracing::info!("device '{device}' disconnected");
}

/// Each frame on the HTTP response stream is `[u32 BE length][opaque bytes]`.
fn prefix_frame(body: &[u8]) -> Bytes {
    let mut buf = BytesMut::with_capacity(4 + body.len());
    buf.put_u32(body.len() as u32);
    buf.put_slice(body);
    buf.freeze()
}

/// Authenticate the client twice (relay token + paired client hash), then pipe
/// its opaque request through the tunnel and stream the opaque answer back.
async fn forward(
    State(state): State<Arc<RelayState>>,
    Path(device): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Some(expected) = relay_token() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "relay not configured").into_response();
    };
    let token = headers
        .get("x-prism-relay-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct_eq(token, &expected) {
        return (StatusCode::UNAUTHORIZED, "bad relay token").into_response();
    }

    let Some(tunnel) = state.tunnels.read().await.get(&device).cloned() else {
        return (StatusCode::BAD_GATEWAY, "device not connected").into_response();
    };
    let client_auth = headers
        .get("x-prism-relay-auth")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !ct_eq(client_auth, &tunnel.client_auth) {
        return (StatusCode::UNAUTHORIZED, "client is not paired with this device").into_response();
    }
    if body.is_empty() || body.len() > MAX_REQUEST_BODY {
        return (StatusCode::PAYLOAD_TOO_LARGE, "invalid encrypted request size").into_response();
    }

    // The client's request id is part of the AAD of every frame it sends
    // and of every frame the home server sends back, so the relay has to
    // carry the client's id into the tunnel instead of inventing one. A
    // client that omits the header still works: the relay falls back to
    // its own id, but then the home server's answer cannot be decrypted
    // by that client, so every real client sends it.
    let id = match headers
        .get("x-prism-relay-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(value) if uuid::Uuid::parse_str(value).is_ok() => value.to_string(),
        _ => uuid::Uuid::new_v4().to_string(),
    };
    if state.pending.read().await.contains_key(&id) {
        return (StatusCode::CONFLICT, "request id already in flight").into_response();
    }

    let frame = RequestFrame {
        kind: "request",
        id: id.clone(),
        body: base64::engine::general_purpose::STANDARD.encode(&body),
    };
    let text = match serde_json::to_string(&frame) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let (started_tx, started_rx) = oneshot::channel();
    let (chunk_tx, chunk_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    state.pending.write().await.insert(
        id.clone(),
        Pending {
            started: Some(started_tx),
            chunks: chunk_tx,
        },
    );

    if tunnel.tx.send(Message::Text(text)).await.is_err() {
        state.pending.write().await.remove(&id);
        return (StatusCode::BAD_GATEWAY, "device disconnected").into_response();
    }

    // Wait for the first encrypted response frame, then stream the rest with
    // backpressure. There is no total timeout: large video transfers take as
    // long as they need, and a dead tunnel drops the stream.
    if tokio::time::timeout(std::time::Duration::from_secs(30), started_rx)
        .await
        .is_err()
    {
        state.pending.write().await.remove(&id);
        return (StatusCode::GATEWAY_TIMEOUT, "device did not answer").into_response();
    }

    let stream = futures_util::stream::unfold(chunk_rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/octet-stream")
        .header("cache-control", "no-store")
        .body(axum::body::Body::from_stream(stream))
        .unwrap_or_else(|_| (StatusCode::INTERNAL_SERVER_ERROR, "bad response").into_response())
}

#[cfg(test)]
mod encrypted_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    const TOKEN: &str = "test-token";

    fn client_auth() -> String {
        hex::encode(Sha256::digest(b"prism-relay-auth-v1:a-secret-never-sent-to-the-relay"))
    }

    async fn start_relay() -> std::net::SocketAddr {
        std::env::set_var("PRISM_RELAY_TOKEN", TOKEN);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_app(Arc::new(RelayState::default()));
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        addr
    }

    /// Stands in for a home server: dials the relay and answers each request
    /// frame with two opaque response frames.
    async fn fake_home(addr: std::net::SocketAddr, device: &str) -> tokio::task::JoinHandle<()> {
        let url = format!(
            "ws://{addr}/relay/connect?device={device}&token={TOKEN}&client_auth={}",
            client_auth()
        );
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let (mut sink, mut stream) = socket.split();
        tokio::spawn(async move {
            while let Some(Ok(WsMessage::Text(text))) = stream.next().await {
                let req: serde_json::Value = serde_json::from_str(&text).unwrap();
                let id = req["id"].as_str().unwrap().to_string();
                for (kind, body, final_chunk) in [
                    ("response_start", "start", false),
                    ("response_chunk", "chunk", true),
                ] {
                    let reply = serde_json::json!({
                        "type": kind,
                        "id": id,
                        "body": base64::engine::general_purpose::STANDARD.encode(body),
                        "final_chunk": final_chunk,
                    });
                    sink.send(WsMessage::Text(reply.to_string().into()))
                        .await
                        .unwrap();
                }
            }
        })
    }

    async fn read_length_prefixed(body: bytes::Bytes) -> Vec<String> {
        let mut out = Vec::new();
        let mut buf = body.as_ref();
        while buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            buf = &buf[4..];
            assert!(buf.len() >= len);
            out.push(String::from_utf8(buf[..len].to_vec()).unwrap());
            buf = &buf[len..];
        }
        assert!(buf.is_empty());
        out
    }

    #[tokio::test]
    async fn tunnel_round_trip_and_guards() {
        let addr = start_relay().await;
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        let health = client.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(health.status(), 200);

        // A home server with the wrong token is refused.
        let bad = tokio_tungstenite::connect_async(format!(
            "ws://{addr}/relay/connect?device=home&token=wrong&client_auth={}",
            client_auth()
        ))
        .await;
        assert!(bad.is_err(), "connect with a bad token must be rejected");

        // A home server without a valid client_auth digest is refused.
        let bad_auth = tokio_tungstenite::connect_async(format!(
            "ws://{addr}/relay/connect?device=home&token={TOKEN}&client_auth=not-a-sha256"
        ))
        .await;
        assert!(bad_auth.is_err(), "connect without client_auth must be rejected");

        // No tunnel registered yet: the client gets a clear 502.
        let none = client
            .post(format!("{base}/relay/home"))
            .header("x-prism-relay-token", TOKEN)
            .header("x-prism-relay-auth", client_auth())
            .body("opaque")
            .send()
            .await
            .unwrap();
        assert_eq!(none.status(), 502);

        let home = fake_home(addr, "home").await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        // Anonymous client requests are refused even when a tunnel exists.
        let anon = client
            .post(format!("{base}/relay/home"))
            .body("opaque")
            .send()
            .await
            .unwrap();
        assert_eq!(anon.status(), 401);

        // A client with the relay token but the wrong paired secret is refused.
        let wrong = client
            .post(format!("{base}/relay/home"))
            .header("x-prism-relay-token", TOKEN)
            .header("x-prism-relay-auth", "0".repeat(64))
            .body("opaque")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 401);

        // A properly authenticated client gets the opaque streamed frames.
        let res = client
            .post(format!("{base}/relay/home"))
            .header("x-prism-relay-token", TOKEN)
            .header("x-prism-relay-auth", client_auth())
            .body("opaque request that the relay cannot read")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(read_length_prefixed(res.bytes().await.unwrap()).await, ["start", "chunk"]);

        home.abort();
        let _ = home.await;
    }

    #[tokio::test]
    async fn dropped_tunnel_is_reported_not_hung() {
        let addr = start_relay().await;
        let client = reqwest::Client::new();
        let home = fake_home(addr, "laptop").await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        home.abort();
        let _ = home.await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        let res = client
            .post(format!("http://{addr}/relay/laptop"))
            .header("x-prism-relay-token", TOKEN)
            .header("x-prism-relay-auth", client_auth())
            .body("opaque")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 502, "a dropped tunnel must not leave the request hanging");
    }
}
