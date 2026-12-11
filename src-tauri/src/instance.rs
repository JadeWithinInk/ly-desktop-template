use crate::i18n::{Text, text};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    future::Future,
    io,
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::{Instant, sleep, timeout, timeout_at},
};
use windows_sys::Win32::{
    Foundation::ERROR_PIPE_BUSY,
    System::RemoteDesktop::ProcessIdToSessionId,
    UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
};

pub const FORWARD_TIMEOUT: Duration = Duration::from_secs(10);
const STARTING_GRACE: Duration = Duration::from_secs(1);
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MESSAGE: u64 = 64 * 1024;
const ACK: &[u8] = b"ok\n";
pub const DATA_DIR_VARIABLE: &str = "LY_DESKTOP_DATA_DIR";

pub fn data_dir(local_data: &Path) -> Result<PathBuf, Text> {
    resolve_data_dir(
        local_data,
        cfg!(debug_assertions),
        std::env::var_os(DATA_DIR_VARIABLE),
    )
}

fn resolve_data_dir(
    local_data: &Path,
    debug: bool,
    redirect: Option<OsString>,
) -> Result<PathBuf, Text> {
    if !debug {
        return Ok(local_data.join("production"));
    }
    let Some(dir) = redirect.filter(|dir| !dir.is_empty()).map(PathBuf::from) else {
        return Ok(local_data.join("development"));
    };
    let components = |path: &Path| -> Vec<String> {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    let rejected = if !dir.is_absolute() {
        Some(text!("instance.dataDirNotAbsolute"))
    } else if dir.components().any(|c| c == Component::ParentDir) {
        Some(text!("instance.dataDirParent"))
    } else if components(&dir).starts_with(&components(local_data)) {
        Some(text!("instance.dataDirInside"))
    } else {
        None
    };
    match rejected {
        Some(reason) => Err(text!(
            "instance.dataDirRejected",
            variable = DATA_DIR_VARIABLE,
            reason = reason,
            path = dir.display().to_string(),
        )),
        None => Ok(dir),
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Launch {
    pub args: Vec<String>,
    pub cwd: PathBuf,
}
impl Launch {
    pub fn current() -> Self {
        Self {
            args: std::env::args_os()
                .skip(1)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            cwd: std::env::current_dir().unwrap_or_default(),
        }
    }
}

pub struct Instance {
    root: PathBuf,
    _lease: File,
    pipe: String,
    server: Mutex<Option<io::Result<NamedPipeServer>>>,
}

pub enum Acquired {
    Primary(Instance),
    Forwarded,
}

pub fn pipe_name(identifier: &str, session: u32, root: &Path) -> String {
    let digest = Sha256::digest(root.to_string_lossy().to_lowercase().as_bytes());
    let key: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\{identifier}-{session}-{key}")
}

fn session() -> u32 {
    let mut id = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut id) };
    id
}

pub async fn acquire(
    identifier: &str,
    root: &Path,
    launch: &Launch,
    wait: Duration,
) -> Result<Acquired, Text> {
    let open = || -> io::Result<File> {
        fs::create_dir_all(root)?;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".instance.lock"))
    };
    let lease = open().map_err(Text::from)?;
    let pipe = pipe_name(identifier, session(), root);
    match lease.try_lock() {
        Ok(()) => {
            let server = ServerOptions::new().first_pipe_instance(true).create(&pipe);
            Ok(Acquired::Primary(Instance {
                root: root.to_path_buf(),
                _lease: lease,
                pipe,
                server: Mutex::new(Some(server)),
            }))
        }
        Err(e) => match forward(&pipe, launch, wait).await {
            Ok(()) => Ok(Acquired::Forwarded),
            Err(_) => Err(text!(
                "instance.locked",
                path = root.display().to_string(),
                error = e.to_string(),
            )),
        },
    }
}

async fn forward(pipe: &str, launch: &Launch, wait: Duration) -> io::Result<()> {
    let start = Instant::now();
    let mut message = serde_json::to_vec(launch)?;
    message.push(b'\n');
    let exchange = async {
        let mut client = loop {
            match ClientOptions::new().open(pipe) {
                Ok(client) => break client,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {}
                Err(e)
                    if e.kind() == io::ErrorKind::NotFound && start.elapsed() < STARTING_GRACE => {}
                Err(e) => return Err(e),
            }
            sleep(Duration::from_millis(50)).await;
        };
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        client.write_all(&message).await?;
        let mut reply = Vec::new();
        BufReader::new(client)
            .take(ACK.len() as u64)
            .read_until(b'\n', &mut reply)
            .await?;
        if reply == ACK {
            Ok(())
        } else {
            // i18n-exempt 转交失败只决定是否报告数据目录被占用，原因不显示
            Err(io::Error::other("已运行的实例没有确认"))
        }
    };
    timeout_at(start + wait, exchange).await?
}

