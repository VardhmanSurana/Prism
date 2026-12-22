//! Minimal S3-compatible client for the off-box backup destination.
//!
//! Only the verbs Prism needs are implemented: `PUT` to upload one part,
//! `GET` to download it again and `DELETE` to remove it. Requests are signed
//! with AWS Signature Version 4, so the same client works with Amazon S3,
//! Backblaze B2's S3 endpoint, MinIO, Cloudflare R2 and any other
//! S3-compatible store. Credentials never appear in a URL or in an error
//! message.

use chrono::Utc;
use hmac::{Hmac, Mac};
use reqwest::Method;
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Debug)]
pub enum S3Error {
    /// Network/transport failure, already sanitised (no URL, no credentials).
    Http(String),
    /// The store answered with a non-success status.
    Status { code: u16, key: String },
    /// Local file or configuration problem.
    Io(String),
}

impl S3Error {
    /// Whether retrying the same request could succeed.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Http(_) => true,
            Self::Status { code, .. } => *code == 408 || *code == 429 || *code >= 500,
            Self::Io(_) => true,
        }
    }
}

impl std::fmt::Display for S3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(message) => write!(f, "S3 request failed: {message}"),
            Self::Status { code, key } => write!(f, "S3 store answered HTTP {code} for {key}"),
            Self::Io(message) => write!(f, "File error: {message}"),
        }
    }
}

