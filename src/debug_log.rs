//! `--debug <FILE>` (#250; neboto-tui#439): one line per HTTP attempt,
//! appended to a file, for finding out why a call fails on a live tenant.
//!
//! [`DebugLogPolicy`] sits in every pipeline's per-try slot (after the retry
//! policy, so a throttled call and each of its retries get a line), on ARM,
//! Graph and the update check alike, and in demo mode too (its replay
//! transport is beneath it). Each line is `key=value` fields, so
//! `grep status=4` and `grep error=` work:
//!
//! ```text
//! 2026-12-15T09:12:03.418Z pid=4242 GET host=management.azure.com path=/subscriptions/…/topics
//!   api-version=2025-02-15 query=$top status=403 ms=212 request-id=… correlation-id=…
//!   code=AuthorizationFailed error="The client … does not have authorization …"
//! ```
//!
//! **Never written:** any header value but the request ids and `retry-after`
//! (so never the `Authorization` header), any query value but the
//! `api-version`, any request body, and any response body beyond an error's
//! `code` and `message`. The file is created owner-only (`0600`) on Unix.

use azure_core::http::headers::HeaderName;
use azure_core::http::policies::{Policy, PolicyResult};
use azure_core::http::{AsyncRawResponse, Context, Request, Url};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Where the lines go: the file `--debug` names, or a buffer in tests.
pub struct DebugLog {
    path: PathBuf,
    sink: Mutex<Box<dyn Write + Send>>,
}

impl std::fmt::Debug for DebugLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DebugLog").field("path", &self.path).finish()
    }
}

impl DebugLog {
    fn write_line(&self, line: &str) {
        // A log that can't be written must never take a request down with it.
        if let Ok(mut sink) = self.sink.lock() {
            let _ = writeln!(sink, "{line}");
            let _ = sink.flush();
        }
    }
}

static LOG: OnceLock<Arc<DebugLog>> = OnceLock::new();

/// Open `path` for appending (created `0600`) and turn the log on for the
/// rest of the process. Called once, from `main`, before any pipeline is
/// built. Writes a first line naming the run.
pub fn init(path: &Path) -> std::io::Result<()> {
    let file = open(path)?;
    // Absolute, so a pane split out with `|` (another working directory)
    // appends to the same file.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let log = Arc::new(DebugLog { path, sink: Mutex::new(Box::new(file)) });
    log.write_line(&format!(
        "{} pid={} nebaz={} start",
        now(),
        std::process::id(),
        env!("CARGO_PKG_VERSION")
    ));
    let _ = LOG.set(log);
    Ok(())
}

