use super::*;
use crate::diagnostics::{
    Registry,
    session::{Ending, PreviousRun},
};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tempfile::{TempDir, tempdir};
use zip::ZipArchive;

enum Reply {
    Status(u16, &'static str),
    Hang(Duration),
}

struct Captured {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Captured {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn parts(&self) -> Vec<(String, Vec<u8>)> {
        let boundary = self
            .header("content-type")
            .and_then(|t| t.split("boundary=").nth(1))
            .unwrap();
        let delimiter = format!("--{boundary}");
        let mut parts = Vec::new();
        let body = &self.body;
        let find = |from: usize, needle: &[u8]| {
            body[from..]
                .windows(needle.len())
                .position(|w| w == needle)
                .map(|p| p + from)
        };
        let mut at = find(0, delimiter.as_bytes()).unwrap() + delimiter.len();
        while &body[at..at + 2] == b"\r\n" {
            let head_end = find(at, b"\r\n\r\n").unwrap();
            let head = String::from_utf8(body[at + 2..head_end].to_vec()).unwrap();
            let next = find(head_end, format!("\r\n{delimiter}").as_bytes()).unwrap();
            parts.push((head, body[head_end + 4..next].to_vec()));
            at = next + 2 + delimiter.len();
        }
        assert_eq!(&body[at..], b"--\r\n");
        parts
    }

    fn part(&self, name: &str) -> Vec<u8> {
        self.parts()
            .into_iter()
            .find(|(head, _)| head.contains(&format!("name=\"{name}\"")))
            .map(|(_, bytes)| bytes)
            .unwrap()
    }

    fn metadata(&self) -> Value {
        serde_json::from_slice(&self.part("metadata")).unwrap()
    }
}

struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Captured>>>,
}

impl Server {
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/diagnostics", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<Captured>>> = Arc::default();
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let recorded = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let recorded = recorded.clone();
                let replies = replies.clone();
                thread::spawn(move || respond(stream, &recorded, &replies));
            }
        });
        Self { url, requests }
    }

    fn requests(&self) -> std::sync::MutexGuard<'_, Vec<Captured>> {
        self.requests.lock().unwrap()
    }
}

fn respond(stream: TcpStream, recorded: &Mutex<Vec<Captured>>, replies: &Mutex<VecDeque<Reply>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    let length: usize = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .map(|(_, v)| v.parse().unwrap())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    recorded.lock().unwrap().push(Captured { headers, body });
    let reply = replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or(Reply::Status(200, "{}"));
    let mut stream = stream;
    match reply {
        Reply::Status(code, body) => {
            let _ = write!(
                stream,
                "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
        Reply::Hang(duration) => thread::sleep(duration),
    }
}

#[derive(Default)]
struct Probe {
    cancel: AtomicBool,
    cancel_at_step: Option<usize>,
    steps: Mutex<Vec<(Option<f64>, Text)>>,
}

impl Monitor for Probe {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn step(&self, ratio: Option<f64>, text: Text) {
        let mut steps = self.steps.lock().unwrap();
        steps.push((ratio, text));
        if self.cancel_at_step.is_some_and(|n| steps.len() >= n) {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }
}

fn config(endpoint: &str) -> Config {
    Config {
        enabled: true,
        endpoint: endpoint.into(),
        product: "demo-line".into(),
        headers: BTreeMap::from([("X-Api-Key".into(), "product-key".into())]),
        max_bytes: DEFAULT_MAX_BYTES,
    }
}

fn fast() -> Policy {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    Policy {
        attempts: 3,
        backoff: Duration::from_millis(10),
        max_wait: Duration::from_millis(50),
        connect_timeout: Duration::from_secs(1),
        base_timeout: Duration::from_secs(2),
        min_rate: u64::MAX,
    }
}

fn workspace() -> TempDir {
    let data = tempdir().unwrap();
    let logs = data.path().join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join(crate::logging::CURRENT),
        "程序启动\n程序崩溃（panic）\n",
    )
    .unwrap();
    data
}

fn job(data: &Path, endpoint: &str, request: Request) -> Job {
    let mut job = Job::new(
        Sources {
            app: json!({ "name": "测试应用", "version": "1.2.3" }),
            data_dir: data.to_path_buf(),
            log_dir: data.join("logs"),
            license: Value::Null,
            services: json!({}),
            current_project: None,
        },
        Registry::default().build().unwrap().0,
        data.join("diagnostics"),
        config(endpoint).ready().unwrap(),
        AppMeta {
            name: "测试应用".into(),
            version: "1.2.3".into(),
            commit: "abc1234".into(),
            built_at: "2026-12-01T00:00:00+08:00".into(),
        },
        request,
    );
    job.policy = fast();
    job
}

fn manual() -> Request {
    Request {
        trigger: Trigger::Manual,
        description: "点击导出后界面卡住".into(),
        contact: "张工 138-0000-0000".into(),
        previous_run: None,
    }
}

fn outbox(data: &Path) -> Vec<PathBuf> {
    fs::read_dir(data.join("diagnostics").join("outbox"))
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn zip_entries(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().unwrap().into_owned(), content)
        })
        .collect()
}

