use serde::Serialize;
use std::{io, iter, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR},
    System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND, RRF_RT_ANY, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    },
};

/// 由开机自启动拉起时附加的启动参数。
pub const FLAG: &str = "--autostart";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// 自启动项的存取。`Run` 下的命令行决定登录时启动什么；任务管理器与系统设置中的“启动应用”
/// 开关记在 `StartupApproved\Run` 的同名二进制值里，首字节为奇数表示已禁用。
pub trait Store {
    fn command(&self, name: &str) -> io::Result<Option<String>>;
    fn set_command(&self, name: &str, command: &str) -> io::Result<()>;
    fn remove_command(&self, name: &str) -> io::Result<()>;
    fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    fn remove_approval(&self, name: &str) -> io::Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Absent,
    Enabled { current: bool },
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Notice {
    EnabledElsewhere,
    RemovedElsewhere,
    DisabledBySystem,
}

pub struct Autostart<S> {
    store: S,
    name: String,
    command: String,
}

/// 自启动项名称。正式版与 Tauri NSIS 卸载程序清理的名称（产品名）一致，卸载时随之删除；
/// 调试版另起名称，不会覆盖同一台机器上正式版的启动项。
pub fn entry_name(product: &str, debug: bool) -> String {
    if debug {
        format!("{product} (development)")
    } else {
        product.to_owned()
    }
}

pub fn command_line(exe: &Path) -> String {
    format!("\"{}\" {FLAG}", exe.display())
}

pub fn launched(args: &[String]) -> bool {
    args.iter().any(|arg| arg == FLAG)
}

impl<S: Store> Autostart<S> {
    pub fn new(store: S, name: String, exe: &Path) -> Self {
        Self {
            store,
            name,
            command: command_line(exe),
        }
    }

    pub fn found(&self) -> io::Result<Found> {
        let Some(command) = self.store.command(&self.name)? else {
            return Ok(Found::Absent);
        };
        let disabled = self
            .store
            .approval(&self.name)?
            .and_then(|bytes| bytes.first().copied())
            .is_some_and(|flag| flag & 1 == 1);
        Ok(if disabled {
            Found::Disabled
        } else {
            Found::Enabled {
                current: command.trim().eq_ignore_ascii_case(&self.command),
            }
        })
    }

    /// 用户在应用中开启时，同时清除系统中“已禁用”的标记，否则写入的启动项不会生效。
    pub fn set(&self, enabled: bool) -> io::Result<()> {
        if enabled {
            self.store.set_command(&self.name, &self.command)?;
        } else {
            self.store.remove_command(&self.name)?;
        }
        self.store.remove_approval(&self.name)
    }

    /// 以系统中的实际状态为准，返回实际是否启用，以及与应用设置 `wanted` 不一致时的提示。
    /// 启用中的启动项指向其他位置（安装目录变化）时改写为当前程序。
    pub fn reconcile(&self, wanted: bool) -> io::Result<(bool, Option<Notice>)> {
        Ok(match self.found()? {
            Found::Absent => (false, wanted.then_some(Notice::RemovedElsewhere)),
            Found::Disabled => (false, wanted.then_some(Notice::DisabledBySystem)),
            Found::Enabled { current } => {
                if !current {
                    tracing::info!(command = %self.command, "开机自启动项指向其他位置，改为当前程序");
                    self.store.set_command(&self.name, &self.command)?;
                }
                (true, (!wanted).then_some(Notice::EnabledElsewhere))
            }
        })
    }
}

/// 当前用户注册表中的自启动项。
pub struct Registry {
    run: String,
    approved: String,
}

impl Registry {
    pub fn user() -> Self {
        Self {
            run: RUN.into(),
            approved: APPROVED.into(),
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(iter::once(0)).collect()
}

fn os(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn read(key: &str, name: &str, flags: u32) -> io::Result<Option<Vec<u8>>> {
    let (key, name) = (wide(key), wide(name));
    let mut size = 0u32;
    let mut data: Vec<u8> = Vec::new();
    loop {
        let buffer = if data.is_empty() {
            ptr::null_mut()
        } else {
            data.as_mut_ptr().cast()
        };
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                ptr::null_mut(),
                buffer,
                &mut size,
            )
        };
        match code {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_SUCCESS if !data.is_empty() || size == 0 => {
                data.truncate(size as usize);
                return Ok(Some(data));
            }
            ERROR_SUCCESS | ERROR_MORE_DATA => data.resize(size as usize, 0),
            code => return Err(os(code)),
        }
    }
}

fn remove(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        code => Err(os(code)),
    }
}

impl Store for Registry {
    fn command(&self, name: &str) -> io::Result<Option<String>> {
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        Ok(read(&self.run, name, flags)?.map(|bytes| {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .take_while(|unit| *unit != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }))
    }

    fn set_command(&self, name: &str, command: &str) -> io::Result<()> {
        let (key, name, value) = (wide(&self.run), wide(name), wide(command));
        let code = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(os(code))
        }
    }

