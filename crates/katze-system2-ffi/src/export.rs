use super::{Bytes, Failure, FfiResult, OK, RUNTIME, Status, read_info, services::callback_status};
use katze_system2::{
    Error, Result,
    host::storage::{ExportDestination, ExportServices},
};

type Select = unsafe extern "C" fn(u64, u32, *mut u64) -> Status;
type Directory = unsafe extern "C" fn(u64, u64, Bytes) -> Status;
type Write = unsafe extern "C" fn(u64, u64, Bytes, Bytes) -> Status;
type Close = unsafe extern "C" fn(u64, u64);
type Finished = unsafe extern "C" fn(u64, u32, Status, Bytes);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExportHostCallbacks {
    struct_size: u32,
    reserved: u32,
    context: u64,
    select: Option<Select>,
    create_directory: Option<Directory>,
    write_file: Option<Write>,
    close: Option<Close>,
    finished: Option<Finished>,
}

#[derive(Clone, Copy)]
pub(super) struct Services {
    context: u64,
    select: Select,
    create_directory: Directory,
    write_file: Write,
    close: Close,
    finished: Option<Finished>,
}

impl Services {
    pub(super) unsafe fn read(info: *const ExportHostCallbacks) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("Export host reserved field must be zero"));
        }
        let (Some(select), Some(create_directory), Some(write_file), Some(close)) = (
            info.select,
            info.create_directory,
            info.write_file,
            info.close,
        ) else {
            return Err(Failure::invalid(
                "Export destination callbacks are required",
            ));
        };
        Ok(Self {
            context: info.context,
            select,
            create_directory,
            write_file,
            close,
            finished: info.finished,
        })
    }
}

impl ExportServices for Services {
    fn select_destination(&mut self, task_id: u32) -> Result<Option<Box<dyn ExportDestination>>> {
        let mut token = 0;
        let status = unsafe { (self.select)(self.context, task_id, &mut token) };
        if !callback_status(status, "export select")? {
            return Ok(None);
        }
        Ok(Some(Box::new(Destination {
            services: *self,
            token,
        })))
    }

    fn finished(&mut self, task_id: u32, result: Result<()>) {
        if let Some(finished) = self.finished {
            match result {
                Ok(()) => unsafe { finished(self.context, task_id, OK, Bytes::default()) },
                Err(error) => {
                    let message = error.to_string();
                    unsafe {
                        finished(
                            self.context,
                            task_id,
                            RUNTIME,
                            Bytes::of(message.as_bytes()),
                        )
                    };
                }
            }
        }
    }
}

struct Destination {
    services: Services,
    token: u64,
}

impl ExportDestination for Destination {
    fn create_directory(&mut self, components: &[String]) -> Result<()> {
        let path = components.join("/");
        let status = unsafe {
            (self.services.create_directory)(
                self.services.context,
                self.token,
                Bytes::of(path.as_bytes()),
            )
        };
        check_write(status, "create directory")
    }

    fn write_file(&mut self, components: &[String], data: &[u8]) -> Result<()> {
        let path = components.join("/");
        let status = unsafe {
            (self.services.write_file)(
                self.services.context,
                self.token,
                Bytes::of(path.as_bytes()),
                Bytes::of(data),
            )
        };
        check_write(status, "write file")
    }
}

impl Drop for Destination {
    fn drop(&mut self) {
        unsafe { (self.services.close)(self.services.context, self.token) };
    }
}

fn check_write(status: Status, operation: &str) -> Result<()> {
    if status != OK {
        return Err(Error::new(
            0,
            format!("Host export {operation} returned {status}"),
        ));
    }
    Ok(())
}
