//! Native C ABI for KatzeSystem2. See `include/katze_system2.h` for the contract.

mod export;
mod graphics;
mod model;
mod movie;
mod particle;
mod services;
mod session;
mod source;
mod system;
mod translation;
pub use translation::katze_system2_get_translation_api_v1;
mod window;
mod worker;

/// Raw C layouts shared with native host adapters built from this source.
#[doc(hidden)]
pub mod host_types {
    pub use super::graphics::{Frame, Texture, Triangle, Vertex};
    pub use super::model::ModelHostCallbacks;
    pub use super::movie::{Metadata as MovieMetadata, MovieHostCallbacks, Output as MovieOutput};
    pub use super::services::{
        InputOperation, InputState, KeyBinding, Name, OpenRequest, OpenedSource, StoreMetadata,
        StoreOperation, StoreRequest,
    };
    pub use super::source::SourceReader;
    pub use super::system::{DateTime, SystemHostCallbacks};
    pub use super::window::WindowHostCallbacks;
    pub use super::{Bytes, CreateInfo, FolderPathsInput, HostCallbacks, Utf16};
}

use export::ExportHostCallbacks;
use graphics::Render;
use model::ModelHostCallbacks;
use movie::MovieHostCallbacks;
use particle::ParticleHostCallbacks;
use services::{Close, ConfigureInput, Host, Input, KeyBinding, Open, ReadAt, Store};
use session::Create;
use std::{cell::RefCell, fmt::Display, mem::size_of, panic, ptr, slice};
use system::SystemHostCallbacks;
use window::WindowHostCallbacks;

pub type Status = i32;
pub type Handle = u64;
const OK: Status = 0;
const ABSENT: Status = 1;
const INVALID: Status = -1;
const VERSION: Status = -2;
const HANDLE: Status = -3;
const BUFFER: Status = -4;
const RUNTIME: Status = -5;
const REENTRANT: Status = -6;
const INTERNAL: Status = -7;
const DETACHED_AUDIO: u32 = 1;
const MAX_PCM_FRAMES: usize = 8 * 1024 * 1024;

struct Failure(Status, String);
type FfiResult<T> = Result<T, Failure>;

impl Failure {
    fn invalid(message: &'static str) -> Self {
        Self(INVALID, message.into())
    }

    fn bad_handle() -> Self {
        Self(HANDLE, "Unknown or destroyed session handle".into())
    }

    fn runtime(error: impl Display) -> Self {
        Self(RUNTIME, error.to_string())
    }

    fn reentrant() -> Self {
        Self(
            REENTRANT,
            "Session calls from a session callback are not supported".into(),
        )
    }

    fn worker_stopped() -> Self {
        Self(INTERNAL, "Session thread stopped unexpectedly".into())
    }

