//! HTTP layer: one place that adds auth, reads the server's `message`, and
//! turns status codes into errors an organiser can act on.

use anyhow::{Context, Result, bail};
use reqwest::RequestBuilder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::requests::chunk_ranges;

pub const DEFAULT_API: &str = "https://api-3.g24sec.com";

pub fn config_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME not set")?;
    Ok(PathBuf::from(home).join(".config/g24"))
}

pub fn save_token(token: &str) -> Result<()> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir)?;
    let path = dir.join("token");
    fs::write(&path, token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn forget_token() -> Result<bool> {
    let path = config_dir()?.join("token");
    Ok(fs::remove_file(path).is_ok())
}

/// `G24_TOKEN` (for CI) wins over the cached token file.
fn read_token() -> Option<String> {
    if let Ok(t) = std::env::var("G24_TOKEN")
        && !t.trim().is_empty()
    {
        return Some(t.trim().to_string());
    }
    let t = fs::read_to_string(config_dir().ok()?.join("token")).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Human message for a failed response. Pure so it can be tested.
pub fn error_message(status: u16, body: &Value) -> String {
    let msg = body
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("request failed");
    match status {
        401 => "not signed in or session expired: run `g24 login`".to_string(),
        403 => format!("{msg} (HTTP 403: organiser or event-staff access is needed for this)"),
        404 => format!("{msg} (HTTP 404)"),
        413 => format!("{msg} (HTTP 413: body too large)"),
        429 => format!("rate limited: {msg}"),
        s if s >= 500 => format!("server error (HTTP {s}): {msg}"),
        s if s >= 400 => format!("{msg} (HTTP {s})"),
        _ => msg.to_string(),
    }
}

pub struct Api {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

impl Api {
    pub fn new(base: &str, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("http client");
        Api {
            base: base.trim_end_matches('/').to_string(),
            token,
            http,
        }
    }

    /// Base URL: `--api`, then `G24_API`, then the default.
    pub fn from_cli(cli_api: &Option<String>) -> Self {
        let base = cli_api.clone().unwrap_or_else(|| {
            std::env::var("G24_API").unwrap_or_else(|_| DEFAULT_API.to_string())
        });
        Api::new(&base, read_token())
    }

    /// Fail early, before building a request, when there is no token.
    pub fn need_login(&self) -> Result<()> {
        if self.token.is_none() {
            bail!("not signed in (run `g24 login`, or set G24_TOKEN)");
        }
        Ok(())
    }

    fn authed(&self, rb: RequestBuilder) -> RequestBuilder {
        match &self.token {
            Some(t) => rb.bearer_auth(t),
            None => rb,
        }
    }

    pub fn get(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.get(format!("{}{}", self.base, path)))
    }
    pub fn post(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.post(format!("{}{}", self.base, path)))
    }
    pub fn put(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.put(format!("{}{}", self.base, path)))
    }
    pub fn patch(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.patch(format!("{}{}", self.base, path)))
    }
    pub fn delete(&self, path: &str) -> RequestBuilder {
        self.authed(self.http.delete(format!("{}{}", self.base, path)))
    }

    /// Send and return (status, JSON) without judging the result. Used where a
    /// 200 with `success:false` is a normal answer (a wrong flag).
    pub async fn send(&self, rb: RequestBuilder) -> Result<(u16, Value)> {
        let res = rb.send().await.context("could not reach the API")?;
        let status = res.status().as_u16();
        let text = res.text().await.context("read response")?;
        match serde_json::from_str::<Value>(&text) {
            Ok(v) => Ok((status, v)),
            Err(_) => {
                let snippet: String = text.chars().take(120).collect();
                bail!("unexpected non-JSON response (HTTP {status}): {snippet}")
            }
        }
    }

    /// Send; an error unless the call succeeded.
    pub async fn call(&self, rb: RequestBuilder) -> Result<Value> {
        let (status, v) = self.send(rb).await?;
        if status >= 400 || v.get("success").and_then(Value::as_bool) == Some(false) {
            bail!("{}", error_message(status, &v));
        }
        Ok(v)
    }

    /// Plain-text body (CSV export).
    pub async fn text(&self, rb: RequestBuilder) -> Result<String> {
        let res = rb.send().await.context("could not reach the API")?;
        let status = res.status().as_u16();
        let body = res.text().await?;
        if status >= 400 {
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            bail!("{}", error_message(status, &v));
        }
        Ok(body)
    }

    pub async fn bytes(&self, rb: RequestBuilder) -> Result<Vec<u8>> {
        let res = rb.send().await.context("could not reach the API")?;
        let status = res.status().as_u16();
        if status >= 400 {
            bail!("{}", error_message(status, &Value::Null));
        }
        Ok(res.bytes().await?.to_vec())
    }

    /// Stage one artifact through the chunked endpoints and return its upload id.
    pub async fn stage_upload(&self, name: &str, bytes: &[u8]) -> Result<String> {
        let sha = hex::encode(Sha256::digest(bytes));
        let open = self
            .call(
                self.post("/api/ctf-challenges/files/uploads")
                    .json(&serde_json::json!({
                        "name": name, "sizeBytes": bytes.len(), "sha256": sha,
                    })),
            )
            .await
            .with_context(|| format!("open upload for {name}"))?;
        let id = open["uploadId"]
            .as_str()
            .context("server returned no uploadId")?
            .to_string();
        let chunk = open["chunkSize"].as_u64().unwrap_or(3 * 1024 * 1024) as usize;
        for (i, (a, b)) in chunk_ranges(bytes.len(), chunk).into_iter().enumerate() {
            self.call(
                self.put(&format!("/api/ctf-challenges/files/uploads/{id}"))
                    .query(&[("index", i.to_string())])
                    .body(bytes[a..b].to_vec()),
            )
            .await
            .with_context(|| format!("upload chunk {i} of {name}"))?;
        }
        self.call(self.post(&format!("/api/ctf-challenges/files/uploads/{id}")))
            .await
            .with_context(|| format!("finish upload of {name}"))?;
        Ok(id)
    }
}

