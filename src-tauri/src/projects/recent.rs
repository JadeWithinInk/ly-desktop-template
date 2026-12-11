use super::{Project, Projects, Snapshot, atomic_file, unique_path};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "recent.json";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recent {
    version: u32,
    opened_at: BTreeMap<String, u64>,
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(super) fn load(root: &Path, known: &[Project]) -> BTreeMap<String, u64> {
    let path = root.join(FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return BTreeMap::new(),
        Err(err) => {
            tracing::warn!(%err, "无法读取最近打开记录，按无记录处理");
            return BTreeMap::new();
        }
    };
    match serde_json::from_slice::<Recent>(&bytes) {
        Ok(recent) if recent.version == VERSION => recent
            .opened_at
            .into_iter()
            .filter(|(id, _)| known.iter().any(|p| p.id == *id))
            .collect(),
        parsed => {
            // i18n-exempt 仅写入日志
            let reason = parsed.map_or_else(|e| e.to_string(), |r| format!("版本 {}", r.version));
            let backup = unique_path(root, ".damaged-recent-");
            match fs::rename(&path, &backup) {
                Ok(()) => {
                    tracing::warn!(%reason, backup=?backup, "已保留无法识别的最近打开记录，按无记录处理")
                }
                Err(err) => tracing::warn!(%reason, %err, "最近打开记录无法识别，按无记录处理"),
            }
            BTreeMap::new()
        }
    }
}

pub(super) fn save(root: &Path, opened_at: &BTreeMap<String, u64>) {
    let written = atomic_file(&root.join(FILE), |file| {
        serde_json::to_writer(
            &mut *file,
            &Recent {
                version: VERSION,
                opened_at: opened_at.clone(),
            },
        )?;
        file.write_all(b"\n")
    });
    if let Err(err) = written {
        tracing::warn!(%err, "无法保存最近打开记录");
    }
}

impl Projects {
    pub(super) fn record_opened(&self, state: &mut Snapshot, id: &str) {
        state.opened_at.insert(id.to_owned(), now());
        save(&self.0.root, &state.opened_at);
    }

    pub(super) fn forget_opened(&self, state: &mut Snapshot, id: &str) {
        if state.opened_at.remove(id).is_some() {
            save(&self.0.root, &state.opened_at);
        }
    }
}
