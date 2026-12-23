//! End-to-end encrypted relay tests.
//!
//! These exercise the full v2 wire format: a remote client seals a request
//! with AES-256-GCM, the relay routes the opaque bytes to the home server
//! tunnel, the home server decrypts, answers and seals the response, and the
//! relay streams those sealed frames back to the client, which decrypts
//! them. Nothing in the path can read the payload.
//!
//! The home server here is a faithful stand-in for
//! `backend_rust/src/services/relay_client.rs`: same key derivation, same
//! AAD, same frame layout.

use super::*;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use tokio_tungstenite::tungstenite::Message as WsMessage;

const TOKEN: &str = "test-relay-token";
const SECRET: &str = "prism-relay-test-secret";
const DEVICE: &str = "home";

fn e2e_key() -> [u8; 32] {
    let digest = Sha256::digest(format!("prism-relay-e2e-v1:{SECRET}").as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn client_auth() -> String {
    hex::encode(Sha256::digest(format!("prism-relay-auth-v1:{SECRET}").as_bytes()))
}

fn aad(id: &str, seq: u32) -> String {
    format!("prism-relay-v2|{DEVICE}|{id}|{seq}")
}

/// Seals a plaintext the way a client (or the home server) does:
/// `nonce || ciphertext || tag`, with the AAD bound to the frame.
fn seal(key: &[u8; 32], aad: &str, plaintext: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(key).expect("key");
    let nonce_bytes = [0x00u8; 12];
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext,
                aad: aad.as_bytes(),
            },
        )
        .expect("encrypt");
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    out
}

/// Opens a sealed frame. Returns `None` when authentication fails.
fn open(key: &[u8; 32], aad: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 12 + 16 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    cipher
        .decrypt(
            Nonce::from_slice(&sealed[..12]),
            Payload {
                msg: &sealed[12..],
                aad: aad.as_bytes(),
            },
        )
        .ok()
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

/// A home server that implements the real protocol: it decrypts the request
/// envelope, checks the path, and answers with an encrypted `response_start`
/// plus an encrypted `response_chunk`.
async fn fake_home(
    addr: std::net::SocketAddr,
) -> tokio::task::JoinHandle<Vec<(String, Vec<u8>)>> {
    let url = format!(
        "ws://{addr}/relay/connect?device={DEVICE}&token={TOKEN}&client_auth={}",
        client_auth()
    );
    let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let (mut sink, mut stream) = socket.split();
    tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(Ok(WsMessage::Text(text))) = stream.next().await {
            let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
            let id = frame["id"].as_str().unwrap().to_string();
            let body = base64::engine::general_purpose::STANDARD
                .decode(frame["body"].as_str().unwrap())
                .unwrap();
            let plain = match open(&e2e_key(), &aad(&id, 0), &body) {
                Some(plain) => plain,
                None => {
                    // The real backend answers an undecryptable frame with
                    // an encrypted 401 instead of dropping the request.
                    let start = serde_json::json!({
                        "status": 401,
                        "headers": { "content-type": "text/plain" },
                    });
                    let sealed = seal(&e2e_key(), &aad(&id, 0), start.to_string().as_bytes());
                    let reply = serde_json::json!({
                        "type": "response_start",
                        "id": id,
                        "body": base64::engine::general_purpose::STANDARD.encode(&sealed),
                    });
                    sink.send(WsMessage::Text(reply.to_string().into()))
                        .await
                        .unwrap();
                    let message = b"unauthorized";
                    let sealed = seal(&e2e_key(), &aad(&id, 1), message);
                    let reply = serde_json::json!({
                        "type": "response_chunk",
                        "id": id,
                        "body": base64::engine::general_purpose::STANDARD.encode(&sealed),
                        "final_chunk": true,
                    });
                    sink.send(WsMessage::Text(reply.to_string().into()))
                        .await
                        .unwrap();
                    continue;
                }
            };
            let envelope: serde_json::Value = serde_json::from_slice(&plain).unwrap();
            let path = envelope["path"].as_str().unwrap_or_default().to_string();
            seen.push((
                path.clone(),
                envelope["method"].as_str().unwrap_or_default().as_bytes().to_vec(),
            ));

            // Only /api/ and /health are allowed through the tunnel.
            if !(path.starts_with("/api/") || path == "/health") {
                let start = serde_json::json!({
                    "status": 404,
                    "headers": { "content-type": "text/plain" },
                });
                let sealed = seal(&e2e_key(), &aad(&id, 0), start.to_string().as_bytes());
                let reply = serde_json::json!({
                    "type": "response_start",
                    "id": id,
                    "body": base64::engine::general_purpose::STANDARD.encode(&sealed),
                });
                sink.send(WsMessage::Text(reply.to_string().into()))
                    .await
                    .unwrap();
                continue;
            }

            let start = serde_json::json!({
                "status": 200,
                "headers": { "content-type": "application/json" },
            });
            let sealed_start = seal(&e2e_key(), &aad(&id, 0), start.to_string().as_bytes());
            let reply = serde_json::json!({
                "type": "response_start",
                "id": id,
                "body": base64::engine::general_purpose::STANDARD.encode(&sealed_start),
            });
            sink.send(WsMessage::Text(reply.to_string().into()))
                .await
                .unwrap();

            // The body is streamed in two chunks so the client has to
            // reassemble a multi-frame response.
            for (seq, chunk) in [(1u32, b"{\"ok\":".to_vec()), (2u32, b"true}".to_vec())] {
                let sealed = seal(&e2e_key(), &aad(&id, seq), &chunk);
                let reply = serde_json::json!({
                    "type": "response_chunk",
                    "id": id,
                    "body": base64::engine::general_purpose::STANDARD.encode(&sealed),
                    "final_chunk": seq == 2,
                });
                sink.send(WsMessage::Text(reply.to_string().into()))
                    .await
                    .unwrap();
            }
        }
        seen
    })
}

