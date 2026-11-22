use super::{ABSENT, ERROR, Host, OK, bytes, support};
use katze_system2::host::storage::{SaveServices, SharedSource};
use katze_system2_ffi::host_types::{StoreMetadata, StoreOperation as Op, StoreRequest};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Storage {
    saves: support::Saves,
    sound_name: Option<String>,
}

impl Storage {
    pub(super) fn new(path: &str, sound_name: &[u16]) -> std::io::Result<Self> {
        fs::create_dir_all(path)?;
        let sound_name = String::from_utf16(sound_name)
            .ok()
            .filter(|name| is_filename(name));
        Ok(Self {
            saves: support::Saves {
                root: Path::new(path).canonicalize()?,
            },
            sound_name,
        })
    }

    pub(super) fn directory(&self) -> &Path {
        &self.saves.root
    }

    pub(super) fn sound_name(&self) -> Option<&str> {
        self.sound_name.as_deref()
    }

    fn save_path(&self, name: &[u8]) -> Option<PathBuf> {
        let name =
            encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(name)?;
        self.path(&name)
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        if !is_filename(name) {
            return None;
        }
        let path = self.saves.root.join(name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => Some(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(path),
            _ => None,
        }
    }

    pub(super) fn read_config(&self, name: &str) -> Vec<u8> {
        self.path(name)
            .and_then(|path| fs::read(path).ok())
            .unwrap_or_default()
    }

    pub(super) fn open(&self, name: &[u8]) -> Option<SharedSource> {
        self.save_path(name).and_then(support::open_file)
    }

    fn store(&mut self, request: &StoreRequest, out: &mut StoreMetadata) -> i32 {
        let operation = request.operation;
        let data = unsafe { bytes(request.data) };
        let config = match operation {
            n if n == Op::ConfigMain as u32 => Some("setup.xml"),
            n if n == Op::ConfigSound as u32 => self.sound_name(),
            n if n == Op::ConfigScript as u32 => Some("script-settings.dat"),
            _ => None,
        };
        if let Some(name) = config {
            return status(
                self.path(name)
                    .is_some_and(|path| fs::write(path, data).is_ok()),
            );
        }
        if operation < Op::SaveWrite as u32
            || operation > Op::SaveModifiedDate as u32
            || request.name.encoding != 1
        {
            return ABSENT;
        }
        let name = unsafe { bytes(request.name.bytes) };
        if self.save_path(name).is_none() {
            return ABSENT;
        }
        let task = request.task_id;
        let result = match operation {
            n if n == Op::SaveWrite as u32 => self.saves.write(task, name, data),
            n if n == Op::SavePreserveTime as u32 => {
                self.saves.write_preserving_time(task, name, data)
            }
            n if n == Op::SaveRemove as u32 => self.saves.remove(task, name),
            n if n == Op::SaveModifiedTime as u32 => {
                self.saves.modified_time(task, name).map(|value| {
                    value.is_some_and(|time| {
                        out.filetime = time;
                        true
                    })
                })
            }
            _ => self.saves.modified_date(task, name).map(|value| {
                value.is_some_and(|date| {
                    out.local_date = date;
                    true
                })
            }),
        };
        result.map_or(ERROR, status)
    }
}

fn status(ok: bool) -> i32 {
    if ok { OK } else { ABSENT }
}

fn is_filename(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

pub(super) unsafe extern "C" fn store(
    context: u64,
    request: *const StoreRequest,
    out: *mut StoreMetadata,
) -> i32 {
    let host = unsafe { &mut *(context as *mut Host) };
    host.storage.as_mut().map_or(ABSENT, |storage| {
        storage.store(unsafe { &*request }, unsafe { &mut *out })
    })
}
