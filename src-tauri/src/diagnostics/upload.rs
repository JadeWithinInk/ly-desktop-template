use super::{LOG_BUDGET, Registered, Sources, log_files, session::PreviousRun, write_bundle};
use crate::i18n::{Text, number, text};
use crate::projects::atomic_file;
use reqwest::{
    Url,
    blocking::{Body, Client, Response},
    header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER, USER_AGENT},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;

pub const MODULE: &str = "diagnostics-upload";
pub const DESCRIPTION_LIMIT: usize = 4000;
pub const CONTACT_LIMIT: usize = 200;
const DEFAULT_MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_BYTES_RANGE: std::ops::RangeInclusive<u64> = 1024 * 1024..=512 * 1024 * 1024;
const KEEP_FAILED: usize = 3;
const RESPONSE_LIMIT: u64 = 64 * 1024;
const RECEIPT_LIMIT: usize = 128;
const MESSAGE_LIMIT: usize = 200;
const AGENT: &str = "ly-desktop-diagnostics/1";
const RESERVED_HEADERS: &[&str] = &[
    "host",
    "content-type",
    "content-length",
    "transfer-encoding",
    "connection",
    "expect",
    "user-agent",
    "idempotency-key",
];

fn default_max_bytes() -> u64 {
    DEFAULT_MAX_BYTES
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub endpoint: Url,
    pub product: String,
    pub headers: HeaderMap,
    pub max_bytes: u64,
}

fn loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

impl Config {
    pub fn bundled() -> Result<Self, Text> {
        serde_json::from_str(include_str!("../../diagnostics.json"))
            .map_err(|e| text!("diagnostics.config.invalid", error = e.to_string()))
    }

    pub fn target(&self) -> Result<Option<Target>, Text> {
        if !self.enabled {
            return Ok(None);
        }
        let endpoint =
            Url::parse(self.endpoint.trim()).map_err(|_| text!("diagnostics.config.endpoint"))?;
        let local_http =
            cfg!(debug_assertions) && endpoint.scheme() == "http" && loopback(&endpoint);
        if endpoint.scheme() != "https" && !local_http {
            return Err(text!("diagnostics.config.https"));
        }
        if !endpoint.username().is_empty() || endpoint.password().is_some() {
            return Err(text!("diagnostics.config.credentials"));
        }
        let product = self.product.trim();
        if product.len() > 64
            || !product
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(text!("diagnostics.config.product"));
        }
        if !MAX_BYTES_RANGE.contains(&self.max_bytes) {
            return Err(text!("diagnostics.config.maxBytes"));
        }
        let mut headers = HeaderMap::new();
        for (name, value) in &self.headers {
            let parsed = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| text!("diagnostics.config.headerName", name = name))?;
            if RESERVED_HEADERS.contains(&parsed.as_str()) {
                return Err(text!("diagnostics.config.headerReserved", name = name));
            }
            let value = HeaderValue::from_str(value)
                .map_err(|_| text!("diagnostics.config.headerValue", name = name))?;
            headers.insert(parsed, value);
        }
        Ok(Some(Target {
            endpoint,
            product: product.into(),
            headers,
            max_bytes: self.max_bytes,
        }))
    }

    pub fn ready(&self) -> Result<Target, Text> {
        self.target()?
            .ok_or_else(|| text!("diagnostics.config.disabled"))
    }
}

pub fn summary() -> Value {
    match Config::bundled() {
        Ok(config) => json!({
            "enabled": config.enabled,
            "endpoint": config.endpoint,
            "valid": config.target().is_ok(),
        }),
        Err(_) => json!({ "enabled": false, "valid": false }),
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub attempts: u32,
    pub backoff: Duration,
    pub max_wait: Duration,
    pub connect_timeout: Duration,
    pub base_timeout: Duration,
    pub min_rate: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            attempts: 4,
            backoff: Duration::from_secs(2),
            max_wait: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(15),
            base_timeout: Duration::from_secs(60),
            min_rate: 64 * 1024,
        }
    }
}

impl Policy {
    fn timeout(&self, bytes: u64) -> Duration {
        self.base_timeout + Duration::from_secs(bytes / self.min_rate.max(1))
    }

    fn wait(&self, attempt: u32) -> Duration {
        self.backoff
            .saturating_mul(1 << (attempt - 1).min(16))
            .min(self.max_wait)
    }
}

pub trait Monitor: Send + Sync {
    fn cancelled(&self) -> bool;
    fn step(&self, ratio: Option<f64>, text: Text);
}

impl Monitor for crate::tasks::TaskHandle {
    fn cancelled(&self) -> bool {
        self.check().is_err()
    }

