use super::{Bytes, Failure, FfiResult, Status, read_info, services::callback_status};
use katze_system2::{
    Result,
    host::{
        diagnostics::{NativeTraceEvent, ScriptMessages},
        platform::{ClipboardRequest, ClipboardText, LocalDateTime, SystemServices},
    },
    session::GameSetup,
};

#[repr(C)]
#[derive(Default)]
pub struct DateTime {
    pub year: u16,
    pub month: u16,
    pub weekday: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

type LocalTime = unsafe extern "C" fn(u64, *mut DateTime) -> u32;
type Open = unsafe extern "C" fn(u64, u32, Bytes, Bytes, Bytes) -> Status;
type MessageBox = unsafe extern "C" fn(u64, u32, *const u16, usize) -> Status;
type Clipboard = unsafe extern "C" fn(u64, u32, u32, Bytes);
type ScriptMessage = unsafe extern "C" fn(u64, u32, Bytes);
type NativeTrace = unsafe extern "C" fn(u64, *const NativeCall);

#[repr(C)]
struct NativeCall {
    task_id: u32,
    native_id: u32,
    byte_offset: usize,
    phase: u32,
    failed: u32,
}
const TEXT_SCRIPT: u32 = 1;
const TEXT_UTF16: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemHostCallbacks {
    struct_size: u32,
    reserved: u32,
    context: u64,
    local_date_time: Option<LocalTime>,
    open: Option<Open>,
    message_box: Option<MessageBox>,
    clipboard: Option<Clipboard>,
    script_message: Option<ScriptMessage>,
    native_trace: Option<NativeTrace>,
}

impl SystemHostCallbacks {
    pub fn with_local_time(callback: LocalTime) -> Self {
        Self {
            struct_size: size_of::<Self>() as u32,
            local_date_time: Some(callback),
            ..Self::default()
        }
    }

    pub fn set_script_message(&mut self, context: u64, callback: ScriptMessage) {
        self.context = context;
        self.script_message = Some(callback);
    }

    pub(super) unsafe fn read(info: *const Self) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("System host reserved field must be zero"));
        }
        Ok(info)
    }

    pub(super) fn install_native_trace(self, setup: &mut GameSetup) {
        if let Some(trace) = self.native_trace {
            setup.set_native_trace(move |event| {
                let (invocation, phase, failed) = match event {
                    NativeTraceEvent::Enter(invocation) => (invocation, 1, false),
                    NativeTraceEvent::Exit { invocation, failed } => (invocation, 2, failed),
                };
                let call = NativeCall {
                    task_id: invocation.task_id,
                    native_id: invocation.id,
                    byte_offset: invocation.offset,
                    phase,
                    failed: u32::from(failed),
                };
                unsafe { trace(self.context, &call) };
            });
        }
    }

    pub(super) fn dispatch_clipboard(self, requests: &[ClipboardRequest]) {
        let Some(callback) = self.clipboard else {
            return;
        };
        for request in requests {
            let (encoding, text) = match &request.text {
                ClipboardText::Bytes(bytes) => (TEXT_SCRIPT, Bytes::of(bytes)),
                ClipboardText::Utf16(units) => (TEXT_UTF16, Bytes::of_utf16(units)),
            };
            unsafe { callback(self.context, request.task_id, encoding, text) };
        }
    }

    pub(super) fn dispatch_script_messages(self, messages: ScriptMessages) {
        let Some(callback) = self.script_message else {
            return;
        };
        for bytes in messages.bytes {
            unsafe { callback(self.context, TEXT_SCRIPT, Bytes::of(&bytes)) };
        }
        for units in messages.utf16 {
            unsafe { callback(self.context, TEXT_UTF16, Bytes::of_utf16(&units)) };
        }
    }
}

impl SystemServices for SystemHostCallbacks {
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
        let Some(callback) = self.open else {
            return Ok(());
        };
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
        let Some(callback) = self.message_box else {
            return Ok(());
        };
        let status = unsafe { callback(self.context, task_id, text.as_ptr(), text.len()) };
        callback_status(status, "system message box")?;
        Ok(())
    }
}
