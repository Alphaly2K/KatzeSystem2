use super::{ABSENT, ERROR, Host, OK, bytes, support};
use katze_system2::host::storage::{SaveServices, SharedSource};
use katze_system2_ffi::host_types::{StoreMetadata, StoreOperation as Op, StoreRequest};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(super) struct Storage {
    saves: support::Saves,
    sound_name: Option<String>,
    script_encoding: &'static encoding_rs::Encoding,
    files: BTreeMap<u64, File>,
    next_file: u64,
}

impl Storage {
    pub(super) fn new(
        path: &str,
        sound_name: &[u16],
        script_encoding: &'static encoding_rs::Encoding,
    ) -> std::io::Result<Self> {
        fs::create_dir_all(path)?;
        let sound_name = String::from_utf16(sound_name)
            .ok()
            .filter(|name| is_filename(name));
        Ok(Self {
            saves: support::Saves {
                root: Path::new(path).canonicalize()?,
            },
            sound_name,
            script_encoding,
            files: BTreeMap::new(),
            next_file: 0,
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
        regular_file_path(self.saves.root.join(name))
    }

    fn file_path(&self, encoding: u32, name: &[u8]) -> Option<PathBuf> {
        let name = match encoding {
            1 => self
                .script_encoding
                .decode_without_bom_handling_and_without_replacement(name)?,
            2 if name.len() % 2 == 0 => String::from_utf16(
                &name
                    .chunks_exact(2)
                    .map(|pair| u16::from_ne_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            )
            .ok()?
            .into(),
            _ => return None,
        };
        let name = if cfg!(windows) {
            name.replace('/', "\\")
        } else {
            name.replace('\\', "/")
        };
        let path = Path::new(&name);
        let root = &self.saves.root;
        let relative = if path.is_absolute() {
            path.strip_prefix(root).ok()?
        } else {
            path
        };
        for component in relative.components() {
            match component {
                Component::CurDir => (),
                Component::Normal(name) if is_filename(name.to_str()?) => (),
                _ => return None,
            }
        }
        let directory = root.join(relative.parent()?).canonicalize().ok()?;
        if !directory.starts_with(root) || !directory.is_dir() {
            return None;
        }
        regular_file_path(directory.join(relative.file_name()?))
    }

    pub(super) fn open_script_file(&self, encoding: u32, name: &[u8]) -> Option<SharedSource> {
        self.file_path(encoding, name).and_then(support::open_file)
    }

    fn store_file(&mut self, request: &StoreRequest, data: &[u8], out: &mut StoreMetadata) -> i32 {
        if request.operation == Op::FileClose as u32 {
            return status(self.files.remove(&request.file_token).is_some());
        }
        if request.operation == Op::FileWrite as u32 {
            let Some(file) = self.files.get_mut(&request.file_token) else {
                return ABSENT;
            };
            return match file.write(data) {
                Ok(written) => {
                    out.written = written;
                    OK
                }
                Err(_) => ERROR,
            };
        }
        let name = unsafe { bytes(request.name.bytes) };
        let Some(path) = self.file_path(request.name.encoding, name) else {
            return ABSENT;
        };
        if request.operation == Op::FileAppend as u32 {
            return status(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(data))
                    .is_ok(),
            );
        }
        let Some(next_file) = self.next_file.checked_add(1) else {
            return ERROR;
        };
        let Ok(file) = File::create(path) else {
            return ABSENT;
        };
        out.file_token = self.next_file;
        self.files.insert(self.next_file, file);
        self.next_file = next_file;
        OK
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
        if (Op::FileCreate as u32..=Op::FileClose as u32).contains(&operation) {
            return self.store_file(request, data, out);
        }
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

fn regular_file_path(path: PathBuf) -> Option<PathBuf> {
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => Some(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(path),
        _ => None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use katze_system2_ffi::host_types::{Bytes, Name};

    fn store(
        storage: &mut Storage,
        operation: Op,
        encoding: u32,
        name: &[u8],
        data: &[u8],
        file_token: u64,
    ) -> (i32, StoreMetadata) {
        let mut out = StoreMetadata::default();
        let result = storage.store(
            &StoreRequest {
                operation: operation as u32,
                task_id: 0,
                name: Name {
                    encoding,
                    bytes: Bytes::of(name),
                },
                data: Bytes::of(data),
                file_token,
            },
            &mut out,
        );
        (result, out)
    }

    #[test]
    fn script_writes_keep_independent_cursors_and_reopen_the_output() {
        let dir = tempfile::tempdir().unwrap();
        let mut storage =
            Storage::new(dir.path().to_str().unwrap(), &[], encoding_rs::GBK).unwrap();
        let name = encoding_rs::GBK.encode("记录.bin").0;
        let (first, a) = store(&mut storage, Op::FileCreate, 1, &name, b"", 0);
        let (second, b) = store(&mut storage, Op::FileCreate, 1, &name, b"", 0);
        assert_eq!((first, second), (OK, OK));
        assert_ne!(a.file_token, b.file_token);
        for (token, bytes) in [
            (a.file_token, b"base"),
            (b.file_token, b"head"),
            (a.file_token, b"tail"),
        ] {
            let (result, meta) = store(&mut storage, Op::FileWrite, 1, b"", bytes, token);
            assert_eq!((result, meta.written), (OK, bytes.len()));
        }
        for token in [a.file_token, b.file_token] {
            assert_eq!(store(&mut storage, Op::FileClose, 1, b"", b"", token).0, OK);
            assert_eq!(
                store(&mut storage, Op::FileWrite, 1, b"", b"!", token).0,
                ABSENT
            );
        }
        assert_eq!(
            store(&mut storage, Op::FileAppend, 1, &name, b"\r\n", 0).0,
            OK
        );
        let source = storage.open_script_file(1, &name).unwrap();
        assert_eq!(support::read_source(source).unwrap(), b"headtail\r\n");
    }

    #[test]
    fn script_file_paths_keep_unicode_and_reject_a_parent_escape() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("save");
        let mut storage =
            Storage::new(save.to_str().unwrap(), &[], encoding_rs::SHIFT_JIS).unwrap();
        fs::create_dir(storage.directory().join("snap")).unwrap();
        let path = storage.directory().join("snap").join("画面.bmp");
        let wide: Vec<_> = path
            .to_str()
            .unwrap()
            .encode_utf16()
            .flat_map(u16::to_ne_bytes)
            .collect();
        let (result, file) = store(&mut storage, Op::FileCreate, 2, &wide, b"", 0);
        assert_eq!(result, OK);
        assert_eq!(
            store(&mut storage, Op::FileClose, 1, b"", b"", file.file_token).0,
            OK
        );
        assert!(path.is_file());
        assert_eq!(
            store(&mut storage, Op::FileCreate, 1, b"..\\outside.txt", b"", 0).0,
            ABSENT
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), storage.directory().join("outside")).unwrap();
            assert_eq!(
                store(&mut storage, Op::FileCreate, 1, b"outside/new.txt", b"", 0).0,
                ABSENT
            );
            assert!(!dir.path().join("new.txt").exists());
        }
    }
}