    fn internal() -> Self {
        Self(INTERNAL, "Internal ABI error".into())
    }
}

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn boundary(run: impl FnOnce() -> FfiResult<()>) -> Status {
    match panic::catch_unwind(panic::AssertUnwindSafe(run)) {
        Ok(Ok(())) => OK,
        Ok(Err(Failure(code, message))) => {
            let _ = LAST_ERROR.try_with(|last| *last.borrow_mut() = message);
            code
        }
        Err(_) => {
            let _ = LAST_ERROR.try_with(|last| *last.borrow_mut() = Failure::internal().1);
            INTERNAL
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub data: *const u8,
    pub len: usize,
}

impl Default for Bytes {
    fn default() -> Self {
        Self {
            data: ptr::null(),
            len: 0,
        }
    }
}

impl Bytes {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    fn of_utf16(units: &[u16]) -> Self {
        Self {
            data: units.as_ptr().cast(),
            len: std::mem::size_of_val(units),
        }
    }

    unsafe fn copy(self) -> FfiResult<Vec<u8>> {
        Ok(unsafe { view(self.data, self.len)? }.to_vec())
    }
}

fn check_span<T>(data: *const T, count: usize) -> FfiResult<()> {
    if count > isize::MAX as usize / size_of::<T>()
        || (count != 0 && (data.is_null() || !data.is_aligned()))
    {
        return Err(Failure::invalid("Invalid buffer pointer or length"));
    }
    Ok(())
}

unsafe fn view<'a, T>(data: *const T, count: usize) -> FfiResult<&'a [T]> {
    check_span(data, count)?;
    if count == 0 {
        return Ok(&[]);
    }
    Ok(unsafe { slice::from_raw_parts(data, count) })
}

unsafe fn read_info<T: Copy>(info: *const T) -> FfiResult<T> {
    check_span(info, 1)?;
    let size = unsafe { info.cast::<u32>().read() } as usize;
    if size != size_of::<T>() {
        return Err(Failure::invalid("Unexpected input structure size"));
    }
    Ok(unsafe { info.read() })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostCallbacks {
    pub struct_size: u32,
    pub reserved: u32,
    pub context: u64,
    pub open: Option<Open>,
    pub read_at: Option<ReadAt>,
    pub close: Option<Close>,
    pub store: Option<Store>,
    pub input: Option<Input>,
    pub render: Option<Render>,
    pub configure_input: Option<ConfigureInput>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf16 {
    pub data: *const u16,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FolderPathsInput {
    pub struct_size: u32,
    pub reserved: u32,
    pub user_data: Utf16,
    pub common_data: Utf16,
    pub brand: Utf16,
    pub title: Utf16,
    pub save: Utf16,
    pub imglib: Utf16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateInfo {
    pub struct_size: u32,
    pub flags: u32,
    pub host: *const HostCallbacks,
    pub startup_xml: Bytes,
    pub entry: Bytes,
    pub game_defaults_xml: Bytes,
    pub user_settings_xml: Bytes,
    pub sound_definition_xml: Bytes,
    pub sound_user_settings_xml: Bytes,
    pub script_encoding: Bytes,
    pub fonts: *const Bytes,
    pub font_count: usize,
    pub script_settings: Bytes,
    pub movie: *const MovieHostCallbacks,
    pub particle: *const ParticleHostCallbacks,
    pub model: *const ModelHostCallbacks,
    pub window: *const WindowHostCallbacks,
    pub system: *const SystemHostCallbacks,
    pub folders: *const FolderPathsInput,
    pub export_host: *const ExportHostCallbacks,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FrameTime {
    tick: u32,
    increment: u32,
    system_time_ms: u32,
}

#[repr(C)]
struct SessionInfo {
    width: u32,
    height: u32,
}

#[repr(C)]
pub struct Api {
    abi_version: u32,
    struct_size: u32,
    copy_last_error: unsafe extern "C" fn(*mut u8, usize, *mut usize) -> Status,
    create: unsafe extern "C" fn(*const CreateInfo, *mut Handle) -> Status,
    destroy: extern "C" fn(Handle) -> Status,
    session_info: unsafe extern "C" fn(Handle, *mut SessionInfo) -> Status,
    step: unsafe extern "C" fn(Handle, *const FrameTime, *mut u32) -> Status,
    present: extern "C" fn(Handle) -> Status,
    mix_stereo: unsafe extern "C" fn(Handle, u32, *mut f32, usize) -> Status,
    set_window_state: unsafe extern "C" fn(Handle, *const window::State) -> Status,
    text_entry: unsafe extern "C" fn(Handle, *mut u64, *mut u8, usize, *mut usize) -> Status,
    complete_text_entry: unsafe extern "C" fn(Handle, u64, *const Bytes, *mut u32) -> Status,
    window_preferences: unsafe extern "C" fn(Handle, *mut window::Preferences) -> Status,
    set_input_bindings: unsafe extern "C" fn(Handle, *const KeyBinding, usize) -> Status,
    uses_image_cursor: unsafe extern "C" fn(Handle, *mut u32) -> Status,
}

static API: Api = Api {
    abi_version: 0,
    struct_size: size_of::<Api>() as u32,
    copy_last_error,
    create,
    destroy,
    session_info,
    step,
    present,
    mix_stereo,
    set_window_state,
    text_entry,
    complete_text_entry,
    window_preferences,
    set_input_bindings,
    uses_image_cursor,
};

/// Query the table for the requested ABI version and table size.
///
/// # Safety
/// `out` must point to writable, aligned storage for one table pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_system2_get_api(
    abi_version: u32,
    table_size: u32,
    out: *mut *const Api,
) -> Status {
    boundary(|| {
        check_span(out, 1)?;
        unsafe { out.write(ptr::null()) };
        if abi_version != API.abi_version || table_size != API.struct_size {
            return Err(Failure(
                VERSION,
                "Unsupported ABI version or table size".into(),
            ));
        }
        unsafe { out.write(&API) };
        Ok(())
    })
}

unsafe extern "C" fn copy_last_error(data: *mut u8, len: usize, required: *mut usize) -> Status {
    if check_span(required, 1)
        .and_then(|()| check_span(data, len))
        .is_err()
    {
        return INVALID;
    }
    LAST_ERROR
        .try_with(|last| {
            let last = last.borrow();
            unsafe { required.write(last.len()) };
            if last.len() > len {
                return BUFFER;
            }
            if !last.is_empty() {
                unsafe { ptr::copy_nonoverlapping(last.as_ptr(), data, last.len()) };
            }
            OK
        })
        .unwrap_or(INTERNAL)
}

unsafe extern "C" fn create(info: *const CreateInfo, out: *mut Handle) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(out, 1)?;
        unsafe { out.write(0) };
        let info = unsafe { read_info(info)? };
        let host = Host::new(unsafe { read_info(info.host)? })?;
        let movie = (!info.movie.is_null())
            .then(|| unsafe { movie::Factory::read(info.movie) })
            .transpose()?;
        let particle = (!info.particle.is_null())
            .then(|| unsafe { particle::Services::read(info.particle) })
            .transpose()?;
        let model = (!info.model.is_null())
            .then(|| unsafe { model::Services::read(info.model) })
            .transpose()?;
        let window = (!info.window.is_null())
            .then(|| unsafe { window::Services::read(info.window) })
            .transpose()?;
        let system = (!info.system.is_null())
            .then(|| unsafe { SystemHostCallbacks::read(info.system) })
            .transpose()?;
        let setup = unsafe { Create::copy(info)? };
        let handle =
            worker::start(move || setup.start(host, movie, particle, model, window, system))?;
        unsafe { out.write(handle) };
        Ok(())
    })
}

extern "C" fn destroy(handle: Handle) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::stop(handle)
    })
}

