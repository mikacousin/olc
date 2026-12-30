//! GDTF Share (`gdtf-share.com`) public API client for browsing and downloading `.gdtf` fixtures.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

const GDTF_SHARE_LOGIN_URL: &str = "https://gdtf-share.com/apis/public/login.php";
const GDTF_SHARE_LIST_URL: &str = "https://gdtf-share.com/apis/public/getList.php";
const GDTF_SHARE_DOWNLOAD_URL: &str = "https://gdtf-share.com/apis/public/downloadFile.php";

/// Metadata entry returned by the GDTF Share catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GdtfShareEntry {
    pub rid: u64,
    pub manufacturer: String,
    pub fixture: String,
    pub revision: String,
    pub last_modified: u64,
    pub rating: f32,
}

/// Errors produced by [`GdtfShareClient`].
#[derive(Debug, Error)]
pub enum GdtfShareError {
    #[error("HTTP transport error: {0}")]
    Transport(String),
    #[error("GDTF Share API error: {0}")]
    Api(String),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Pluggable HTTP transport for [`GdtfShareClient`] (system `curl` or mock in tests).
pub trait GdtfHttpTransport: Send + Sync {
    /// Send an HTTP POST with JSON `body`, persisting cookies to `cookie_jar`.
    fn post_json(&self, url: &str, body: &str, cookie_jar: &Path)
    -> Result<String, GdtfShareError>;

