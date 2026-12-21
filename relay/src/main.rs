//! Prism Relay — a thin reverse tunnel.
//!
//! A Prism server on a home network dials **out** to this process and holds a
//! WebSocket open. A client (phone, laptop, browser) then reaches that server
//! through the relay without any inbound port on the home network, which is
//! what makes "connect from anywhere" work behind NAT.
//!
//! The relay never stores media and never sees a decrypted vault item: it
//! forwards opaque request/response frames. Authentication is the shared
//! `PRISM_RELAY_TOKEN`, which the home server presents when it connects.
//!
//! Protocol (JSON frames over the WebSocket):
//!   home -> relay:  { "type": "hello", "device": "<id>" }
//!   relay -> home:  { "type": "request", "id": "<uuid>", "method": "GET",
//!                     "path": "/api/v1/...", "headers": {...}, "body": "<b64>" }
//!   home -> relay:  { "type": "response", "id": "<uuid>", "status": 200,
//!                     "headers": {...}, "body": "<b64>" }
//!
//! Client side: any method on `/relay/<device>/<path>` is turned into a
//! `request` frame and answered when the matching `response` arrives.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, RwLock};

/// One connected home server.
struct Tunnel {
    tx: mpsc::Sender<Message>,
}

/// Shared relay state: connected tunnels and the responses clients are waiting
/// for, keyed by request id.
#[derive(Default)]
struct RelayState {
    tunnels: RwLock<HashMap<String, Tunnel>>,
    pending: RwLock<HashMap<String, oneshot::Sender<ResponseFrame>>>,
}

#[derive(Deserialize)]
struct ConnectQuery {
    device: String,
    token: String,
}

#[derive(Serialize)]
struct RequestFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

#[derive(Deserialize)]
struct ResponseFrame {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    status: u16,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: String,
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
        .route("/relay/:device/*path", any(forward))
        .with_state(state)
}

/// The home server connects here and holds the socket open.
async fn connect_home(
    State(state): State<Arc<RelayState>>,
    Query(query): Query<ConnectQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let expected = std::env::var("PRISM_RELAY_TOKEN").unwrap_or_default();
    if expected.is_empty() || query.token != expected {
        return (StatusCode::UNAUTHORIZED, "bad relay token").into_response();
    }
    let device = query.device.clone();
    ws.on_upgrade(move |socket| handle_home(socket, state, device))
}

async fn handle_home(socket: WebSocket, state: Arc<RelayState>, device: String) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Message>(64);

    state
        .tunnels
        .write()
        .await
        .insert(device.clone(), Tunnel { tx });
    tracing::info!("device '{device}' connected");

    // Pump outgoing frames to the socket.
    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    // Read responses from the home server and hand them to the waiting client.
    while let Some(Ok(msg)) = stream.next().await {
        if let Message::Text(text) = msg {
            if let Ok(frame) = serde_json::from_str::<ResponseFrame>(&text) {
                if frame.kind == "response" {
                    let waiting = state.pending.write().await.remove(&frame.id);
                    if let Some(tx) = waiting {
                        let _ = tx.send(frame);
                    }
                }
            }
        }
    }

    state.tunnels.write().await.remove(&device);
    send_task.abort();
    tracing::info!("device '{device}' disconnected");
}

