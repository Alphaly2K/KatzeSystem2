use super::{Bytes, Host, Status, callback_status};
use katze_system2::{
    Error, Result,
    host::{
        resources::{ArchiveConfig, ResourceMode, ResourceServices},
        storage::{
            ConfigurationFile, ConfigurationServices, FileServices, ReadSource, SaveServices,
            SharedSource,
        },
    },
};
use std::{
    io::{self, Write},
    sync::Arc,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Name {
    pub encoding: u32,
    pub bytes: Bytes,
}

impl Name {
    fn narrow(name: &[u8]) -> Self {
        Self {
            encoding: 1,
            bytes: Bytes::of(name.split(|&byte| byte == 0).next().unwrap_or_default()),
        }
    }

    fn wide(name: &[u16]) -> Self {
        let name = name.split(|&unit| unit == 0).next().unwrap_or_default();
        Self {
            encoding: 2,
            bytes: Bytes::of_utf16(name),
        }
    }
}

#[repr(C)]
pub struct OpenRequest {
    pub kind: u32,
    pub task_id: u32,
    pub mode: u32,
    pub name: Name,
}

#[repr(C)]
#[derive(Default)]
pub struct OpenedSource {
    pub token: u64,
    pub len: u64,
}

pub type Open = unsafe extern "C" fn(u64, *const OpenRequest, *mut OpenedSource) -> Status;
pub type ReadAt = unsafe extern "C" fn(u64, u64, u64, *mut u8, usize, *mut usize) -> Status;
pub type Close = unsafe extern "C" fn(u64, u64);

#[repr(C)]
pub struct StoreRequest {
    pub operation: u32,
    pub task_id: u32,
    pub name: Name,
    pub data: Bytes,
    pub file_token: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct StoreMetadata {
    pub filetime: u64,
    pub local_date: [u32; 6],
    pub file_token: u64,
    pub written: usize,
}

pub type Store = unsafe extern "C" fn(u64, *const StoreRequest, *mut StoreMetadata) -> Status;

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum StoreOperation {
    SaveWrite = 1,
    SavePreserveTime,
    SaveRemove,
    SaveModifiedTime,
    SaveModifiedDate,
    ConfigMain,
    ConfigSound,
    ConfigScript,
    FileCreate,
    FileAppend,
    FileWrite,
    FileClose,
}

struct Source {
    host: Host,
    source: OpenedSource,
}

impl ReadSource for Source {
    fn len(&self) -> Result<u64> {
        Ok(self.source.len)
    }

    fn read_at(&self, offset: u64, output: &mut [u8]) -> Result<usize> {
        let capacity = output.len().min(
            self.source
                .len
                .saturating_sub(offset)
                .try_into()
                .unwrap_or(usize::MAX),
        );
        if capacity == 0 {
            return Ok(0);
        }
        let mut count = 0;
        let read_at = self.host.0.read_at.unwrap();
        let status = unsafe {
            read_at(
                self.host.0.context,
                self.source.token,
                offset,
                output.as_mut_ptr(),
                capacity,
                &mut count,
            )
        };
        if !callback_status(status, "read_at")? || count > capacity {
            return Err(Error::new(0, "Host returned an invalid resource read"));
        }
        Ok(count)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe { self.host.0.close.unwrap()(self.host.0.context, self.source.token) };
    }
}

impl Host {
    fn open(self, kind: u32, task_id: u32, mode: u32, name: Name) -> Result<Option<Source>> {
        let request = OpenRequest {
            kind,
            task_id,
            mode,
            name,
        };
        let mut source = OpenedSource::default();
        let status = unsafe { self.0.open.unwrap()(self.0.context, &request, &mut source) };
        Ok(callback_status(status, "open")?
            .then_some(())
            .map(|()| Source { host: self, source }))
    }

    fn store(
        self,
        op: StoreOperation,
        task_id: u32,
        name: Name,
        data: &[u8],
    ) -> Result<Option<StoreMetadata>> {
        self.store_request(StoreRequest {
            operation: op as u32,
            task_id,
            name,
            data: Bytes::of(data),
            file_token: 0,
        })
    }

    fn store_request(self, request: StoreRequest) -> Result<Option<StoreMetadata>> {
        let Some(store) = self.0.store else {
            return Ok(None);
        };
        let mut metadata = StoreMetadata::default();
        let status = unsafe { store(self.0.context, &request, &mut metadata) };
        Ok(callback_status(status, "store")?.then_some(metadata))
    }

    pub(crate) fn open_font(self, name: &[u8]) -> Result<Option<SharedSource>> {
        Ok(self
            .open(3, 0, 0, Name::narrow(name))?
            .map(|source| Arc::new(source) as SharedSource))
    }
}

fn read_bytes(source: Option<Source>) -> Result<Option<Vec<u8>>> {
    let Some(source) = source else {
        return Ok(None);
    };
    // Large audio and video assets use `open` and are read by offset.
    const MAX_READ_BYTES: u64 = 256 * 1024 * 1024;
    if source.source.len > MAX_READ_BYTES {
        return Err(Error::new(0, "Resource exceeds the whole-file read limit"));
    }
    let mut bytes = vec![0; source.source.len as usize];
    source.read_exact_at(0, &mut bytes)?;
    Ok(Some(bytes))
}

pub struct Resources {
    pub(crate) host: Host,
    pub(crate) archive: ArchiveConfig,
    pub(crate) encoding: &'static encoding_rs::Encoding,
}

impl ResourceServices for Resources {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        self.archive.resolve(category, name)
    }

    fn resolve_file(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        self.archive.resolve_file(category, name)
    }

    fn resolve_utf16(&mut self, category: &[u8], name: &[u16]) -> Result<Vec<u16>> {
        self.archive.resolve_utf16(category, name)
    }

    fn resolve_slot(&mut self, slot: u32, name: &[u8]) -> Result<Vec<u8>> {
        self.archive.resolve_slot(slot, name)
    }

    fn script_encoding(&self) -> &'static encoding_rs::Encoding {
        self.encoding
    }

    fn read(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        read_bytes(self.host.open(1, 0, mode as u32, Name::narrow(name))?)
    }

    fn read_utf16(&mut self, name: &[u16], mode: ResourceMode) -> Result<Option<Vec<u8>>> {
        read_bytes(self.host.open(1, 0, mode as u32, Name::wide(name))?)
    }

    fn open(&mut self, name: &[u8], mode: ResourceMode) -> Result<Option<SharedSource>> {
        Ok(self
            .host
            .open(1, 0, mode as u32, Name::narrow(name))?
            .map(|source| Arc::new(source) as SharedSource))
    }

    fn open_utf16(&mut self, name: &[u16], mode: ResourceMode) -> Result<Option<SharedSource>> {
        Ok(self
            .host
            .open(1, 0, mode as u32, Name::wide(name))?
            .map(|source| Arc::new(source) as SharedSource))
    }
}