unsafe extern "C" fn session_info(handle: Handle, out: *mut SessionInfo) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(out, 1)?;
        let size = worker::call(handle, |session| Ok(session.size))?;
        unsafe {
            out.write(SessionInfo {
                width: size[0],
                height: size[1],
            })
        };
        Ok(())
    })
}

unsafe extern "C" fn step(handle: Handle, time: *const FrameTime, flags: *mut u32) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(time, 1)?;
        check_span(flags, 1)?;
        let time = unsafe { time.read() };
        let result = worker::call(handle, move |session| session.step(time))?;
        unsafe { flags.write(result) };
        Ok(())
    })
}

/// Queue a step on the session thread and return once it is accepted.
/// The completion runs on that thread and cannot enter the session API.
#[doc(hidden)]
pub fn step_async(
    handle: Handle,
    tick: u32,
    system_time_ms: u32,
    complete: impl FnOnce(Status, u32, &str) + Send + 'static,
) -> Status {
    let time = FrameTime {
        tick,
        increment: 1,
        system_time_ms,
    };
    boundary(|| {
        worker::check_caller()?;
        worker::submit(
            handle,
            move |session| session.step(time),
            move |result| match result {
                Ok(flags) => complete(OK, flags, ""),
                Err(Failure(status, message)) => complete(status, 0, &message),
            },
        )
    })
}

/// Present with a native Rust host on the session thread. The draw list and
/// canvas are borrowed for this call, including any requested capture.
#[doc(hidden)]
pub fn present_with(
    handle: Handle,
    render: impl FnOnce(
        &katze_system2::host::graphics::DrawList,
        &mut katze_system2::host::graphics::FrameCanvas<'_>,
        [u32; 2],
        Option<katze_system2::host::graphics::SequenceCapture<'_>>,
    ) -> katze_system2::Result<()>
    + Send
    + 'static,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::call(handle, move |session| session.present_with(render))
    })
}

/// Queue native presentation on the session thread. The completion must not
/// enter the session API.
#[doc(hidden)]
pub fn present_async_with(
    handle: Handle,
    render: impl FnOnce(
        &katze_system2::host::graphics::DrawList,
        &mut katze_system2::host::graphics::FrameCanvas<'_>,
        [u32; 2],
        Option<katze_system2::host::graphics::SequenceCapture<'_>>,
    ) -> katze_system2::Result<()>
    + Send
    + 'static,
    complete: impl FnOnce(Status) + Send + 'static,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::submit(
            handle,
            move |session| session.present_with(render),
            move |result| complete(result.map_or_else(|Failure(status, _)| status, |()| OK)),
        )
    })
}