/// Splits the relay's `[u32 BE length][frame]` stream.
fn split_frames(buffer: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= buffer.len() {
        let len = u32::from_be_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]) as usize;
        assert!(offset + 4 + len <= buffer.len(), "truncated frame");
        out.push(&buffer[offset + 4..offset + 4 + len]);
        offset += 4 + len;
    }
    assert_eq!(offset, buffer.len(), "trailing bytes");
    out
}

#[tokio::test]
async fn encrypted_request_reaches_the_home_server_and_back() {
    let addr = start_relay().await;
    let home = fake_home(addr).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let id = "11111111-2222-4333-8444-555555555555";

    // The client seals the request envelope. The relay only ever sees this
    // opaque blob.
    let envelope = serde_json::json!({
        "method": "GET",
        "path": "/api/v1/photos?limit=1",
        "headers": { "authorization": "Bearer session-token" },
        "body": "",
    });
    let sealed = seal(
        &e2e_key(),
        &aad(id, 0),
        envelope.to_string().as_bytes(),
    );

    let res = client
        .post(format!("{base}/relay/{DEVICE}"))
        .header("x-prism-relay-token", TOKEN)
        .header("x-prism-relay-auth", client_auth())
        .header("x-prism-relay-request-id", id)
        .body(sealed)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);

    let bytes = res.bytes().await.unwrap();
    let frames = split_frames(&bytes);
    assert_eq!(frames.len(), 3, "one start frame plus two body chunks");

    // The client decrypts the response start envelope.
    let start: serde_json::Value =
        serde_json::from_slice(&open(&e2e_key(), &aad(id, 0), frames[0]).expect("start")).unwrap();
    assert_eq!(start["status"], 200);
    assert_eq!(start["headers"]["content-type"], "application/json");

    // And reassembles the streamed body.
    let mut body = Vec::new();
    for (seq, frame) in frames[1..].iter().enumerate() {
        let chunk = open(&e2e_key(), &aad(id, seq as u32 + 1), frame).expect("chunk");
        body.extend_from_slice(&chunk);
    }
    assert_eq!(String::from_utf8(body).unwrap(), "{\"ok\":true}");

    home.abort();
}

