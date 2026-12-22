//! Minimal WebDAV client for the off-box backup destination.
//!
//! Only the verbs Prism needs are implemented: `MKCOL` to create folders,
//! `PUT` to upload one part, `GET` to download it again and `DELETE` to remove
//! it. Credentials live in the request header, never in the URL, and errors
//! are sanitised before they reach the database or the UI.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use std::time::Duration;

#[derive(Debug)]
pub enum WebdavError {
    /// Network/transport failure, already sanitised (no URL, no credentials).
    Http(String),
    /// The server answered with a non-success status.
    Status {
        code: u16,
        path: String,
    },
    Io(String),
}

impl WebdavError {
    /// Whether retrying the same request could succeed.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Http(_) => true,
            Self::Status { code, .. } => *code == 408 || *code == 429 || *code >= 500,
            Self::Io(_) => true,
        }
    }
}

impl std::fmt::Display for WebdavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(message) => write!(f, "WebDAV request failed: {message}"),
            Self::Status { code, path } => {
                write!(f, "WebDAV server answered HTTP {code} for {path}")
            }
            Self::Io(message) => write!(f, "File error: {message}"),
        }
    }
}

/// Strips the URL (which may embed a host the user considers private) and any
/// credentials from a reqwest error before it is stored.
fn sanitize(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out".to_string()
    } else if error.is_connect() {
        "could not connect to the server".to_string()
    } else if error.is_body() {
        "the response body could not be read".to_string()
    } else {
        "the request failed".to_string()
    }
}

pub struct WebdavClient {
    http: reqwest::Client,
    base_url: String,
    username: String,
    password: String,
}

impl WebdavClient {
    pub fn new(
        base_url: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            username: username.into(),
            password: password.into(),
        }
    }

    /// Full URL of a path relative to the configured base (`parts/abc.bin`).
    pub fn url(&self, relative: &str) -> String {
        format!("{}/{}", self.base_url, relative.trim_start_matches('/'))
    }

    fn authorization(&self) -> String {
        let raw = format!("{}:{}", self.username, self.password);
        format!("Basic {}", BASE64.encode(raw))
    }

    async fn check(
        &self,
        response: reqwest::Response,
        path: &str,
    ) -> Result<reqwest::Response, WebdavError> {
        let status = response.status();
        if status.is_success() {
            Ok(response)
        } else {
            Err(WebdavError::Status {
                code: status.as_u16(),
                path: path.to_string(),
            })
        }
    }

    /// Creates a collection. `405 Method Not Allowed` means it already exists
    /// and is not an error.
    pub async fn mkcol(&self, relative: &str) -> Result<(), WebdavError> {
        let url = self.url(relative);
        let response = self
            .http
            .request(
                reqwest::Method::from_bytes(b"MKCOL").expect("\"MKCOL\" is a valid HTTP method token"),
                &url,
            )
            .header(reqwest::header::AUTHORIZATION, self.authorization())
            .send()
            .await
            .map_err(|e| WebdavError::Http(sanitize(&e)))?;
        match response.status().as_u16() {
            200 | 201 | 204 | 301 | 405 => Ok(()),
            code => Err(WebdavError::Status {
                code,
                path: relative.to_string(),
            }),
        }
    }

    /// Uploads one part, overwriting an existing file (idempotent retries).
    pub async fn put(&self, relative: &str, bytes: Vec<u8>) -> Result<(), WebdavError> {
        let url = self.url(relative);
        let response = self
            .http
            .put(&url)
            .header(reqwest::header::AUTHORIZATION, self.authorization())
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|e| WebdavError::Http(sanitize(&e)))?;
        self.check(response, relative).await.map(|_| ())
    }

    /// Downloads one part back, for a restore or a verification pass.
    pub async fn get(&self, relative: &str) -> Result<Vec<u8>, WebdavError> {
        let url = self.url(relative);
        let response = self
            .http
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, self.authorization())
            .send()
            .await
            .map_err(|e| WebdavError::Http(sanitize(&e)))?;
        let response = self.check(response, relative).await?;
        response
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|e| WebdavError::Http(sanitize(&e)))
    }

    /// Removes one part. `404` means it is already gone.
    pub async fn delete(&self, relative: &str) -> Result<(), WebdavError> {
        let url = self.url(relative);
        let response = self
            .http
            .delete(&url)
            .header(reqwest::header::AUTHORIZATION, self.authorization())
            .send()
            .await
            .map_err(|e| WebdavError::Http(sanitize(&e)))?;
        match response.status().as_u16() {
            200 | 202 | 204 | 404 => Ok(()),
            code => Err(WebdavError::Status {
                code,
                path: relative.to_string(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_join_without_double_slashes() {
        let client = WebdavClient::new("https://dav.example.com/backup/", "u", "p");
        assert_eq!(
            client.url("parts/a.bin"),
            "https://dav.example.com/backup/parts/a.bin"
        );
        assert_eq!(
            client.url("/parts/a.bin"),
            "https://dav.example.com/backup/parts/a.bin"
        );
    }

    #[test]
    fn basic_authorization_encodes_user_and_password() {
        let client = WebdavClient::new("https://dav.example.com", "user", "pass");
        assert_eq!(client.authorization(), "Basic dXNlcjpwYXNz");
    }

    #[test]
    fn status_errors_are_transient_only_for_server_side_codes() {
        assert!(WebdavError::Status {
            code: 503,
            path: "x".into()
        }
        .is_transient());
        assert!(WebdavError::Status {
            code: 429,
            path: "x".into()
        }
        .is_transient());
        assert!(!WebdavError::Status {
            code: 401,
            path: "x".into()
        }
        .is_transient());
        assert!(!WebdavError::Status {
            code: 404,
            path: "x".into()
        }
        .is_transient());
    }
}