/// Strips the URL and any credentials from a reqwest error before it is stored.
fn sanitize(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out".to_string()
    } else if error.is_connect() {
        "could not connect to the store".to_string()
    } else if error.is_body() {
        "the response body could not be read".to_string()
    } else {
        "the request failed".to_string()
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// AWS uri-encoding: unreserved characters stay, everything else is
/// `%XX` (uppercase). `/` is preserved unless `encode_slash` is set.
pub fn uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b'/' if !encode_slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Canonical headers + the matching `SignedHeaders` list. Header names are
/// lowercased and sorted; values are trimmed, as SigV4 requires.
fn canonical_headers(headers: &[(String, String)]) -> (String, String) {
    let mut sorted: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    let mut canonical = String::new();
    let mut signed = Vec::with_capacity(sorted.len());
    for (name, value) in sorted {
        canonical.push_str(&name);
        canonical.push(':');
        canonical.push_str(&value);
        canonical.push('\n');
        signed.push(name);
    }
    (canonical, signed.join(";"))
}

/// The Authorization header for one request. Pure, so the official AWS test
/// vector can be asserted in a unit test.
#[allow(clippy::too_many_arguments)]
pub fn sign_v4(
    method: &str,
    canonical_uri: &str,
    canonical_query: &str,
    headers: &[(String, String)],
    payload_hash: &str,
    amz_date: &str,
    region: &str,
    access_key_id: &str,
    secret_access_key: &str,
) -> String {
    let (canonical_header_text, signed_headers) = canonical_headers(headers);
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_header_text}\n{signed_headers}\n{payload_hash}"
    );
    let date = amz_date.get(0..8).unwrap_or(amz_date);
    let scope = format!("{date}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac_sha256(
        format!("AWS4{secret_access_key}").as_bytes(),
        date.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hmac_sha256(&k_signing, string_to_sign.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    format!(
        "AWS4-HMAC-SHA256 Credential={access_key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

pub struct S3Client {
    http: reqwest::Client,
    endpoint: String,
    region: String,
    bucket: String,
    access_key_id: String,
    secret_access_key: String,
    path_style: bool,
}

impl S3Client {
    pub fn new(
        endpoint: impl Into<String>,
        region: impl Into<String>,
        bucket: impl Into<String>,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
        path_style: bool,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            endpoint: endpoint.into().trim_end_matches('/').to_string(),
            region: region.into(),
            bucket: bucket.into(),
            access_key_id: access_key_id.into(),
            secret_access_key: secret_access_key.into(),
            path_style,
        }
    }

    /// Full URL of an object key. Path-style puts the bucket in the path
    /// (`endpoint/bucket/key`); virtual-host style puts it in the host
    /// (`bucket.host/key`).
    pub fn object_url(&self, key: &str) -> Result<String, S3Error> {
        let key = key.trim_start_matches('/');
        let encoded_key = uri_encode(key, false);
        if self.path_style {
            Ok(format!(
                "{}/{}/{}",
                self.endpoint,
                uri_encode(&self.bucket, true),
                encoded_key
            ))
        } else {
            let url = reqwest::Url::parse(&self.endpoint)
                .map_err(|_| S3Error::Io("the endpoint is not a valid URL".to_string()))?;
            let host = url
                .host_str()
                .ok_or_else(|| S3Error::Io("the endpoint has no host".to_string()))?;
            let port = url
                .port()
                .map(|port| format!(":{port}"))
                .unwrap_or_default();
            Ok(format!(
                "{}://{}.{}{}/{}",
                url.scheme(),
                self.bucket,
                host,
                port,
                encoded_key
            ))
        }
    }

    async fn send(
        &self,
        method: Method,
        key: &str,
        body: Vec<u8>,
    ) -> Result<reqwest::Response, S3Error> {
        let url = self.object_url(key)?;
        let parsed = reqwest::Url::parse(&url)
            .map_err(|_| S3Error::Io("the object URL is invalid".to_string()))?;
        let payload_hash = sha256_hex(&body);
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();

        let host = {
            let host = parsed
                .host_str()
                .ok_or_else(|| S3Error::Io("the endpoint has no host".to_string()))?;
            match parsed.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_string(),
            }
        };
        let headers = vec![
            ("host".to_string(), host),
            ("x-amz-content-sha256".to_string(), payload_hash.clone()),
            ("x-amz-date".to_string(), amz_date.clone()),
        ];
        let authorization = sign_v4(
            method.as_str(),
            parsed.path(),
            "",
            &headers,
            &payload_hash,
            &amz_date,
            &self.region,
            &self.access_key_id,
            &self.secret_access_key,
        );

        let request = self
            .http
            .request(method, &url)
            .header("x-amz-content-sha256", &payload_hash)
            .header("x-amz-date", &amz_date)
            .header(reqwest::header::AUTHORIZATION, authorization);
        let request = if body.is_empty() {
            request
        } else {
            request
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(body)
        };

        let response = request
            .send()
            .await
            .map_err(|e| S3Error::Http(sanitize(&e)))?;
        let status = response.status();
        if status.is_success() {
            Ok(response)
        } else {
            Err(S3Error::Status {
                code: status.as_u16(),
                key: key.to_string(),
            })
        }
    }

    /// Uploads one part, overwriting an existing object (idempotent retries).
    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<(), S3Error> {
        self.send(Method::PUT, key, bytes).await.map(|_| ())
    }

    /// Downloads one part back, for a restore or a verification pass.
    pub async fn get(&self, key: &str) -> Result<Vec<u8>, S3Error> {
        let response = self.send(Method::GET, key, Vec::new()).await?;
        response
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|e| S3Error::Http(sanitize(&e)))
    }

    /// Removes one object. `404` means it is already gone.
    pub async fn delete(&self, key: &str) -> Result<(), S3Error> {
        match self.send(Method::DELETE, key, Vec::new()).await {
            Ok(_) => Ok(()),
            Err(S3Error::Status { code: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aws_get_object_vector_matches_the_published_signature() {
        // Example from the AWS SigV4 documentation ("Example: GET Object").
        let headers = vec![
            (
                "host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("range".to_string(), "bytes=0-9".to_string()),
            (
                "x-amz-content-sha256".to_string(),
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(),
            ),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];

        let authorization = sign_v4(
            "GET",
            "/test.txt",
            "",
            &headers,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "20130524T000000Z",
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        );

        assert_eq!(
            authorization,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn headers_are_lowercased_sorted_and_trimmed() {
        let headers = vec![
            ("X-Amz-Date".to_string(), " 20130524T000000Z ".to_string()),
            ("Host".to_string(), "example.com".to_string()),
        ];
        let (canonical, signed) = canonical_headers(&headers);

        assert_eq!(canonical, "host:example.com\nx-amz-date:20130524T000000Z\n");
        assert_eq!(signed, "host;x-amz-date");
    }

    #[test]
    fn uri_encoding_follows_aws_rules() {
        assert_eq!(uri_encode("a b/c~d", false), "a%20b/c~d");
        assert_eq!(uri_encode("a b/c~d", true), "a%20b%2Fc~d");
    }

    #[test]
    fn path_style_urls_put_the_bucket_in_the_path() {
        let client = S3Client::new(
            "https://s3.us-east-005.backblazeb2.com/",
            "us-east-005",
            "prism-backups",
            "key",
            "secret",
            true,
        );
        assert_eq!(
            client.object_url("prism-parts/ab/hash_p0").unwrap(),
            "https://s3.us-east-005.backblazeb2.com/prism-backups/prism-parts/ab/hash_p0"
        );
    }

    #[test]
    fn virtual_host_urls_put_the_bucket_in_the_host() {
        let client = S3Client::new(
            "https://s3.amazonaws.com",
            "us-east-1",
            "prism-backups",
            "key",
            "secret",
            false,
        );
        assert_eq!(
            client.object_url("/prism-parts/ab/hash_p0").unwrap(),
            "https://prism-backups.s3.amazonaws.com/prism-parts/ab/hash_p0"
        );
    }

    #[test]
    fn status_errors_are_transient_only_for_server_side_codes() {
        assert!(S3Error::Status {
            code: 503,
            key: "x".into()
        }
        .is_transient());
        assert!(S3Error::Status {
            code: 429,
            key: "x".into()
        }
        .is_transient());
        assert!(!S3Error::Status {
            code: 403,
            key: "x".into()
        }
        .is_transient());
        assert!(!S3Error::Status {
            code: 404,
            key: "x".into()
        }
        .is_transient());
    }
}