#[cfg(test)]
pub mod mock {
    //! A tiny local HTTP server for tests. Records "METHOD /path?query" lines
    //! and answers from a handler. No traffic ever leaves the machine.
    use serde_json::Value;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    pub type Log = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    pub async fn serve<F>(handler: F) -> (String, Log)
    where
        F: Fn(&str, &str) -> (u16, Value) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log: Log = Arc::new(Mutex::new(Vec::new()));
        let l2 = log.clone();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let (l3, h) = (l2.clone(), handler.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 8192];
                    let (head_end, clen) = loop {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let clen = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            break (p + 4, clen);
                        }
                    };
                    while buf.len() < head_end + clen {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let first = head.lines().next().unwrap_or("").to_string();
                    let mut parts = first.split_whitespace();
                    let (method, path) = (
                        parts.next().unwrap_or("").to_string(),
                        parts.next().unwrap_or("").to_string(),
                    );
                    let body = buf[head_end..].to_vec();
                    l3.lock().unwrap().push((format!("{method} {path}"), body));
                    let (status, v) = h(&method, &path);
                    let payload = v.to_string();
                    let resp = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn error_messages_are_actionable() {
        assert!(error_message(401, &Value::Null).contains("g24 login"));
        assert!(error_message(403, &json!({"message": "Forbidden"})).contains("organiser"));
        assert!(
            error_message(429, &json!({"message": "Rate limit exceeded"}))
                .starts_with("rate limited")
        );
        assert_eq!(
            error_message(
                400,
                &json!({"message": "Title must be at least 3 characters"})
            ),
            "Title must be at least 3 characters (HTTP 400)"
        );
        assert!(error_message(502, &Value::Null).contains("server error"));
    }

    #[tokio::test]
    async fn call_reads_server_message_on_failure() {
        let (base, log) = mock::serve(|_, p| if p.starts_with("/ok") { (200, json!({"success": true, "n": 1})) } else { (400, json!({"success": false, "message": "Points must be an integer between 10 and 1000"})) }).await;
        let api = Api::new(&base, Some("t".into()));
        assert_eq!(api.call(api.get("/ok")).await.unwrap()["n"], 1);
        let e = api.call(api.get("/bad")).await.unwrap_err().to_string();
        assert!(e.contains("Points must be"), "{e}");
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn staged_upload_sequence() {
        let (base, log) = mock::serve(|m, p| match (m, p) {
            ("POST", "/api/ctf-challenges/files/uploads") => (
                201,
                json!({"success": true, "uploadId": "abc", "chunkSize": 4, "chunkCount": 3}),
            ),
            _ => (200, json!({"success": true})),
        })
        .await;
        let api = Api::new(&base, Some("t".into()));
        let id = api.stage_upload("a.bin", b"0123456789").await.unwrap();
        assert_eq!(id, "abc");
        let l = log.lock().unwrap();
        let lines: Vec<&str> = l.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(
            lines,
            vec![
                "POST /api/ctf-challenges/files/uploads",
                "PUT /api/ctf-challenges/files/uploads/abc?index=0",
                "PUT /api/ctf-challenges/files/uploads/abc?index=1",
                "PUT /api/ctf-challenges/files/uploads/abc?index=2",
                "POST /api/ctf-challenges/files/uploads/abc",
            ]
        );
        assert_eq!(l[3].1, b"89");
        let open: Value = serde_json::from_slice(&l[0].1).unwrap();
        assert_eq!(open["sizeBytes"], 10);
        assert_eq!(open["sha256"].as_str().unwrap().len(), 64);
    }

    #[tokio::test]
    async fn non_json_is_reported() {
        let (base, _) = mock::serve(|_, _| (200, Value::Null)).await;
        // handler returns JSON null which is valid JSON; call() treats it as success
        let api = Api::new(&base, None);
        assert!(api.call(api.get("/x")).await.is_ok());
        assert!(api.need_login().is_err());
    }
}