/// Queue presentation through the registered host graphics callback.
#[doc(hidden)]
pub fn present_async(
    handle: Handle,
    complete: impl FnOnce(Status, &str) + Send + 'static,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::submit(
            handle,
            session::Session::present,
            move |result| match result {
                Ok(()) => complete(OK, ""),
                Err(Failure(status, message)) => complete(status, &message),
            },
        )
    })
}

extern "C" fn present(handle: Handle) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::call(handle, session::Session::present)
    })
}

unsafe extern "C" fn mix_stereo(handle: Handle, rate: u32, out: *mut f32, frames: usize) -> Status {
    boundary(|| {
        worker::check_caller()?;
        if frames > MAX_PCM_FRAMES {
            return Err(Failure::invalid("PCM frame count exceeds the mixing limit"));
        }
        let count = frames * 2;
        check_span(out, count)?;
        if rate == 0 {
            return Err(Failure::invalid("Sample rate must be positive"));
        }
        let pcm = worker::mix(handle, rate, count)?;
        if count != 0 {
            unsafe { ptr::copy_nonoverlapping(pcm.as_ptr(), out, count) };
        }
        Ok(())
    })
}

unsafe extern "C" fn window_preferences(handle: Handle, out: *mut window::Preferences) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(out, 1)?;
        let preferences = worker::call(handle, |session| session.window_preferences())?;
        unsafe { out.write(preferences) };
        Ok(())
    })
}

unsafe extern "C" fn set_window_state(handle: Handle, state: *const window::State) -> Status {
    boundary(|| {
        worker::check_caller()?;
        let (content, mode, fullscreen) = if state.is_null() {
            (None, None, None)
        } else {
            unsafe { read_info(state)? }.decode()?
        };
        worker::call(handle, move |session| {
            session.set_window_state(content, mode, fullscreen);
            Ok(())
        })
    })
}

unsafe extern "C" fn set_input_bindings(
    handle: Handle,
    bindings: *const KeyBinding,
    count: usize,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        if count != 80 {
            return Err(Failure::invalid("Expected 80 logical key bindings"));
        }
        let bindings = bindings.cast::<[KeyBinding; 80]>();
        check_span(bindings, 1)?;
        let bindings = unsafe { bindings.read() }.map(Into::into);
        worker::call(handle, move |session| {
            session.set_input_bindings(bindings);
            Ok(())
        })
    })
}

unsafe extern "C" fn uses_image_cursor(handle: Handle, out: *mut u32) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(out, 1)?;
        let enabled = worker::call(handle, |session| Ok(session.uses_image_cursor()))?;
        unsafe { out.write(u32::from(enabled)) };
        Ok(())
    })
}

unsafe extern "C" fn text_entry(
    handle: Handle,
    request: *mut u64,
    output: *mut u8,
    capacity: usize,
    required: *mut usize,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(request, 1)?;
        check_span(output, capacity)?;
        check_span(required, 1)?;
        let (id, text) = worker::call(handle, session::Session::text_entry)?;
        let bytes = text.as_deref().unwrap_or_default().as_bytes();
        unsafe {
            request.write(id);
            required.write(bytes.len());
        }
        if capacity < bytes.len() {
            return Err(Failure(
                BUFFER,
                "Text entry output buffer is too small".into(),
            ));
        }
        if !bytes.is_empty() {
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
        }
        Ok(())
    })
}

unsafe extern "C" fn complete_text_entry(
    handle: Handle,
    request: u64,
    text: *const Bytes,
    accepted: *mut u32,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(accepted, 1)?;
        let text = if text.is_null() {
            None
        } else {
            check_span(text, 1)?;
            let text = unsafe { text.read() };
            let bytes = unsafe { view(text.data, text.len)? };
            let text = std::str::from_utf8(bytes)
                .map_err(|_| Failure::invalid("Text entry requires UTF-8"))?;
            Some(text.to_owned())
        };
        let result = worker::call(handle, move |session| {
            session.complete_text_entry(request, text.as_deref())
        })?;
        unsafe { accepted.write(u32::from(result)) };
        Ok(())
    })
}