    fn step(&self, ratio: Option<f64>, text: Text) {
        self.progress(ratio, text);
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    Manual,
    Automatic,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppMeta {
    pub name: String,
    pub version: String,
    pub commit: String,
    pub built_at: String,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub trigger: Trigger,
    pub description: String,
    pub contact: String,
    pub previous_run: Option<PreviousRun>,
}

impl Request {
    pub fn checked(self) -> Result<Self, Text> {
        let description = self.description.trim().to_owned();
        let contact = self.contact.trim().to_owned();
        if description.chars().count() > DESCRIPTION_LIMIT {
            return Err(text!(
                "diagnostics.upload.descriptionTooLong",
                max = number(DESCRIPTION_LIMIT as f64)
            ));
        }
        if contact.chars().count() > CONTACT_LIMIT {
            return Err(text!(
                "diagnostics.upload.contactTooLong",
                max = number(CONTACT_LIMIT as f64)
            ));
        }
        Ok(Self {
            description,
            contact,
            ..self
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BundleMeta<'a> {
    file_name: &'a str,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata<'a> {
    format: &'static str,
    version: u32,
    upload_id: &'a str,
    install_id: &'a str,
    product: &'a str,
    trigger: Trigger,
    app: &'a AppMeta,
    description: &'a str,
    contact: &'a str,
    previous_run: Option<&'a PreviousRun>,
    bundle: BundleMeta<'a>,
    created_at: String,
}

#[derive(Debug, PartialEq)]
pub struct Accepted {
    pub receipt: Option<String>,
    pub attempts: u32,
}

#[derive(Debug, PartialEq)]
pub enum SendError {
    Cancelled,
    Rejected {
        status: u16,
        message: Option<String>,
    },
    Failed {
        attempts: u32,
        reason: Text,
    },
}

impl SendError {
    fn text(&self) -> Text {
        match self {
            Self::Cancelled => cancelled(),
            Self::Rejected {
                status,
                message: Some(message),
            } => text!(
                "diagnostics.upload.rejectedWithMessage",
                status = *status,
                message = message
            ),
            Self::Rejected { status, .. } => {
                text!("diagnostics.upload.rejected", status = *status)
            }
            Self::Failed { attempts, reason } => text!(
                "diagnostics.upload.failed",
                count = number(f64::from(*attempts)),
                reason = reason.clone()
            ),
        }
    }
}

/// 整数参数按当前语言格式化；`i18n::number` 以浮点数保存，Rust 渲染时会显示为 `3.0`。
fn cancelled() -> Text {
    text!("diagnostics.upload.cancelled")
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1024.0 / 1024.0)
}

struct Counting<R> {
    inner: R,
    sent: u64,
    total: u64,
    reported: u64,
    monitor: Arc<dyn Monitor>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.monitor.cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, cancelled()));
        }
        let read = self.inner.read(buf)?;
        self.sent += read as u64;
        if self.sent - self.reported >= (self.total / 100).max(64 * 1024) || self.sent == self.total
        {
            self.reported = self.sent;
            self.monitor.step(
                Some(self.sent as f64 / self.total.max(1) as f64),
                text!(
                    "diagnostics.upload.progress",
                    sent = megabytes(self.sent),
                    total = megabytes(self.total)
                ),
            );
        }
        Ok(read)
    }
}

struct Multipart {
    boundary: String,
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Multipart {
    fn new(metadata: &[u8], file_name: &str) -> Self {
        let boundary = format!("ly-diagnostics-{}", uuid::Uuid::new_v4().simple());
        let mut head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json; charset=utf-8\r\n\r\n"
        )
        .into_bytes();
        head.extend_from_slice(metadata);
        head.extend_from_slice(
            format!(
                "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"bundle\"; filename=\"{file_name}\"\r\nContent-Type: application/zip\r\n\r\n"
            )
            .as_bytes(),
        );
        let tail = format!("\r\n--{boundary}--\r\n").into_bytes();
        Self {
            boundary,
            head,
            tail,
        }
    }
}

fn clip(text: &str, limit: usize) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn reply(response: Response) -> Value {
    let mut bytes = Vec::new();
    let _ = response.take(RESPONSE_LIMIT).read_to_end(&mut bytes);
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn receipt(body: &Value) -> Option<String> {
    let text = body.get("receipt").and_then(Value::as_str)?.trim();
    (!text.is_empty()
        && text.chars().count() <= RECEIPT_LIMIT
        && !text.chars().any(char::is_control))
    .then(|| text.to_owned())
}

fn retry_after(response: &Response, policy: &Policy) -> Option<Duration> {
    let seconds: u64 = response
        .headers()
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds).min(policy.max_wait))
}

fn network_reason(error: &reqwest::Error) -> Text {
    if error.is_timeout() {
        text!("diagnostics.upload.timeout")
    } else {
        text!("diagnostics.upload.unreachable")
    }
}

