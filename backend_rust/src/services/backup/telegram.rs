//! Minimal Telegram Bot API client for the backup feature.
//!
//! Only the calls Prism needs are implemented. Errors are sanitised before
//! they leave this module: the bot token lives in the request URL, so raw
//! `reqwest` errors must never be stored in the database or shown in the UI.

use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration;

pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

/// Telegram's cloud Bot API lets bots *download* at most 20 MB per file via
/// `getFile`, even though `sendDocument` accepts up to 50 MB. Parts are capped
/// at the download limit so every uploaded part stays restorable.
pub const MAX_UPLOAD_MB: u32 = 20;

#[derive(Debug)]
pub enum TelegramError {
    /// Network/transport failure, already sanitised (no URL, no token).
    Http(String),
    /// A structured `{"ok": false, ...}` answer from Telegram.
    Api {
        code: u16,
        description: String,
        retry_after: Option<u64>,
    },
    Io(String),
    Invalid(String),
}

impl TelegramError {
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            Self::Api { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// Whether retrying the same request could succeed.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Http(_) => true,
            Self::Api { code, .. } => *code == 429 || *code >= 500,
            Self::Io(_) => true,
            Self::Invalid(_) => false,
        }
    }
}

impl std::fmt::Display for TelegramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(message) => write!(f, "Telegram request failed: {message}"),
            Self::Api {
                code, description, ..
            } => write!(f, "Telegram API error {code}: {description}"),
            Self::Io(message) => write!(f, "File error: {message}"),
            Self::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for TelegramError {}

fn sanitize(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out".to_string()
    } else if error.is_connect() {
        "could not connect to api.telegram.org".to_string()
    } else {
        "network error".to_string()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct BotInfo {
    pub id: i64,
    pub username: Option<String>,
    pub first_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatInfo {
    pub id: i64,
    pub title: Option<String>,
    pub username: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct SentDocument {
    pub message_id: i64,
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<i64>,
}

#[derive(Deserialize)]
struct ApiEnvelope<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
    error_code: Option<u16>,
    parameters: Option<ApiParameters>,
}

#[derive(Deserialize)]
struct ApiParameters {
    retry_after: Option<u64>,
}

#[derive(Deserialize)]
struct MessageResult {
    message_id: i64,
    document: Option<DocumentResult>,
}

#[derive(Deserialize)]
struct DocumentResult {
    file_id: String,
    file_unique_id: String,
    file_size: Option<i64>,
}

pub struct TelegramClient {
    http: reqwest::Client,
    token: String,
    api_base: String,
}

impl TelegramClient {
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_api_base(token, DEFAULT_API_BASE)
    }

    /// `api_base` is overridable so tests can point at a local mock instead of
    /// the real Bot API.
    pub fn with_api_base(token: impl Into<String>, api_base: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            token: token.into(),
            api_base: api_base.into().trim_end_matches('/').to_string(),
        }
    }

    fn url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.api_base, self.token, method)
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, TelegramError> {
        let response = request
            .send()
            .await
            .map_err(|e| TelegramError::Http(sanitize(&e)))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| TelegramError::Http(sanitize(&e)))?;
        let envelope: ApiEnvelope<T> = serde_json::from_str(&text).map_err(|_| {
            TelegramError::Invalid(format!(
                "Telegram returned an unreadable response (HTTP {status})"
            ))
        })?;

        if envelope.ok {
            envelope
                .result
                .ok_or_else(|| TelegramError::Invalid("Telegram response had no result".into()))
        } else {
            Err(TelegramError::Api {
                code: envelope.error_code.unwrap_or(status.as_u16()),
                description: envelope
                    .description
                    .unwrap_or_else(|| "unknown error".to_string()),
                retry_after: envelope.parameters.and_then(|p| p.retry_after),
            })
        }
    }

    pub async fn get_me(&self) -> Result<BotInfo, TelegramError> {
        self.send(self.http.get(self.url("getMe"))).await
    }

    pub async fn get_chat(&self, chat_id: &str) -> Result<ChatInfo, TelegramError> {
        self.send(
            self.http
                .get(self.url("getChat"))
                .query(&[("chat_id", chat_id)]),
        )
        .await
    }

    /// Uploads one part as a *document*, which Telegram stores byte-for-byte
    /// (sending media as photo/video would recompress it).
    pub async fn send_document(
        &self,
        chat_id: &str,
        file_name: &str,
        mime: Option<&str>,
        bytes: Vec<u8>,
        caption: &str,
    ) -> Result<SentDocument, TelegramError> {
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(file_name.to_string())
            .mime_str(mime.unwrap_or("application/octet-stream"))
            .map_err(|e| TelegramError::Invalid(format!("invalid MIME type: {e}")))?;

        let form = reqwest::multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("caption", caption.to_string())
            .text("disable_notification", "true")
            .part("document", part);

        let message: MessageResult = self
            .send(self.http.post(self.url("sendDocument")).multipart(form))
            .await?;
        let document = message.document.ok_or_else(|| {
            TelegramError::Invalid("Telegram accepted the upload without a document".into())
        })?;
        Ok(SentDocument {
            message_id: message.message_id,
            file_id: document.file_id,
            file_unique_id: document.file_unique_id,
            file_size: document.file_size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_errors_never_contain_the_token() {
        let error = TelegramError::Api {
            code: 401,
            description: "Unauthorized".into(),
            retry_after: None,
        };
        assert!(!error.to_string().contains("bot"));
        assert!(!error.is_transient());

        let rate_limited = TelegramError::Api {
            code: 429,
            description: "Too Many Requests".into(),
            retry_after: Some(7),
        };
        assert!(rate_limited.is_transient());
        assert_eq!(rate_limited.retry_after(), Some(7));
    }

    /// Small local Bot API stand-in so the client's request shape and response
    /// parsing are exercised without touching telegram.org.
    async fn spawn_mock(status: axum::http::StatusCode, body: serde_json::Value) -> String {
        let app = axum::Router::new().fallback(move || {
            let body = body.clone();
            async move { (status, axum::Json(body)) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn send_document_parses_the_stored_document() {
        let base = spawn_mock(
            axum::http::StatusCode::OK,
            serde_json::json!({
                "ok": true,
                "result": {
                    "message_id": 42,
                    "document": {
                        "file_id": "F1",
                        "file_unique_id": "U1",
                        "file_size": 3
                    }
                }
            }),
        )
        .await;
        let client = TelegramClient::with_api_base("123:test", base);
        let sent = client
            .send_document(
                "-100123",
                "a.jpg",
                Some("image/jpeg"),
                vec![1, 2, 3],
                "prism-backup {}",
            )
            .await
            .unwrap();
        assert_eq!(sent.message_id, 42);
        assert_eq!(sent.file_id, "F1");
        assert_eq!(sent.file_unique_id, "U1");
        assert_eq!(sent.file_size, Some(3));
    }

    #[tokio::test]
    async fn rate_limit_answers_keep_retry_after() {
        let base = spawn_mock(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "ok": false,
                "error_code": 429,
                "description": "Too Many Requests: retry after 5",
                "parameters": { "retry_after": 5 }
            }),
        )
        .await;
        let client = TelegramClient::with_api_base("123:test", base);
        let error = client
            .send_document("-100123", "a.jpg", None, vec![1], "cap")
            .await
            .unwrap_err();
        match error {
            TelegramError::Api {
                code, retry_after, ..
            } => {
                assert_eq!(code, 429);
                assert_eq!(retry_after, Some(5));
            }
            other => panic!("expected a structured API error, got {other:?}"),
        }
    }
}
