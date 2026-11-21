//! Native C ABI for KatzeSystem2. See `include/katze_system2.h` for the contract.

mod graphics;
mod model;
mod movie;
mod particle;
mod services;
mod session;
mod source;
mod system;
mod window;
mod worker;

use graphics::Render;
use model::ModelHostV1;
use movie::MovieHostV1;
use particle::ParticleHostV1;
use services::{Close, Host, Input, Open, ReadAt, Store};
use session::Create;
use std::{
    cell::RefCell,
    fmt::Display,
    mem::{offset_of, size_of},
    panic, ptr, slice,
};
use system::SystemHostV1;
use window::WindowHostV1;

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
#[derive(Clone, Copy, Default)]
pub struct Bytes {
    data: *const u8,
    len: usize,
}

impl Bytes {
    fn of(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            len: bytes.len(),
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
    if size < size_of::<T>() {
        return Err(Failure::invalid("Input structure is too small"));
    }
    Ok(unsafe { info.read() })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostV1 {
    struct_size: u32,
    reserved: u32,
    context: u64,
    open: Option<Open>,
    read_at: Option<ReadAt>,
    close: Option<Close>,
    store: Option<Store>,
    input: Option<Input>,
    render: Option<Render>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateInfo {
    struct_size: u32,
    reserved: u32,
    host: *const HostV1,
    startup_xml: Bytes,
    entry: Bytes,
    game_defaults_xml: Bytes,
    user_settings_xml: Bytes,
    sound_definition_xml: Bytes,
    sound_user_settings_xml: Bytes,
    script_encoding: Bytes,
    fonts: *const Bytes,
    font_count: usize,
    script_settings: Bytes,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ExtensionsPrefix {
    struct_size: u32,
    reserved: u32,
    movie: *const MovieHostV1,
    particle: *const ParticleHostV1,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExtensionsV1 {
    prefix: ExtensionsPrefix,
    model: *const ModelHostV1,
    window: *const WindowHostV1,
    system: *const SystemHostV1,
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
pub struct ApiV1 {
    abi_major: u32,
    abi_minor: u32,
    struct_size: u32,
    reserved: u32,
    copy_last_error: unsafe extern "C" fn(*mut u8, usize, *mut usize) -> Status,
    create: unsafe extern "C" fn(*const CreateInfo, *mut Handle) -> Status,
    destroy: extern "C" fn(Handle) -> Status,
    session_info: unsafe extern "C" fn(Handle, *mut SessionInfo) -> Status,
    step: unsafe extern "C" fn(Handle, *const FrameTime, *mut u32) -> Status,
    present: extern "C" fn(Handle) -> Status,
    mix_stereo: unsafe extern "C" fn(Handle, u32, *mut f32, usize) -> Status,
    create_with_movie:
        unsafe extern "C" fn(*const CreateInfo, *const MovieHostV1, *mut Handle) -> Status,
    create_with_extensions:
        unsafe extern "C" fn(*const CreateInfo, *const ExtensionsV1, *mut Handle) -> Status,
    set_window_state: unsafe extern "C" fn(Handle, *const window::State) -> Status,
    text_entry: unsafe extern "C" fn(Handle, *mut u64, *mut u8, usize, *mut usize) -> Status,
    complete_text_entry: unsafe extern "C" fn(Handle, u64, *const Bytes, *mut u32) -> Status,
}

static API: ApiV1 = ApiV1 {
    abi_major: 1,
    abi_minor: 8,
    struct_size: size_of::<ApiV1>() as u32,
    reserved: 0,
    copy_last_error,
    create,
    destroy,
    session_info,
    step,
    present,
    mix_stereo,
    create_with_movie,
    create_with_extensions,
    set_window_state,
    text_entry,
    complete_text_entry,
};

/// Query the table for the requested major version and required byte prefix.
///
/// # Safety
/// `out` must point to writable, aligned storage for one table pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_system2_get_api(
    major: u32,
    minimum_size: u32,
    out: *mut *const ApiV1,
) -> Status {
    boundary(|| {
        check_span(out, 1)?;
        unsafe { out.write(ptr::null()) };
        if major != API.abi_major || minimum_size > API.struct_size {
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
    unsafe { create_with_extensions(info, ptr::null(), out) }
}

unsafe extern "C" fn create_with_movie(
    info: *const CreateInfo,
    movie: *const MovieHostV1,
    out: *mut Handle,
) -> Status {
    let extensions = ExtensionsV1 {
        prefix: ExtensionsPrefix {
            struct_size: size_of::<ExtensionsV1>() as u32,
            reserved: 0,
            movie,
            particle: ptr::null(),
        },
        model: ptr::null(),
        window: ptr::null(),
        system: ptr::null(),
    };
    unsafe { create_with_extensions(info, &extensions, out) }
}

unsafe extern "C" fn create_with_extensions(
    info: *const CreateInfo,
    extensions: *const ExtensionsV1,
    out: *mut Handle,
) -> Status {
    boundary(|| {
        worker::check_caller()?;
        check_span(out, 1)?;
        unsafe { out.write(0) };
        let info = unsafe { read_info(info)? };
        let host = Host::new(unsafe { read_info(info.host)? })?;
        let (mut movie, mut particle, mut model, mut window, mut system) =
            (None, None, None, None, None);
        if !extensions.is_null() {
            let prefix = unsafe { read_info(extensions.cast::<ExtensionsPrefix>())? };
            if prefix.reserved != 0 {
                return Err(Failure::invalid(
                    "Extension table reserved field must be zero",
                ));
            }
            if !prefix.movie.is_null() {
                movie = Some(unsafe { movie::Factory::read(prefix.movie)? });
            }
            if !prefix.particle.is_null() {
                particle = Some(unsafe { particle::Services::read(prefix.particle)? });
            }
            let size = prefix.struct_size as usize;
            if size >= offset_of!(ExtensionsV1, window) {
                let model_info = unsafe { ptr::addr_of!((*extensions).model).read() };
                if !model_info.is_null() {
                    model = Some(unsafe { model::Services::read(model_info)? });
                }
            }
            if size >= offset_of!(ExtensionsV1, system) {
                let window_info = unsafe { ptr::addr_of!((*extensions).window).read() };
                if !window_info.is_null() {
                    window = Some(unsafe { window::Services::read(window_info)? });
                }
            }
            if size >= size_of::<ExtensionsV1>() {
                let system_info = unsafe { ptr::addr_of!((*extensions).system).read() };
                if !system_info.is_null() {
                    system = Some(unsafe { SystemHostV1::read(system_info)? });
                }
            }
        }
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

extern "C" fn present(handle: Handle) -> Status {
    boundary(|| {
        worker::check_caller()?;
        worker::call(handle, session::Session::present)
    })
}

unsafe extern "C" fn mix_stereo(handle: Handle, rate: u32, out: *mut f32, frames: usize) -> Status {
    boundary(|| {
        worker::check_caller()?;
        let count = frames
            .checked_mul(2)
            .ok_or_else(|| Failure::invalid("PCM frame count overflow"))?;
        check_span(out, count)?;
        if rate == 0 {
            return Err(Failure::invalid("Sample rate must be positive"));
        }
        let pcm = worker::call(handle, move |session| session.mix(rate, count))?;
        if count != 0 {
            unsafe { ptr::copy_nonoverlapping(pcm.as_ptr(), out, count) };
        }
        Ok(())
    })
}

unsafe extern "C" fn set_window_state(handle: Handle, state: *const window::State) -> Status {
    boundary(|| {
        worker::check_caller()?;
        let (content, mode) = if state.is_null() {
            (None, None)
        } else {
            unsafe { read_info(state)? }.decode()?
        };
        worker::call(handle, move |session| {
            session.set_window_state(content, mode);
            Ok(())
        })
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