fn pause(duration: Duration, monitor: &dyn Monitor) -> Result<(), SendError> {
    let until = Instant::now() + duration;
    while Instant::now() < until {
        if monitor.cancelled() {
            return Err(SendError::Cancelled);
        }
        std::thread::sleep((until - Instant::now()).min(Duration::from_millis(100)));
    }
    Ok(())
}

pub fn send(
    target: &Target,
    policy: &Policy,
    upload_id: &str,
    metadata: &[u8],
    file: &Path,
    monitor: Arc<dyn Monitor>,
) -> Result<Accepted, SendError> {
    let size = fs::metadata(file)
        .map_err(|e| SendError::Failed {
            attempts: 0,
            reason: text!("diagnostics.upload.readFailed", error = e),
        })?
        .len();
    let file_name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "diagnostics.zip".into());
    let parts = Multipart::new(metadata, &file_name);
    let total = parts.head.len() as u64 + size + parts.tail.len() as u64;
    let client = Client::builder()
        .connect_timeout(policy.connect_timeout)
        .timeout(policy.timeout(total))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| SendError::Failed {
            attempts: 0,
            reason: text!("diagnostics.upload.clientFailed", error = e.to_string()),
        })?;
    let mut last = Text::Raw(String::new());
    for attempt in 1..=policy.attempts.max(1) {
        if monitor.cancelled() {
            return Err(SendError::Cancelled);
        }
        let source = File::open(file).map_err(|e| SendError::Failed {
            attempts: attempt - 1,
            reason: text!("diagnostics.upload.readFailed", error = e),
        })?;
        let body = Counting {
            inner: Cursor::new(parts.head.clone())
                .chain(source.take(size))
                .chain(Cursor::new(parts.tail.clone())),
            sent: 0,
            total,
            reported: 0,
            monitor: monitor.clone(),
        };
        let sent = client
            .post(target.endpoint.clone())
            .headers(target.headers.clone())
            .header(USER_AGENT, AGENT)
            .header("Idempotency-Key", upload_id)
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={}", parts.boundary),
            )
            .body(Body::sized(body, total))
            .send();
        let wait = match sent {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    return Ok(Accepted {
                        receipt: receipt(&reply(response)),
                        attempts: attempt,
                    });
                }
                let code = status.as_u16();
                let retryable = matches!(code, 408 | 429) || status.is_server_error();
                let wait = retry_after(&response, policy);
                let message = reply(response)
                    .get("message")
                    .and_then(Value::as_str)
                    .and_then(|m| clip(m, MESSAGE_LIMIT));
                tracing::warn!(status = code, attempt, ?message, "技术支持服务未接受诊断包");
                if !retryable {
                    return Err(SendError::Rejected {
                        status: code,
                        message,
                    });
                }
                last = match message {
                    Some(message) => text!(
                        "diagnostics.upload.unavailableWithMessage",
                        status = code,
                        message = message
                    ),
                    None => text!("diagnostics.upload.unavailable", status = code),
                };
                wait.unwrap_or_else(|| policy.wait(attempt))
            }
            Err(error) => {
                if monitor.cancelled() {
                    return Err(SendError::Cancelled);
                }
                tracing::warn!(attempt, %error, "诊断包发送失败");
                last = network_reason(&error);
                policy.wait(attempt)
            }
        };
        if attempt < policy.attempts {
            monitor.step(
                None,
                text!(
                    "diagnostics.upload.retrying",
                    attempt = attempt,
                    reason = last.clone(),
                    count = number(wait.as_secs_f64().ceil())
                ),
            );
            pause(wait, monitor.as_ref())?;
        }
    }
    Err(SendError::Failed {
        attempts: policy.attempts.max(1),
        reason: last,
    })
}

pub fn install_id(dir: &Path) -> io::Result<String> {
    let path = dir.join("install-id");
    if let Ok(text) = fs::read_to_string(&path)
        && let Ok(id) = uuid::Uuid::parse_str(text.trim())
    {
        return Ok(id.to_string());
    }
    fs::create_dir_all(dir)?;
    let id = uuid::Uuid::new_v4().to_string();
    atomic_file(&path, |file| file.write_all(id.as_bytes()))?;
    Ok(id)
}

fn prune(outbox: &Path, keep: usize) {
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(outbox)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".zip"))
        .filter_map(|e| {
            let meta = e.path().symlink_metadata().ok()?;
            meta.is_file()
                .then_some(())
                .and_then(|_| Some((meta.modified().ok()?, e.path())))
        })
        .collect();
    kept.sort_by(|a, b| b.cmp(a));
    for (_, path) in kept.into_iter().skip(keep) {
        let _ = fs::remove_file(path);
    }
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub struct Job {
    pub sources: Sources,
    pub modules: Arc<Vec<Registered>>,
    pub dir: PathBuf,
    pub target: Target,
    pub policy: Policy,
    pub app: AppMeta,
    pub request: Request,
    pub log_budget: u64,
}