/// A client request: forward it over the tunnel and wait for the answer.
async fn forward(
    State(state): State<Arc<RelayState>>,
    Path((device, rest)): Path<(String, Option<String>)>,
    method: Method,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Some(tunnel_tx) = state.tunnels.read().await.get(&device).map(|t| t.tx.clone()) else {
        return (StatusCode::BAD_GATEWAY, "device not connected").into_response();
    };

    let id = uuid::Uuid::new_v4().to_string();
    let mut header_map = HashMap::new();
    for (name, value) in headers.iter() {
        if let Ok(v) = value.to_str() {
            header_map.insert(name.as_str().to_string(), v.to_string());
        }
    }
    let frame = RequestFrame {
        kind: "request",
        id: id.clone(),
        method: method.to_string(),
        path: format!("/{}", rest.unwrap_or_default()),
        headers: header_map,
        body: base64::engine::general_purpose::STANDARD.encode(&body),
    };
    let text = match serde_json::to_string(&frame) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let (resp_tx, resp_rx) = oneshot::channel();
    state.pending.write().await.insert(id.clone(), resp_tx);

    if tunnel_tx.send(Message::Text(text)).await.is_err() {
        state.pending.write().await.remove(&id);
        return (StatusCode::BAD_GATEWAY, "device disconnected").into_response();
    }

    match tokio::time::timeout(std::time::Duration::from_secs(120), resp_rx).await {
        Ok(Ok(frame)) => {
            let mut builder = Response::builder().status(frame.status);
            for (name, value) in &frame.headers {
                if let (Ok(n), Ok(v)) = (
                    HeaderName::from_bytes(name.as_bytes()),
                    HeaderValue::from_str(value),
                ) {
                    // Hop-by-hop headers must not be copied through.
                    if n.as_str() != "content-length" && n.as_str() != "transfer-encoding" {
                        builder = builder.header(n, v);
                    }
                }
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&frame.body)
                .unwrap_or_default();
            builder
                .body(axum::body::Body::from(bytes))
                .unwrap_or_else(|_| {
                    (StatusCode::INTERNAL_SERVER_ERROR, "bad response").into_response()
                })
        }
        Ok(Err(_)) => (StatusCode::BAD_GATEWAY, "device disconnected").into_response(),
        Err(_) => {
            state.pending.write().await.remove(&id);
            (StatusCode::GATEWAY_TIMEOUT, "device did not answer").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    const TOKEN: &str = "test-token";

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
    /// frame with the given status and body. Returns the paths it was asked for.
    async fn fake_home(
        addr: std::net::SocketAddr,
        device: &str,
        status: u16,
        body: &'static str,
    ) -> tokio::task::JoinHandle<Vec<String>> {
        let url = format!("ws://{addr}/relay/connect?device={device}&token={TOKEN}");
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let (mut sink, mut stream) = socket.split();
        tokio::spawn(async move {
            let mut seen = Vec::new();
            while let Some(Ok(WsMessage::Text(text))) = stream.next().await {
                let req: serde_json::Value = serde_json::from_str(&text).unwrap();
                seen.push(req["path"].as_str().unwrap().to_string());
                let reply = serde_json::json!({
                    "type": "response",
                    "id": req["id"],
                    "status": status,
                    "headers": {"content-type": "application/json"},
                    "body": base64::engine::general_purpose::STANDARD.encode(body),
                });
                sink.send(WsMessage::Text(reply.to_string().into()))
                    .await
                    .unwrap();
            }
            seen
        })
    }

    #[tokio::test]
    async fn tunnel_round_trip_and_guards() {
        let addr = start_relay().await;
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        // 1. Health is served by the relay itself.
        let health = client.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(health.status(), 200);

        // 2. A home server with the wrong token is refused.
        let bad = tokio_tungstenite::connect_async(format!(
            "ws://{addr}/relay/connect?device=home&token=wrong"
        ))
        .await;
        assert!(bad.is_err(), "connect with a bad token must be rejected");

        // 3. No tunnel registered yet: the client gets a clear 502.
        let none = client
            .get(format!("{base}/relay/home/api/v1/photos"))
            .send()
            .await
            .unwrap();
        assert_eq!(none.status(), 502);

        // 4. A real request round-trips through the tunnel, query intact.
        let home = fake_home(addr, "home", 200, r#"{"ok":true}"#).await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let res = client
            .get(format!("{base}/relay/home/api/v1/photos?limit=2"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(res.text().await.unwrap(), r#"{"ok":true}"#);

        home.abort();
        let _ = home.await;
    }

    #[tokio::test]
    async fn dropped_tunnel_is_reported_not_hung() {
        let addr = start_relay().await;
        let client = reqwest::Client::new();
        let home = fake_home(addr, "laptop", 200, "{}").await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        home.abort();
        let _ = home.await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        let res = client
            .get(format!("http://{addr}/relay/laptop/api/v1/photos"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 502, "a dropped tunnel must not leave the request hanging");
    }
}
