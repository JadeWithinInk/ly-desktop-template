use crate::projects::atomic_file;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::Write,
    panic,
    path::{Path, PathBuf},
    sync::{
        Mutex, Once,
        atomic::{AtomicBool, Ordering},
    },
};

const FILE: &str = "session.json";
static PANICKED: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    started_at: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    ended_at: Option<String>,
    #[serde(default)]
    panicked: bool,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Ending {
    Abnormal,
    Panicked,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviousRun {
    pub ending: Ending,
    pub started_at: String,
    pub version: String,
}

pub struct Session {
    path: PathBuf,
    current: Record,
    pending: Mutex<Option<PreviousRun>>,
}

fn previous(path: &Path) -> Option<PreviousRun> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(reason = %e, "无法读取上次运行标记");
            return None;
        }
    };
    let record: Record = serde_json::from_slice(&bytes).unwrap_or_default();
    let ending = match (&record.ended_at, record.panicked) {
        (None, _) => Ending::Abnormal,
        (Some(_), true) => Ending::Panicked,
        (Some(_), false) => return None,
    };
    Some(PreviousRun {
        ending,
        started_at: record.started_at,
        version: record.version,
    })
}

fn write(path: &Path, record: &Record) -> io::Result<()> {
    // i18n-exempt 运行标记写入失败只记录在日志中
    fs::create_dir_all(path.parent().ok_or_else(|| io::Error::other("缺少目录"))?)?;
    atomic_file(path, |file| file.write_all(&serde_json::to_vec(record)?))
}

impl Session {
    pub fn begin(dir: &Path, version: &str) -> Self {
        let path = dir.join(FILE);
        let found = previous(&path);
        if let Some(run) = &found {
            tracing::warn!(ending = ?run.ending, started_at = %run.started_at, version = %run.version, "上次运行未正常结束");
        }
        let current = Record {
            pid: std::process::id(),
            started_at: chrono::Local::now().to_rfc3339(),
            version: version.into(),
            ended_at: None,
            panicked: false,
        };
        if let Err(e) = write(&path, &current) {
            tracing::warn!(reason = %e, "无法写入运行标记，下次启动无法判断本次是否异常退出");
        }
        Self {
            path,
            current,
            pending: Mutex::new(found),
        }
    }

    pub fn end(&self, panicked: bool) {
        let result = if panicked {
            let record = Record {
                ended_at: Some(chrono::Local::now().to_rfc3339()),
                panicked: true,
                pid: self.current.pid,
                started_at: self.current.started_at.clone(),
                version: self.current.version.clone(),
            };
            write(&self.path, &record)
        } else {
            match fs::remove_file(&self.path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        };
        if let Err(e) = result {
            tracing::warn!(reason = %e, "无法更新运行标记");
        }
    }

    pub fn resume(&self) {
        if let Err(e) = write(&self.path, &self.current) {
            tracing::warn!(reason = %e, "无法恢复运行标记");
        }
    }

    pub fn pending(&self) -> Option<PreviousRun> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn take_pending(&self) -> Option<PreviousRun> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

pub fn watch_panics() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            PANICKED.store(true, Ordering::SeqCst);
            previous(info);
        }));
    });
}

pub fn panicked() -> bool {
    PANICKED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_distinguishes_clean_abnormal_and_panicked_endings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("diagnostics");

        let first = Session::begin(&root, "1.0.0");
        assert_eq!(first.pending(), None);
        assert!(root.join(FILE).exists());
        first.end(false);
        assert!(!root.join(FILE).exists());

        let clean = Session::begin(&root, "1.0.0");
        assert_eq!(clean.pending(), None);
        clean.end(false);
        clean.resume();

        let crashed = Session::begin(&root, "1.1.0");
        let found = crashed.pending().unwrap();
        assert_eq!(found.ending, Ending::Abnormal);
        assert_eq!(found.version, "1.0.0");
        assert_eq!(found.started_at, clean.current.started_at);
        assert_eq!(crashed.take_pending(), Some(found));
        assert_eq!(crashed.pending(), None);

        crashed.end(true);
        let after_panic = Session::begin(&root, "1.1.0");
        let found = after_panic.pending().unwrap();
        assert_eq!(found.ending, Ending::Panicked);
        assert_eq!(found.version, "1.1.0");
        after_panic.end(false);

        assert_eq!(Session::begin(&root, "1.1.0").pending(), None);
    }

    #[test]
    fn unreadable_marker_counts_as_abnormal_exit() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "{").unwrap();
        let session = Session::begin(dir.path(), "1.0.0");
        assert_eq!(
            session.pending(),
            Some(PreviousRun {
                ending: Ending::Abnormal,
                started_at: String::new(),
                version: String::new(),
            })
        );
        session.end(false);
        assert!(!dir.path().join(FILE).exists());
    }
}