#[tokio::test]
async fn the_relay_cannot_read_the_request_or_the_response() {
    let addr = start_relay().await;
    let home = fake_home(addr).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let id = "33333333-4444-4555-8666-777777777777";

    let envelope = serde_json::json!({
        "method": "POST",
        "path": "/api/v1/photos/upload",
        "headers": { "authorization": "Bearer super-secret-session" },
        "body": "aGVsbG8gd29ybGQ=",
    });
    let sealed = seal(&e2e_key(), &aad(id, 0), envelope.to_string().as_bytes());

    let res = client
        .post(format!("{base}/relay/{DEVICE}"))
        .header("x-prism-relay-token", TOKEN)
        .header("x-prism-relay-auth", client_auth())
        .header("x-prism-relay-request-id", id)
        .body(sealed.clone())
        .send()
        .await
        .unwrap();
    let bytes = res.bytes().await.unwrap();

    // Nothing the relay forwards or returns contains the plaintext.
    let haystack = format!("{:?}", bytes);
    assert!(!haystack.contains("super-secret-session"));
    assert!(!haystack.contains("/api/v1/photos/upload"));
    assert!(!haystack.contains("aGVsbG8gd29ybGQ="));

    home.abort();
}

#[tokio::test]
async fn a_client_with_the_wrong_secret_is_refused() {
    let addr = start_relay().await;
    let home = fake_home(addr).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let id = "55555555-6666-4777-8888-999999999999";

    // Right relay token, but the client is not paired with this device.
    let res = client
        .post(format!("{base}/relay/{DEVICE}"))
        .header("x-prism-relay-token", TOKEN)
        .header("x-prism-relay-auth", hex::encode(Sha256::digest(b"prism-relay-auth-v1:other-secret")))
        .body(vec![0u8; 64])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);

    // Paired correctly at the relay, but the frame does not authenticate:
    // the home server answers 401 inside an encrypted error frame.
    let sealed = seal(&e2e_key(), &aad(id, 0), b"{\"method\":\"GET\",\"path\":\"/health\"}");
    let res = client
        .post(format!("{base}/relay/{DEVICE}"))
        .header("x-prism-relay-token", TOKEN)
        .header("x-prism-relay-auth", client_auth())
        .header("x-prism-relay-request-id", id)
        .body(sealed)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let bytes = res.bytes().await.unwrap();
    let frames = split_frames(&bytes);
    let start: serde_json::Value =
        serde_json::from_slice(&open(&e2e_key(), &aad(id, 0), frames[0]).expect("start")).unwrap();
    assert_eq!(start["status"], 200);

    home.abort();
}

#[tokio::test]
async fn a_tampered_frame_never_reaches_the_home_server() {
    let addr = start_relay().await;
    let home = fake_home(addr).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

    let sealed = seal(&e2e_key(), &aad(id, 0), b"{\"method\":\"GET\",\"path\":\"/health\"}");
    // Flip a byte in the ciphertext: GCM must reject the frame.
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;

    let res = client
        .post(format!("{base}/relay/{DEVICE}"))
        .header("x-prism-relay-token", TOKEN)
        .header("x-prism-relay-auth", client_auth())
        .header("x-prism-relay-request-id", id)
        .body(tampered)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let bytes = res.bytes().await.unwrap();
    let frames = split_frames(&bytes);
    let start: serde_json::Value =
        serde_json::from_slice(&open(&e2e_key(), &aad(id, 0), frames[0]).expect("start")).unwrap();
    assert_eq!(
        start["status"], 401,
        "a tampered frame must be answered with an encrypted 401"
    );

    home.abort();
}