    fn remove_command(&self, name: &str) -> io::Result<()> {
        remove(&self.run, name)
    }

    fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        read(&self.approved, name, RRF_RT_ANY)
    }

    fn remove_approval(&self, name: &str) -> io::Result<()> {
        remove(&self.approved, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::HashMap, path::PathBuf};
    use windows_sys::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    #[derive(Default)]
    struct Memory {
        run: RefCell<HashMap<String, String>>,
        approved: RefCell<HashMap<String, Vec<u8>>>,
    }

    impl Store for &Memory {
        fn command(&self, name: &str) -> io::Result<Option<String>> {
            Ok(self.run.borrow().get(name).cloned())
        }
        fn set_command(&self, name: &str, command: &str) -> io::Result<()> {
            self.run.borrow_mut().insert(name.into(), command.into());
            Ok(())
        }
        fn remove_command(&self, name: &str) -> io::Result<()> {
            self.run.borrow_mut().remove(name);
            Ok(())
        }
        fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            Ok(self.approved.borrow().get(name).cloned())
        }
        fn remove_approval(&self, name: &str) -> io::Result<()> {
            self.approved.borrow_mut().remove(name);
            Ok(())
        }
    }

    const NAME: &str = "Ly Desktop";

    fn exe() -> PathBuf {
        PathBuf::from(r"C:\Users\a\AppData\Local\Ly Desktop\ly-desktop.exe")
    }

    fn entry(memory: &Memory) -> Autostart<&Memory> {
        Autostart::new(memory, NAME.into(), &exe())
    }