impl SaveServices for Host {
    fn read(&mut self, task: u32, name: &[u8]) -> Result<Option<Vec<u8>>> {
        read_bytes(self.open(2, task, 0, Name::narrow(name))?)
    }

    fn write(&mut self, task: u32, name: &[u8], bytes: &[u8]) -> Result<bool> {
        Ok(self
            .store(StoreOperation::SaveWrite, task, Name::narrow(name), bytes)?
            .is_some())
    }

    fn write_preserving_time(&mut self, task: u32, name: &[u8], bytes: &[u8]) -> Result<bool> {
        Ok(self
            .store(
                StoreOperation::SavePreserveTime,
                task,
                Name::narrow(name),
                bytes,
            )?
            .is_some())
    }

    fn remove(&mut self, task: u32, name: &[u8]) -> Result<bool> {
        Ok(self
            .store(StoreOperation::SaveRemove, task, Name::narrow(name), &[])?
            .is_some())
    }

    fn modified_time(&mut self, task: u32, name: &[u8]) -> Result<Option<u64>> {
        Ok(self
            .store(
                StoreOperation::SaveModifiedTime,
                task,
                Name::narrow(name),
                &[],
            )?
            .map(|metadata| metadata.filetime))
    }

    fn modified_date(&mut self, task: u32, name: &[u8]) -> Result<Option<[u32; 6]>> {
        Ok(self
            .store(
                StoreOperation::SaveModifiedDate,
                task,
                Name::narrow(name),
                &[],
            )?
            .map(|metadata| metadata.local_date))
    }
}

impl ConfigurationServices for Host {
    fn write(&mut self, task: u32, file: ConfigurationFile, bytes: &[u8]) -> Result<bool> {
        let operation = match file {
            ConfigurationFile::Main => StoreOperation::ConfigMain,
            ConfigurationFile::Sound => StoreOperation::ConfigSound,
        };
        Ok(self
            .store(operation, task, Name::narrow(&[]), bytes)?
            .is_some())
    }

    fn write_script_settings(&mut self, task: u32, bytes: &[u8]) -> Result<bool> {
        Ok(self
            .store(StoreOperation::ConfigScript, task, Name::narrow(&[]), bytes)?
            .is_some())
    }
}

struct FileWriter {
    host: Host,
    task_id: u32,
    token: u64,
}

impl FileWriter {
    fn create(host: Host, task_id: u32, name: Name) -> Result<Option<Box<dyn Write>>> {
        Ok(host
            .store(StoreOperation::FileCreate, task_id, name, &[])?
            .map(|metadata| {
                Box::new(Self {
                    host,
                    task_id,
                    token: metadata.file_token,
                }) as Box<dyn Write>
            }))
    }

    fn transfer(&self, op: StoreOperation, data: &[u8]) -> Result<Option<StoreMetadata>> {
        self.host.store_request(StoreRequest {
            operation: op as u32,
            task_id: self.task_id,
            name: Name::narrow(&[]),
            data: Bytes::of(data),
            file_token: self.token,
        })
    }
}

impl Write for FileWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.transfer(StoreOperation::FileWrite, bytes) {
            Ok(Some(result)) if result.written <= bytes.len() => Ok(result.written),
            Ok(Some(_)) => Err(io::Error::other(
                "Host reported a write beyond the input buffer",
            )),
            Ok(None) => Err(io::Error::other("Host did not write script file")),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for FileWriter {
    fn drop(&mut self) {
        let _ = self.transfer(StoreOperation::FileClose, &[]);
    }
}

impl FileServices for Host {
    fn create(&mut self, task_id: u32, name: &[u8]) -> Result<Option<Box<dyn Write>>> {
        FileWriter::create(*self, task_id, Name::narrow(name))
    }

    fn create_utf16(&mut self, task_id: u32, name: &[u16]) -> Result<Option<Box<dyn Write>>> {
        FileWriter::create(*self, task_id, Name::wide(name))
    }

    fn append_line(&mut self, task_id: u32, name: &[u8], text: &[u8]) -> Result<()> {
        let mut line = text.to_vec();
        line.extend_from_slice(b"\r\n");
        self.store(
            StoreOperation::FileAppend,
            task_id,
            Name::narrow(name),
            &line,
        )?;
        Ok(())
    }
}