    /// Send an HTTP GET returning raw response bytes, reading cookies from `cookie_jar`.
    fn get_bytes(&self, url: &str, cookie_jar: &Path) -> Result<Vec<u8>, GdtfShareError>;
}

/// Cross-platform HTTP transport backed by the system `curl` CLI.
#[derive(Debug, Default, Clone, Copy)]
pub struct CurlHttpTransport;

impl GdtfHttpTransport for CurlHttpTransport {
    fn post_json(
        &self,
        url: &str,
        body: &str,
        cookie_jar: &Path,
    ) -> Result<String, GdtfShareError> {
        let jar = cookie_jar.to_string_lossy();
        let output = Command::new("curl")
            .args([
                "-sS",
                "-f",
                "-c",
                &jar,
                "-b",
                &jar,
                "-X",
                "POST",
                "-H",
                "Content-Type: application/json",
                "-d",
                body,
                url,
            ])
            .output()
            .map_err(|e| GdtfShareError::Transport(format!("failed to spawn curl: {e}")))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(GdtfShareError::Transport(format!(
                "curl failed ({}): {}",
                output.status,
                err.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn get_bytes(&self, url: &str, cookie_jar: &Path) -> Result<Vec<u8>, GdtfShareError> {
        let jar = cookie_jar.to_string_lossy();
        let output = Command::new("curl")
            .args(["-sS", "-f", "-L", "-c", &jar, "-b", &jar, url])
            .output()
            .map_err(|e| GdtfShareError::Transport(format!("failed to spawn curl: {e}")))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(GdtfShareError::Transport(format!(
                "curl failed ({}): {}",
                output.status,
                err.trim()
            )));
        }
        Ok(output.stdout)
    }
}

/// Client for the GDTF Share public catalog and `.gdtf` archive download API.
pub struct GdtfShareClient<T: GdtfHttpTransport = CurlHttpTransport> {
    transport: T,
    cookie_jar: PathBuf,
    logged_in: bool,
}

impl Default for GdtfShareClient<CurlHttpTransport> {
    fn default() -> Self {
        Self::new(
            CurlHttpTransport,
            std::env::temp_dir().join("olc_gdtf_share_cookies.txt"),
        )
    }
}

impl<T: GdtfHttpTransport> GdtfShareClient<T> {
    /// Create a [`GdtfShareClient`] using `transport` and `cookie_jar`.
    pub fn new(transport: T, cookie_jar: PathBuf) -> Self {
        Self {
            transport,
            cookie_jar,
            logged_in: false,
        }
    }

    /// Return `true` if [`Self::login`] succeeded for this session.
    pub fn is_logged_in(&self) -> bool {
        self.logged_in
    }

    /// Authenticate with `gdtf-share.com` using `username` and `password`.
    pub fn login(&mut self, username: &str, password: &str) -> Result<(), GdtfShareError> {
        let payload = json!({
            "user": username,
            "password": password,
        })
        .to_string();
        let resp_text =
            self.transport
                .post_json(GDTF_SHARE_LOGIN_URL, &payload, &self.cookie_jar)?;
        let val: Value = serde_json::from_str(&resp_text)?;
        let ok = val.get("result").and_then(Value::as_bool).unwrap_or(false);
        if !ok {
            let msg = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Login rejected by GDTF Share");
            return Err(GdtfShareError::Api(msg.to_string()));
        }
        self.logged_in = true;
        Ok(())
    }

    /// Fetch the full GDTF Share fixture revision list.
    pub fn fetch_list(&self) -> Result<Vec<GdtfShareEntry>, GdtfShareError> {
        let bytes = self
            .transport
            .get_bytes(GDTF_SHARE_LIST_URL, &self.cookie_jar)?;
        let val: Value = serde_json::from_slice(&bytes)?;
        let arr = val.get("list").and_then(Value::as_array).ok_or_else(|| {
            GdtfShareError::Api("Missing 'list' array in GDTF Share response".into())
        })?;

        let mut entries = Vec::with_capacity(arr.len());
        for item in arr {
            let Some(rid) = item.get("rid").and_then(Value::as_u64) else {
                continue;
            };
            entries.push(GdtfShareEntry {
                rid,
                manufacturer: item
                    .get("manufacturer")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                fixture: item
                    .get("fixture")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                revision: item
                    .get("revision")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                last_modified: item
                    .get("lastModified")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                rating: item.get("rating").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            });
        }
        Ok(entries)
    }

    /// Filter `entries` case-insensitively across manufacturer and fixture name.
    pub fn search<'a>(entries: &'a [GdtfShareEntry], query: &str) -> Vec<&'a GdtfShareEntry> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return entries.iter().collect();
        }
        entries
            .iter()
            .filter(|e| {
                e.manufacturer.to_ascii_lowercase().contains(&q)
                    || e.fixture.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Download raw `.gdtf` archive bytes for revision `rid`.
    pub fn download_gdtf(&self, rid: u64) -> Result<Vec<u8>, GdtfShareError> {
        let url = format!("{GDTF_SHARE_DOWNLOAD_URL}?rid={rid}");
        let bytes = self.transport.get_bytes(&url, &self.cookie_jar)?;
        if bytes.is_empty() {
            return Err(GdtfShareError::Api(format!(
                "Empty archive returned for rid={rid}"
            )));
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockTransport {
        login_ok: bool,
    }

    impl GdtfHttpTransport for MockTransport {
        fn post_json(
            &self,
            _url: &str,
            _body: &str,
            _cookie_jar: &Path,
        ) -> Result<String, GdtfShareError> {
            if self.login_ok {
                Ok(r#"{"result":true}"#.to_string())
            } else {
                Ok(r#"{"result":false,"error":"Invalid credentials"}"#.to_string())
            }
        }

        fn get_bytes(&self, url: &str, _cookie_jar: &Path) -> Result<Vec<u8>, GdtfShareError> {
            if url.contains("getList.php") {
                Ok(br#"{"result":true,"list":[{"rid":42,"manufacturer":"Robe","fixture":"MegaPointe","revision":"1.2","lastModified":1700000000,"rating":4.8},{"rid":99,"manufacturer":"ETC","fixture":"Source Four LED","revision":"2.0","lastModified":1700000100,"rating":4.9}]}"#.to_vec())
            } else if url.contains("rid=42") {
                Ok(b"PK\x03\x04mock-gdtf".to_vec())
            } else {
                Err(GdtfShareError::Api("Unknown URL".into()))
            }
        }
    }

    #[test]
    fn gdtf_share_client_login_list_search_and_download() {
        let jar = std::env::temp_dir().join("olc_mock_gdtf_jar.txt");
        let mut bad = GdtfShareClient::new(MockTransport { login_ok: false }, jar.clone());
        assert!(bad.login("u", "p").is_err());

        let mut client = GdtfShareClient::new(MockTransport { login_ok: true }, jar);
        client.login("user", "pass").expect("login");
        assert!(client.is_logged_in());

        let list = client.fetch_list().expect("list");
        assert_eq!(list.len(), 2);
        let hits = GdtfShareClient::<MockTransport>::search(&list, "mega");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rid, 42);

        let bytes = client.download_gdtf(42).expect("download");
        assert!(bytes.starts_with(b"PK"));
    }
}