    const DISABLED: [u8; 12] = [3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
    const ENABLED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn entry_names_keep_debug_builds_apart_and_match_the_uninstaller() {
        assert_eq!(entry_name("Ly Desktop", false), "Ly Desktop");
        assert_eq!(entry_name("Ly Desktop", true), "Ly Desktop (development)");
        assert!(launched(&["--autostart".into()]));
        assert!(!launched(&[r"D:\a.lyproj".into()]));
    }

    #[test]
    fn enabling_writes_a_quoted_command_with_the_flag_and_disabling_removes_it() {
        let memory = Memory::default();
        let autostart = entry(&memory);
        assert_eq!(autostart.found().unwrap(), Found::Absent);
        autostart.set(true).unwrap();
        assert_eq!(
            memory.run.borrow()[NAME],
            r#""C:\Users\a\AppData\Local\Ly Desktop\ly-desktop.exe" --autostart"#
        );
        assert_eq!(autostart.found().unwrap(), Found::Enabled { current: true });
        autostart.set(false).unwrap();
        assert_eq!(autostart.found().unwrap(), Found::Absent);
        autostart.set(false).unwrap();
    }

    #[test]
    fn the_system_startup_switch_is_respected_and_cleared_on_explicit_enable() {
        let memory = Memory::default();
        let autostart = entry(&memory);
        autostart.set(true).unwrap();
        memory
            .approved
            .borrow_mut()
            .insert(NAME.into(), ENABLED.into());
        assert_eq!(autostart.found().unwrap(), Found::Enabled { current: true });
        memory
            .approved
            .borrow_mut()
            .insert(NAME.into(), DISABLED.into());
        assert_eq!(autostart.found().unwrap(), Found::Disabled);
        autostart.set(true).unwrap();
        assert!(memory.approved.borrow().is_empty());
        assert_eq!(autostart.found().unwrap(), Found::Enabled { current: true });
    }

    #[test]
    fn reconcile_reports_the_actual_state_when_it_differs_from_the_setting() {
        let memory = Memory::default();
        let autostart = entry(&memory);
        assert_eq!(autostart.reconcile(false).unwrap(), (false, None));
        assert_eq!(
            autostart.reconcile(true).unwrap(),
            (false, Some(Notice::RemovedElsewhere))
        );
        autostart.set(true).unwrap();
        assert_eq!(autostart.reconcile(true).unwrap(), (true, None));
        assert_eq!(
            autostart.reconcile(false).unwrap(),
            (true, Some(Notice::EnabledElsewhere))
        );
        memory
            .approved
            .borrow_mut()
            .insert(NAME.into(), DISABLED.into());
        assert_eq!(
            autostart.reconcile(true).unwrap(),
            (false, Some(Notice::DisabledBySystem))
        );
        assert_eq!(autostart.reconcile(false).unwrap(), (false, None));
    }

    #[test]
    fn an_entry_left_by_a_moved_installation_is_pointed_at_the_current_program() {
        let memory = Memory::default();
        memory.run.borrow_mut().insert(
            NAME.into(),
            r#""D:\旧目录\ly-desktop.exe" --autostart"#.into(),
        );
        let autostart = entry(&memory);
        assert_eq!(
            autostart.found().unwrap(),
            Found::Enabled { current: false }
        );
        assert_eq!(autostart.reconcile(true).unwrap(), (true, None));
        assert_eq!(memory.run.borrow()[NAME], command_line(&exe()));
        memory.run.borrow_mut().insert(
            NAME.into(),
            command_line(&exe())
                .to_uppercase()
                .replace("--AUTOSTART", "--autostart"),
        );
        assert_eq!(
            autostart.found().unwrap(),
            Found::Enabled { current: true },
            "路径不区分大小写"
        );
    }

    struct Scratch(String);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let key = wide(&self.0);
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        }
    }

    #[test]
    fn the_registry_store_reads_writes_and_removes_values() {
        let scratch = Scratch(format!(
            r"Software\ly-desktop-template-test-{}",
            uuid::Uuid::new_v4()
        ));
        let store = Registry {
            run: format!(r"{}\Run", scratch.0),
            approved: format!(r"{}\StartupApproved\Run", scratch.0),
        };
        let name = "Ly Desktop 测试";
        assert_eq!(store.command(name).unwrap(), None);
        assert_eq!(store.approval(name).unwrap(), None);
        store.remove_command(name).unwrap();
        store.remove_approval(name).unwrap();

        let command = r#""C:\程序 目录\ly-desktop.exe" --autostart"#;
        store.set_command(name, command).unwrap();
        assert_eq!(store.command(name).unwrap().as_deref(), Some(command));

        let (key, value) = (wide(&store.approved), wide(name));
        let code = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_BINARY,
                DISABLED.as_ptr().cast(),
                DISABLED.len() as u32,
            )
        };
        assert_eq!(code, ERROR_SUCCESS);
        assert_eq!(store.approval(name).unwrap(), Some(DISABLED.to_vec()));
        let autostart = Autostart::new(
            Registry {
                run: store.run.clone(),
                approved: store.approved.clone(),
            },
            name.into(),
            Path::new(r"C:\程序 目录\ly-desktop.exe"),
        );
        assert_eq!(autostart.found().unwrap(), Found::Disabled);
        autostart.set(true).unwrap();
        assert_eq!(store.approval(name).unwrap(), None);
        assert_eq!(autostart.found().unwrap(), Found::Enabled { current: true });
        autostart.set(false).unwrap();
        assert_eq!(store.command(name).unwrap(), None);
    }
}