#[test]
fn configuration_is_validated_and_disabled_means_unavailable() {
    let disabled = Config {
        enabled: false,
        ..config("")
    };
    assert!(disabled.target().unwrap().is_none());
    assert!(
        disabled
            .ready()
            .unwrap_err()
            .to_string()
            .contains("未配置诊断回传")
    );

    let bundled = Config::bundled().unwrap();
    assert!(!bundled.enabled, "模板默认不启用诊断回传");
    assert!(bundled.target().unwrap().is_none());

    let target = config("https://support.example.com/v1/diagnostics")
        .ready()
        .unwrap();
    assert_eq!(target.headers["x-api-key"], "product-key");
    assert_eq!(target.product, "demo-line");
    assert!(config("http://127.0.0.1:9/upload").ready().is_ok());
    assert!(config("http://localhost:9/upload").ready().is_ok());

    for (endpoint, problem) in [
        ("", "地址无效"),
        ("http://support.example.com/upload", "HTTPS"),
        ("ftp://support.example.com/upload", "HTTPS"),
        (
            "https://user:pass@support.example.com/upload",
            "用户名或密码",
        ),
    ] {
        let error = config(endpoint).ready().unwrap_err();
        assert!(error.to_string().contains(problem), "{endpoint}：{error}");
    }
    for name in ["Content-Type", "Idempotency-Key", "Host"] {
        let mut reserved = config("https://support.example.com");
        reserved.headers.insert(name.into(), "x".into());
        assert!(
            reserved
                .ready()
                .unwrap_err()
                .to_string()
                .contains("不能在配置中指定")
        );
    }
    let mut bad_product = config("https://support.example.com");
    bad_product.product = "产线 A".into();
    assert!(bad_product.ready().is_err());
    let mut tiny = config("https://support.example.com");
    tiny.max_bytes = 1024;
    assert!(tiny.ready().unwrap_err().to_string().contains("maxBytes"));
    assert!(
        serde_json::from_str::<Config>(r#"{"enabled":true,"endpoint":"https://a","extra":1}"#)
            .is_err()
    );
}

#[test]
fn request_text_is_trimmed_and_limited() {
    let request = Request {
        description: "  描述  ".into(),
        contact: " 电话 ".into(),
        ..manual()
    }
    .checked()
    .unwrap();
    assert_eq!(
        (request.description.as_str(), request.contact.as_str()),
        ("描述", "电话")
    );
    assert!(
        Request {
            description: "长".repeat(DESCRIPTION_LIMIT + 1),
            ..manual()
        }
        .checked()
        .is_err()
    );
    assert!(
        Request {
            contact: "长".repeat(CONTACT_LIMIT + 1),
            ..manual()
        }
        .checked()
        .is_err()
    );
}

#[test]
fn bundle_and_metadata_are_posted_as_multipart_and_receipt_is_returned() {
    let server = Server::start(vec![Reply::Status(201, r#"{"receipt":"R-20261211-42"}"#)]);
    let data = workspace();
    let request = Request {
        previous_run: Some(PreviousRun {
            ending: Ending::Abnormal,
            started_at: "2026-12-10T08:00:00+08:00".into(),
            version: "1.2.2".into(),
        }),
        ..manual()
    };
    let probe = Arc::new(Probe::default());
    let message = job(data.path(), &server.url, request)
        .deliver(probe.clone())
        .unwrap();
    assert_eq!(
        message.to_string(),
        "诊断包已发送给技术支持，回执编号：R-20261211-42"
    );
    assert!(outbox(data.path()).is_empty(), "发送成功后删除本地暂存包");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.header("x-api-key"), Some("product-key"));
    assert_eq!(request.header("user-agent"), Some(AGENT));
    assert!(
        request
            .header("content-type")
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    let metadata = request.metadata();
    assert_eq!(
        request.header("idempotency-key"),
        metadata["uploadId"].as_str()
    );
    let install = fs::read_to_string(data.path().join("diagnostics").join("install-id")).unwrap();
    assert_eq!(metadata["installId"], install.as_str());
    assert_eq!(metadata["format"], "ly-desktop-diagnostics-upload");
    assert_eq!(metadata["product"], "demo-line");
    assert_eq!(metadata["trigger"], "manual");
    assert_eq!(metadata["description"], "点击导出后界面卡住");
    assert_eq!(metadata["contact"], "张工 138-0000-0000");
    assert_eq!(
        metadata["app"],
        json!({
            "name": "测试应用",
            "version": "1.2.3",
            "commit": "abc1234",
            "builtAt": "2026-12-01T00:00:00+08:00",
        })
    );
    assert_eq!(metadata["previousRun"]["ending"], "abnormal");
    assert_eq!(metadata["previousRun"]["version"], "1.2.2");

    let bundle = request.part("bundle");
    assert_eq!(metadata["bundle"]["bytes"], bundle.len() as u64);
    let digest: String = Sha256::digest(&bundle)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(metadata["bundle"]["sha256"], digest);
    let entries = zip_entries(&bundle);
    for name in [
        "manifest.json",
        "app.json",
        "projects.json",
        "services.json",
    ] {
        assert!(entries.contains_key(name), "缺少 {name}");
    }
    let log = &entries[&format!("logs/{}", crate::logging::CURRENT)];
    assert!(String::from_utf8_lossy(log).contains("程序崩溃（panic）"));
    assert!(!entries.keys().any(|name| name.contains("install-id")));

    let steps = probe.steps.lock().unwrap();
    assert_eq!(steps.first().unwrap().1.to_string(), "正在生成诊断包");
    assert_eq!(steps.last().unwrap().0, Some(1.0));
}

#[test]
fn server_errors_are_retried_with_backoff_and_the_same_idempotency_key() {
    let server = Server::start(vec![
        Reply::Status(503, r#"{"message":"维护中"}"#),
        Reply::Status(500, "oops"),
        Reply::Status(200, "accepted"),
    ]);
    let data = workspace();
    let probe = Arc::new(Probe::default());
    let message = job(data.path(), &server.url, manual())
        .deliver(probe.clone())
        .unwrap();
    assert_eq!(message.to_string(), "诊断包已发送给技术支持");
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    let keys: Vec<_> = requests
        .iter()
        .map(|r| r.header("idempotency-key").unwrap().to_owned())
        .collect();
    assert!(keys.iter().all(|k| *k == keys[0]));
    assert_eq!(requests[0].part("bundle"), requests[2].part("bundle"));
    let steps = probe.steps.lock().unwrap();
    assert!(steps.iter().any(|(_, text)| {
        text.to_string()
            .starts_with("第 1 次发送失败（服务暂时无法处理（HTTP 503）：维护中）")
    }));
    assert!(
        steps
            .iter()
            .any(|(_, text)| text.to_string().starts_with("第 2 次发送失败"))
    );
}

#[test]
fn client_errors_are_not_retried() {
    let server = Server::start(vec![Reply::Status(413, r#"{"message":"文件过大"}"#)]);
    let data = workspace();
    let file = data.path().join("bundle.zip");
    fs::write(&file, b"PK").unwrap();
    let target = config(&server.url).ready().unwrap();
    let result = send(
        &target,
        &fast(),
        "upload-1",
        b"{}",
        &file,
        Arc::new(Probe::default()),
    );
    assert_eq!(
        result,
        Err(SendError::Rejected {
            status: 413,
            message: Some("文件过大".into())
        })
    );
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn stalled_requests_time_out_and_are_retried_a_limited_number_of_times() {
    let server = Server::start(vec![
        Reply::Hang(Duration::from_secs(3)),
        Reply::Hang(Duration::from_secs(3)),
        Reply::Hang(Duration::from_secs(3)),
    ]);
    let data = workspace();
    let file = data.path().join("bundle.zip");
    fs::write(&file, b"PK").unwrap();
    let policy = Policy {
        attempts: 2,
        base_timeout: Duration::from_millis(300),
        ..fast()
    };
    let started = Instant::now();
    let result = send(
        &config(&server.url).ready().unwrap(),
        &policy,
        "upload-2",
        b"{}",
        &file,
        Arc::new(Probe::default()),
    );
    assert_eq!(
        result,
        Err(SendError::Failed {
            attempts: 2,
            reason: text!("diagnostics.upload.timeout")
        })
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn failed_uploads_keep_the_package_and_only_the_latest_few_are_retained() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/diagnostics", closed.local_addr().unwrap());
    drop(closed);
    let data = workspace();
    let mut kept = Vec::new();
    for _ in 0..KEEP_FAILED + 1 {
        let error = job(data.path(), &endpoint, manual())
            .deliver(Arc::new(Probe::default()))
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("诊断包发送失败（已尝试 3 次）："),
            "{error}"
        );
        let path = outbox(data.path())
            .into_iter()
            .find(|p| !kept.contains(p))
            .unwrap();
        assert!(error.contains(&path.display().to_string()));
        assert!(zip_entries(&fs::read(&path).unwrap()).contains_key("manifest.json"));
        kept.push(path);
        thread::sleep(Duration::from_millis(20));
    }
    let remaining = outbox(data.path());
    assert_eq!(remaining.len(), KEEP_FAILED);
    assert!(!remaining.contains(&kept[0]), "最早的失败包被清理");
}

#[test]
fn cancelling_discards_the_package_without_sending() {
    let server = Server::start(vec![]);
    let data = workspace();
    let probe = Arc::new(Probe {
        cancel_at_step: Some(1),
        ..Probe::default()
    });
    let error = job(data.path(), &server.url, manual())
        .deliver(probe)
        .unwrap_err();
    assert_eq!(error.to_string(), "已取消");
    assert!(outbox(data.path()).is_empty());
    assert!(server.requests().is_empty());
}

#[test]
fn oversized_bundles_are_rebuilt_with_fewer_logs() {
    let server = Server::start(vec![]);
    let data = workspace();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let noise: Vec<u8> = (0..3 * 1024 * 1024)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            b'!' + (seed % 90) as u8
        })
        .collect();
    fs::write(
        data.path().join("logs").join(crate::logging::CURRENT),
        &noise,
    )
    .unwrap();
    let mut job = job(data.path(), &server.url, manual());
    job.target.max_bytes = 1024 * 1024;
    job.deliver(Arc::new(Probe::default())).unwrap();
    let bundle = server.requests()[0].part("bundle");
    assert!(bundle.len() as u64 <= 1024 * 1024);
    let manifest: Value = serde_json::from_slice(&zip_entries(&bundle)["manifest.json"]).unwrap();
    assert!(manifest["logBudgetBytes"].as_u64().unwrap() < LOG_BUDGET);
    assert!(
        manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["truncatedFrom"] == 3 * 1024 * 1024)
    );
}

#[test]
fn install_id_is_random_stable_and_repaired_when_damaged() {
    let dir = tempdir().unwrap();
    let first = install_id(dir.path()).unwrap();
    assert_eq!(install_id(dir.path()).unwrap(), first);
    assert_eq!(uuid::Uuid::parse_str(&first).unwrap().get_version_num(), 4);
    fs::write(dir.path().join("install-id"), "not-an-id").unwrap();
    let repaired = install_id(dir.path()).unwrap();
    assert_ne!(repaired, first);
    assert_eq!(install_id(dir.path()).unwrap(), repaired);
    assert_ne!(install_id(tempdir().unwrap().path()).unwrap(), repaired);
}