impl Instance {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn listen(&self, app: &AppHandle) {
        let app = app.clone();
        if let Some(serving) = self.serve(move |launch| launched(app.clone(), launch)) {
            tauri::async_runtime::spawn(serving);
        }
    }

    fn serve<F, Fut>(&self, handle: F) -> Option<impl Future<Output = ()> + use<F, Fut>>
    where
        F: Fn(Launch) -> Fut,
        Fut: Future<Output = bool>,
    {
        let server = self
            .server
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        let mut server = match server {
            Ok(server) => server,
            Err(e) => {
                tracing::warn!(reason = %e, "无法接收重复启动的通知，重复启动时将提示数据目录被占用");
                return None;
            }
        };
        let pipe = self.pipe.clone();
        Some(async move {
            loop {
                let connected = server.connect().await;
                let next = match ServerOptions::new().create(&pipe) {
                    Ok(next) => next,
                    Err(e) => {
                        tracing::warn!(reason = %e, "无法继续接收重复启动的通知");
                        return;
                    }
                };
                let client = std::mem::replace(&mut server, next);
                let handled = match connected {
                    Ok(()) => respond(client, &handle).await,
                    Err(e) => Err(e),
                };
                if let Err(e) = handled {
                    tracing::warn!(reason = %e, "无法处理重复启动的通知");
                }
            }
        })
    }
}

async fn respond<F, Fut>(pipe: NamedPipeServer, handle: &F) -> io::Result<()>
where
    F: Fn(Launch) -> Fut,
    Fut: Future<Output = bool>,
{
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    timeout(
        READ_TIMEOUT,
        (&mut reader).take(MAX_MESSAGE).read_until(b'\n', &mut line),
    )
    .await??;
    let launch: Launch = serde_json::from_slice(&line)?;
    if handle(launch).await {
        reader.get_mut().write_all(ACK).await?;
    }
    Ok(())
}

/// 同一数据目录的再次启动由此处理；`launch.args` 是第二个进程的启动参数（不含程序路径）。
async fn launched(app: AppHandle, launch: Launch) -> bool {
    tracing::info!(args = ?launch.args, cwd = %launch.cwd.display(), "收到重复启动，切换到已打开的窗口");
    crate::projects::receive_packages(&app, &launch.args, &launch.cwd);
    if let Err(e) = crate::windowing::reopen_main(&app) {
        tracing::warn!(reason = %e, "无法重新打开主窗口");
    }
    let (done, activated) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        let _ = done.send(activate(&handle));
    });
    if let Err(e) = queued {
        tracing::warn!(reason = %e, "无法切换到已打开的窗口");
        return false;
    }
    let activated = matches!(timeout(ACTIVATE_TIMEOUT, activated).await, Ok(Ok(true)));
    // 在主窗口切到前台之后处理，链接打开的辅助窗口留在最前
    crate::links::receive(&app, &launch.args);
    activated
}

