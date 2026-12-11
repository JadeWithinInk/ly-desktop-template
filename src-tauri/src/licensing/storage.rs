use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

use crate::i18n::{Text, text};

pub struct Store {
    root: PathBuf,
    _lease: File,
}

impl Store {
    pub fn open_or_initialize(
        root: PathBuf,
        initialize: impl FnOnce(&Store) -> Result<(), Text>,
    ) -> Result<Self, Text> {
        fs::create_dir_all(&root).map_err(|_| text!("licensing.dirCreateFailed"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))
                .map_err(|_| text!("licensing.dirPermissionFailed"))?;
        }
        ensure_directory(&root)?;
        let lease = secure_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("instance.lock"))
            .map_err(|_| text!("licensing.lockOpenFailed"))?;
        lease
            .try_lock()
            .map_err(|_| text!("licensing.storageInUse"))?;
        let mut store = Self {
            root,
            _lease: lease,
        };
        let live = store.root.join("current");
        if present(&live)? {
            ensure_directory(&live)?;
            store.root = live;
            return Ok(store);
        }
        for file in ["identity.bin", "anchor.bin", "state.bin"] {
            if present(&store.root.join(file))? {
                return Ok(store);
            }
        }

        let staging = store.root.join(".initializing");
        if present(&staging)? {
            ensure_directory(&staging)?;
            fs::remove_dir_all(&staging).map_err(|_| text!("licensing.stagingCleanupFailed"))?;
        }
        fs::create_dir(&staging).map_err(|_| text!("licensing.stagingCreateFailed"))?;
        store.root = staging;
        initialize(&store)?;
        publish(&store.root, &live)?;
        store.root = live;
        Ok(store)
    }

    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T, Text> {
        let path = self.root.join(name);
        if fs::symlink_metadata(&path)
            .map_err(|_| text!("licensing.fileMissing"))?
            .file_type()
            .is_symlink()
        {
            return Err(text!("licensing.fileIsLink"));
        }
        let mut bytes = Vec::new();
        File::open(&path)
            .map_err(|_| text!("licensing.fileReadFailed"))?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| text!("licensing.fileReadFailed"))?;
        if bytes.len() > 1024 * 1024 {
            return Err(text!("licensing.fileTooLarge"));
        }
        let plain = Zeroizing::new(unprotect(&bytes)?);
        serde_json::from_slice(&plain).map_err(|_| text!("licensing.fileCorrupted"))
    }

    pub fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<(), Text> {
        let plain =
            Zeroizing::new(serde_json::to_vec(value).map_err(|_| text!("licensing.encodeFailed"))?);
        let bytes = protect(&plain)?;
        let pending = self
            .root
            .join(format!(".{}-{}.pending", name, uuid::Uuid::new_v4()));
        let target = self.root.join(name);
        let result = (|| {
            let mut file = secure_options()
                .write(true)
                .create_new(true)
                .open(&pending)
                .map_err(|_| text!("licensing.fileWriteFailed"))?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| text!("licensing.fileSaveFailed"))?;
            drop(file);
            replace(&pending, &target)?;
            #[cfg(unix)]
            File::open(&self.root)
                .and_then(|file| file.sync_all())
                .map_err(|_| text!("licensing.dirSyncFailed"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}

fn present(path: &Path) -> Result<bool, Text> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(text!("licensing.storageCheckFailed")),
    }
}

fn ensure_directory(path: &Path) -> Result<(), Text> {
    let meta = fs::symlink_metadata(path).map_err(|_| text!("licensing.dirCheckFailed"))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(text!("licensing.dirIsReparsePoint"));
        }
    }
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(text!("licensing.dirTypeInvalid"));
    }
    Ok(())
}

fn publish(source: &Path, target: &Path) -> Result<(), Text> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH;
        move_file(source, target, MOVEFILE_WRITE_THROUGH)
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, target).map_err(|_| text!("licensing.initCommitFailed"))?;
        File::open(
            target
                .parent()
                .ok_or_else(|| text!("licensing.dirParentMissing"))?,
        )
        .and_then(|dir| dir.sync_all())
        .map_err(|_| text!("licensing.dirSyncFailed"))
    }
}

fn secure_options() -> OpenOptions {
    let options = OpenOptions::new();
    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = options;
        options.mode(0o600);
        options
    };
    options
}

#[cfg(windows)]
fn replace(source: &Path, target: &Path) -> Result<(), Text> {
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    move_file(
        source,
        target,
        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
    )
}

#[cfg(windows)]
fn move_file(source: &Path, target: &Path, flags: u32) -> Result<(), Text> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), flags) } == 0 {
        Err(text!("licensing.replaceFailed"))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace(source: &Path, target: &Path) -> Result<(), Text> {
    fs::rename(source, target).map_err(|_| text!("licensing.replaceFailed"))
}

#[cfg(windows)]
fn crypt(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, Text> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let entropy = b"ly-desktop.license.v2.current-user";
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(text!("licensing.dpapiFailed"));
    }
    let result =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        if !encrypt {
            std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        }
        LocalFree(output.pbData.cast());
    }
    Ok(result)
}
#[cfg(windows)]
fn protect(bytes: &[u8]) -> Result<Vec<u8>, Text> {
    crypt(bytes, true)
}
#[cfg(windows)]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, Text> {
    crypt(bytes, false)
}

#[cfg(not(windows))]
fn protect(_bytes: &[u8]) -> Result<Vec<u8>, Text> {
    Err(text!("licensing.dpapiUnsupported"))
}
#[cfg(not(windows))]
fn unprotect(_bytes: &[u8]) -> Result<Vec<u8>, Text> {
    Err(text!("licensing.dpapiUnsupported"))
}