/// The file, appended to; a new one is owner-only on Unix. An existing
/// file keeps its mode: it is the user's, from an earlier run.
fn open(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The file the log goes to, when `--debug` is on (a pane split out with
/// `|` logs to the same one).
pub fn path() -> Option<&'static Path> {
    LOG.get().map(|l| l.path.as_path())
}

/// The policy for a new pipeline's per-try slot, when the log is on.
pub fn policy() -> Option<Arc<dyn Policy>> {
    LOG.get().map(|log| Arc::new(DebugLogPolicy { log: log.clone() }) as Arc<dyn Policy>)
}

/// Logs each attempt that passes through it; never changes one.
#[derive(Debug)]
pub struct DebugLogPolicy {
    log: Arc<DebugLog>,
}

#[async_trait::async_trait]
impl Policy for DebugLogPolicy {
    async fn send(&self, ctx: &Context, request: &mut Request, next: &[Arc<dyn Policy>]) -> PolicyResult {
        let started = Instant::now();
        let url = request.url().clone();
        let method = request.method().to_string();
        let result = next[0].send(ctx, request, &next[1..]).await;
        let ms = started.elapsed().as_millis();
        let mut line = request_fields(&method, &url);
        match result {
            Ok(response) => {
                let status = u16::from(response.status());
                line.push_str(&format!(" status={status} ms={ms}"));
                let headers = response.headers();
                for (name, key) in [
                    ("x-ms-request-id", "request-id"),
                    ("request-id", "request-id"),
                    ("x-ms-correlation-request-id", "correlation-id"),
                    ("retry-after", "retry-after"),
                ] {
                    if let Some(v) = headers.get_optional_str(&HeaderName::from_static(name)) {
                        if !line.contains(&format!(" {key}=")) {
                            line.push_str(&format!(" {key}={}", field_value(v)));
                        }
                    }
                }
                if (200..300).contains(&status) {
                    self.log.write_line(&line);
                    return Ok(response);
                }
                // An error body is read to name it, then handed on whole.
                let (status_code, headers, body) = response.deconstruct();
                let bytes = body.collect().await?;
                if let Some((code, message)) = crate::error::service_error(&bytes) {
                    line.push_str(&format!(" code={} error={}", field_value(&code), quoted(&message)));
                }
                self.log.write_line(&line);
                Ok(AsyncRawResponse::from_bytes(status_code, headers, bytes))
            }
            Err(e) => {
                let root = crate::error::root_cause(&e);
                line.push_str(&format!(" ms={ms} error={}", quoted(&root)));
                self.log.write_line(&line);
                Err(e)
            }
        }
    }
}

/// `<time> pid=… GET host=… path=… [api-version=…] [query=k1,k2]`: the
/// query's keys only, its values never (a `$filter` names things, a
/// `$skiptoken` is opaque), except the `api-version`.
fn request_fields(method: &str, url: &Url) -> String {
    let mut line = format!(
        "{} pid={} {} host={} path={}",
        now(),
        std::process::id(),
        method,
        url.host_str().unwrap_or("-"),
        url.path()
    );
    let mut keys: Vec<String> = Vec::new();
    for (k, v) in url.query_pairs() {
        if k == "api-version" {
            line.push_str(&format!(" api-version={}", field_value(&v)));
        } else if !keys.iter().any(|seen| *seen == k) {
            keys.push(k.into_owned());
        }
    }
    if !keys.is_empty() {
        line.push_str(&format!(" query={}", keys.join(",")));
    }
    line
}

/// A bare value: no spaces or quotes, so a line splits on spaces.
fn field_value(v: &str) -> String {
    v.chars().filter(|c| !c.is_whitespace() && *c != '"').collect()
}

/// A free-text value in quotes, on one line, at most 400 characters.
fn quoted(text: &str) -> String {
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
    let clipped: String = one_line.chars().take(400).collect();
    format!("\"{clipped}\"")
}

fn now() -> String {
    azure_core::time::to_rfc3339(&azure_core::time::OffsetDateTime::now_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use azure_core::http::headers::Headers;
    use azure_core::http::StatusCode;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Buffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// The rest of the pipeline: answers with a fixed status and body.
    #[derive(Debug)]
    struct Answer(StatusCode, &'static str);
    #[async_trait::async_trait]
    impl Policy for Answer {
        async fn send(&self, _: &Context, _: &mut Request, _: &[Arc<dyn Policy>]) -> PolicyResult {
            let mut headers = Headers::new();
            headers.insert("x-ms-request-id", "req-1");
            headers.insert("x-ms-correlation-request-id", "corr-1");
            headers.insert("set-cookie", "session=SECRET-COOKIE");
            Ok(AsyncRawResponse::from_bytes(self.0, headers, self.1.as_bytes().to_vec()))
        }
    }

    fn policy(buffer: &Buffer) -> DebugLogPolicy {
        DebugLogPolicy { log: Arc::new(DebugLog { path: PathBuf::from("test"), sink: Mutex::new(Box::new(buffer.clone())) }) }
    }

    fn request() -> Request {
        let url = Url::parse(
            "https://management.azure.com/subscriptions/s1/providers/Microsoft.EventGrid/topics\
             ?api-version=2025-02-15&%24filter=name+eq+%27secret-name%27&%24top=100",
        )
        .unwrap();
        let mut r = crate::azure::arm::get_for_test(url);
        r.insert_header("authorization", "Bearer SECRET-TOKEN");
        r
    }

    async fn run(answer: Answer) -> (String, AsyncRawResponse) {
        let buffer = Buffer::default();
        let next: Vec<Arc<dyn Policy>> = vec![Arc::new(answer)];
        let response = policy(&buffer).send(&Context::new(), &mut request(), &next).await.unwrap();
        (buffer.text(), response)
    }

    #[tokio::test]
    async fn a_failure_logs_its_code_and_message_and_the_body_still_reaches_the_caller() {
        let body = r#"{"error":{"code":"AuthorizationFailed","message":"The client does not have\n authorization to perform \"read\"."}}"#;
        let (text, response) = run(Answer(StatusCode::Forbidden, body)).await;
        assert_eq!(text.lines().count(), 1, "{text}");
        for field in [
            " GET host=management.azure.com path=/subscriptions/s1/providers/Microsoft.EventGrid/topics",
            " api-version=2025-02-15",
            " query=$filter,$top",
            " status=403",
            " request-id=req-1",
            " correlation-id=corr-1",
            " code=AuthorizationFailed",
            " error=\"The client does not have authorization to perform 'read'.\"",
        ] {
            assert!(text.contains(field), "{field:?} missing from {text}");
        }
        assert_eq!(response.status(), StatusCode::Forbidden);
        assert_eq!(response.into_body().collect().await.unwrap().as_ref(), body.as_bytes());
    }

    #[tokio::test]
    async fn no_token_query_value_cookie_or_success_body_is_written() {
        let (ok, _) = run(Answer(StatusCode::Ok, r#"{"value":[{"name":"SECRET-BODY"}]}"#)).await;
        let (fail, _) = run(Answer(StatusCode::NotFound, r#"{"error":{"code":"NotFound","message":"gone"}}"#)).await;
        for text in [&ok, &fail] {
            for planted in ["SECRET-TOKEN", "Bearer", "secret-name", "SECRET-COOKIE", "SECRET-BODY"] {
                assert!(!text.contains(planted), "a planted value leaked into: {text}");
            }
        }
        assert!(ok.contains(" status=200 ") && !ok.contains("code="), "{ok}");
    }

    #[tokio::test]
    async fn a_transport_failure_logs_its_root_cause() {
        #[derive(Debug)]
        struct Refused;
        #[async_trait::async_trait]
        impl Policy for Refused {
            async fn send(&self, _: &Context, _: &mut Request, _: &[Arc<dyn Policy>]) -> PolicyResult {
                Err(azure_core::Error::with_message(azure_core::error::ErrorKind::Io, "connection refused"))
            }
        }
        let buffer = Buffer::default();
        let next: Vec<Arc<dyn Policy>> = vec![Arc::new(Refused)];
        assert!(policy(&buffer).send(&Context::new(), &mut request(), &next).await.is_err());
        let text = buffer.text();
        assert!(text.contains(" error=\"connection refused\"") && !text.contains("status="), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_owner_only_and_appended_to() {
        use std::os::unix::fs::PermissionsExt;
        // Not `init`: that turns the log on for the whole test binary.
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh.log");
        open(&fresh).unwrap();
        assert_eq!(std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777, 0o600);
        let earlier = dir.path().join("earlier.log");
        std::fs::write(&earlier, "earlier run\n").unwrap();
        writeln!(open(&earlier).unwrap(), "this run").unwrap();
        assert_eq!(std::fs::read_to_string(&earlier).unwrap(), "earlier run\nthis run\n");
    }
}