fn activate(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(crate::window_state::MAIN) else {
        return false;
    };
    let result = window
        .unminimize()
        .and_then(|_| window.show())
        .and_then(|_| window.set_focus());
    if let Err(e) = &result {
        tracing::warn!(reason = %e, "无法切换到已打开的窗口");
    }
    result.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const ID: &str = "com.example.instance-test";

    fn launch(args: &[&str]) -> Launch {
        Launch {
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from(r"C:\工作 目录"),
        }
    }

    async fn primary(root: &Path) -> Instance {
        match acquire(ID, root, &launch(&[]), FORWARD_TIMEOUT).await {
            Ok(Acquired::Primary(instance)) => instance,
            Ok(Acquired::Forwarded) => panic!("应成为首个实例"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn only_debug_builds_redirect_the_data_directory() {
        let local = Path::new(r"C:\Users\a\AppData\Local\com.example.app");
        let redirect = || Some(OsString::from(r"D:\临时\冒烟"));
        assert_eq!(
            resolve_data_dir(local, false, redirect()).unwrap(),
            local.join("production")
        );
        assert_eq!(
            resolve_data_dir(local, true, None).unwrap(),
            local.join("development")
        );
        assert_eq!(
            resolve_data_dir(local, true, Some(OsString::new())).unwrap(),
            local.join("development")
        );
        assert_eq!(
            resolve_data_dir(local, true, redirect()).unwrap(),
            PathBuf::from(r"D:\临时\冒烟")
        );
    }

    #[test]
    fn a_redirect_must_stay_outside_the_real_data_directories() {
        let local = Path::new(r"C:\Users\a\AppData\Local\com.example.app");
        for rejected in [
            r"smoke",
            r"C:\Users\a\AppData\Local\COM.EXAMPLE.APP\production",
            r"C:\Users\a\AppData\Local\com.example.app",
            r"C:\Temp\..\Users\a\AppData\Local\com.example.app\production",
        ] {
            let result = resolve_data_dir(local, true, Some(rejected.into()));
            assert!(
                matches!(&result, Err(e) if e.to_string().contains(DATA_DIR_VARIABLE)),
                "{rejected}: {result:?}"
            );
        }
        assert!(
            resolve_data_dir(
                local,
                true,
                Some(r"C:\Users\a\AppData\Local\com.example.app-smoke".into())
            )
            .is_ok()
        );
    }

    #[test]
    fn pipe_name_follows_data_directory_and_session() {
        let base = Path::new(r"C:\Users\a\AppData\Local\com.example.app");
        let development = pipe_name(ID, 1, &base.join("development"));
        let production = pipe_name(ID, 1, &base.join("production"));
        assert_ne!(development, production);
        assert_ne!(development, pipe_name(ID, 2, &base.join("development")));
        assert_eq!(development, pipe_name(ID, 1, &base.join("development")));
        assert!(development.starts_with(r"\\.\pipe\com.example.instance-test-1-"));
    }

    #[tokio::test]
    async fn second_launch_forwards_arguments_to_the_running_instance() {
        let dir = tempfile::tempdir().unwrap();
        let instance = primary(dir.path()).await;
        let received = Arc::new(Mutex::new(Vec::new()));
        let record = received.clone();
        tokio::spawn(
            instance
                .serve(move |launch| {
                    record.lock().unwrap().push(launch);
                    async { true }
                })
                .unwrap(),
        );
        let sent = launch(&[r"D:\项目\a|b.lyproj", "--flag", "第二行\n参数"]);
        for _ in 0..2 {
            let result = acquire(ID, dir.path(), &sent, FORWARD_TIMEOUT).await;
            assert!(matches!(result, Ok(Acquired::Forwarded)));
        }
        assert_eq!(*received.lock().unwrap(), vec![sent.clone(), sent]);
    }

    #[tokio::test]
    async fn development_and_production_directories_run_side_by_side() {
        let dir = tempfile::tempdir().unwrap();
        let _development = primary(&dir.path().join("development")).await;
        let _production = primary(&dir.path().join("production")).await;
    }

    #[tokio::test]
    async fn an_unresponsive_instance_still_reports_the_locked_directory() {
        let dir = tempfile::tempdir().unwrap();
        let _silent = primary(dir.path()).await;
        let wait = Duration::from_millis(300);
        let error = match acquire(ID, dir.path(), &launch(&[]), wait).await {
            Err(e) => e,
            Ok(_) => panic!("不应转交给未响应的实例"),
        };
        assert!(error.to_string().starts_with("无法独占数据目录"), "{error}");
    }

    #[tokio::test]
    async fn a_lock_without_a_listener_reports_the_locked_directory() {
        let dir = tempfile::tempdir().unwrap();
        let lease = File::create(dir.path().join(".instance.lock")).unwrap();
        lease.try_lock().unwrap();
        let wait = Duration::from_secs(5);
        let started = std::time::Instant::now();
        let result = acquire(ID, dir.path(), &launch(&[]), wait).await;
        assert!(matches!(result, Err(e) if e.to_string().starts_with("无法独占数据目录")));
        assert!(started.elapsed() < wait);
    }

    #[tokio::test]
    async fn a_failed_activation_is_not_acknowledged() {
        let dir = tempfile::tempdir().unwrap();
        let instance = primary(dir.path()).await;
        tokio::spawn(instance.serve(|_| async { false }).unwrap());
        let result = acquire(ID, dir.path(), &launch(&[]), Duration::from_secs(2)).await;
        assert!(matches!(result, Err(e) if e.to_string().starts_with("无法独占数据目录")));
    }
}