impl Job {
    pub fn new(
        sources: Sources,
        modules: Arc<Vec<Registered>>,
        dir: PathBuf,
        target: Target,
        app: AppMeta,
        request: Request,
    ) -> Self {
        Self {
            sources,
            modules,
            dir,
            target,
            policy: Policy::default(),
            app,
            request,
            log_budget: LOG_BUDGET,
        }
    }

    fn build(&self, path: &Path, budget: u64) -> io::Result<u64> {
        atomic_file(path, |file| {
            write_bundle(&self.sources, &self.modules, &mut *file, budget)
        })?;
        Ok(fs::metadata(path)?.len())
    }

    fn package(&self, path: &Path) -> Result<u64, Text> {
        let max = self.target.max_bytes;
        let mut size = self
            .build(path, self.log_budget)
            .map_err(|e| text!("diagnostics.upload.buildFailed", error = e))?;
        if size > max {
            let logs: u64 = log_files(&self.sources.log_dir)
                .iter()
                .map(|f| f.bytes)
                .sum();
            let budget = (self.log_budget.min(logs) as f64 * max as f64 / size as f64 * 0.8) as u64;
            tracing::info!(size, max, budget, "诊断包超过回传上限，缩减日志后重新生成");
            size = self
                .build(path, budget)
                .map_err(|e| text!("diagnostics.upload.buildFailed", error = e))?;
        }
        if size > max {
            return Err(text!(
                "diagnostics.upload.tooLarge",
                size = megabytes(size),
                max = megabytes(max)
            ));
        }
        Ok(size)
    }

    pub fn deliver(self, monitor: Arc<dyn Monitor>) -> Result<Text, Text> {
        let outbox = self.dir.join("outbox");
        fs::create_dir_all(&outbox)
            .map_err(|e| text!("diagnostics.upload.outboxFailed", error = e))?;
        let upload_id = uuid::Uuid::new_v4().to_string();
        let file_name = format!(
            "diagnostics-{}-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S"),
            &upload_id[..8]
        );
        let path = outbox.join(&file_name);
        monitor.step(None, text!("diagnostics.upload.preparing"));
        let kept = |reason: Text| {
            prune(&outbox, KEEP_FAILED);
            tracing::warn!(%reason, path = %path.display(), "诊断包未发送，已保留在本机");
            text!(
                "diagnostics.upload.kept",
                reason = reason,
                path = path.display().to_string()
            )
        };
        let discard = || {
            let _ = fs::remove_file(&path);
        };
        let size = match self.package(&path) {
            Ok(size) => size,
            Err(reason) if path.exists() => return Err(kept(reason)),
            Err(reason) => return Err(reason),
        };
        if monitor.cancelled() {
            discard();
            return Err(SendError::Cancelled.text());
        }
        let install_id = install_id(&self.dir).map_err(|e| {
            discard();
            text!("diagnostics.upload.installIdFailed", error = e)
        })?;
        let digest =
            sha256(&path).map_err(|e| kept(text!("diagnostics.upload.readFailed", error = e)))?;
        let metadata = serde_json::to_vec(&Metadata {
            format: "ly-desktop-diagnostics-upload",
            version: 1,
            upload_id: &upload_id,
            install_id: &install_id,
            product: &self.target.product,
            trigger: self.request.trigger,
            app: &self.app,
            description: &self.request.description,
            contact: &self.request.contact,
            previous_run: self.request.previous_run.as_ref(),
            bundle: BundleMeta {
                file_name: &file_name,
                bytes: size,
                sha256: digest,
            },
            created_at: chrono::Local::now().to_rfc3339(),
        })
        .map_err(|e| Text::Raw(e.to_string()))?;
        tracing::info!(upload = %upload_id, bytes = size, "开始发送诊断包");
        match send(
            &self.target,
            &self.policy,
            &upload_id,
            &metadata,
            &path,
            monitor,
        ) {
            Ok(accepted) => {
                discard();
                tracing::info!(upload = %upload_id, receipt = ?accepted.receipt, attempts = accepted.attempts, "诊断包已发送");
                Ok(match accepted.receipt {
                    Some(receipt) => text!("diagnostics.upload.sentWithReceipt", receipt = receipt),
                    None => text!("diagnostics.upload.sent"),
                })
            }
            Err(SendError::Cancelled) => {
                discard();
                Err(SendError::Cancelled.text())
            }
            Err(error) => Err(kept(error.text())),
        }
    }
}
