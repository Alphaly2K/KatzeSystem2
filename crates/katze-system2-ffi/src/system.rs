use super::{Bytes, Failure, FfiResult, Status, read_info, services::callback_status};
use katze_system2::{
    Error, Result,
    host::platform::{LocalDateTime, SystemServices},
};

#[repr(C)]
#[derive(Default)]
pub struct DateTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
}

type LocalTime = unsafe extern "C" fn(u64, *mut DateTime) -> u32;
type Open = unsafe extern "C" fn(u64, u32, Bytes, Bytes, Bytes) -> Status;
type MessageBox = unsafe extern "C" fn(u64, u32, *const u16, usize) -> Status;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemHostV1 {
    struct_size: u32,
    reserved: u32,
    context: u64,
    local_date_time: Option<LocalTime>,
    open: Option<Open>,
    message_box: Option<MessageBox>,
}

impl SystemHostV1 {
    pub(super) unsafe fn read(info: *const Self) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("System host reserved field must be zero"));
        }
        Ok(info)
    }
}

impl SystemServices for SystemHostV1 {
    fn local_date_time(&mut self) -> Option<LocalDateTime> {
        let local_date_time = self.local_date_time?;
        let mut date = DateTime::default();
        let available = unsafe { local_date_time(self.context, &mut date) };
        (available != 0).then_some(LocalDateTime {
            year: date.year,
            month: date.month,
            weekday: date.weekday,
            day: date.day,
            hour: date.hour,
            minute: date.minute,
            second: date.second,
        })
    }

    fn open(
        &mut self,
        task_id: u32,
        target: &[u8],
        parameters: &[u8],
        directory: &[u8],
    ) -> Result<()> {
        let callback = self
            .open
            .ok_or_else(|| Error::new(0, "Host system open callback is unavailable"))?;
        let status = unsafe {
            callback(
                self.context,
                task_id,
                Bytes::of(target),
                Bytes::of(parameters),
                Bytes::of(directory),
            )
        };
        callback_status(status, "system open")?;
        Ok(())
    }

    fn message_box(&mut self, task_id: u32, text: &[u16]) -> Result<()> {
        let callback = self
            .message_box
            .ok_or_else(|| Error::new(0, "Host message box callback is unavailable"))?;
        let status = unsafe { callback(self.context, task_id, text.as_ptr(), text.len()) };
        callback_status(status, "system message box")?;
        Ok(())
    }
}
