#[allow(dead_code)]
#[path = "../../desktop/src/support/metal.rs"]
mod renderer;

use super::{ERROR, Host, INVALID, OK};
use ::metal::{
    MTLPixelFormat, MTLStorageMode, MTLTextureUsage, Texture, TextureDescriptor,
    foreign_types::ForeignType,
    objc::{
        Message,
        rc::autoreleasepool,
        runtime::{Object, Sel},
    },
};
use katze_system2::{
    Error, Result,
    host::graphics::{DrawList, FrameCanvas, GraphicsBackend, SequenceCapture},
};
use katze_system2_ffi::{Handle, present_async_with, present_with, step_async};
use renderer::Renderer;
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};

pub(super) type SharedTexture = Arc<Mutex<Option<Output>>>;

pub(super) struct Output {
    pub(super) renderer: Renderer,
    texture: Texture,
}

/// # Safety
/// `info` is a live mount. A non-null `surface` is a live IOSurface that
/// matches the supplied BGRA dimensions. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_attach_surface(
    info: *const c_void,
    surface: *mut c_void,
    width: u32,
    height: u32,
) -> i32 {
    if info.is_null() {
        return INVALID;
    }
    let host = unsafe { &*info.cast::<Host>() };
    let mut output = host
        .shared_texture
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if surface.is_null() {
        *output = None;
        return OK;
    }
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return INVALID;
    }
    autoreleasepool(|| {
        let renderer = match output.take() {
            Some(output) => output.renderer,
            None => match Renderer::new() {
                Ok(renderer) => renderer,
                Err(error) => {
                    eprintln!("Metal: {error}");
                    return ERROR;
                }
            },
        };
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::RenderTarget);
        descriptor.set_width(u64::from(width));
        descriptor.set_height(u64::from(height));
        let texture: *mut Object = match unsafe {
            renderer.device().send_message::<_, *mut Object>(
                Sel::register("newTextureWithDescriptor:iosurface:plane:"),
                (descriptor.as_ptr(), surface, 0u64),
            )
        } {
            Ok(texture) if !texture.is_null() => texture,
            _ => return ERROR,
        };
        *output = Some(Output {
            renderer,
            texture: unsafe { Texture::from_ptr(texture.cast()) },
        });
        OK
    })
}

/// # Safety
/// `info` is the live mount for `session`. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_present_surface(info: *const c_void, session: Handle) -> i32 {
    if info.is_null() {
        return INVALID;
    }
    let output = unsafe { &*info.cast::<Host>() }.shared_texture.clone();
    present_with(session, move |list, canvas, size, capture| {
        render_surface(&output, list, canvas, size, capture)
    })
}

/// # Safety
/// `info` is the live mount for `session`. Follow the asynchronous step rules
/// for the callback and access to the mount.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_present_surface_async(
    info: *const c_void,
    session: Handle,
    finished: Option<unsafe extern "C" fn(i32)>,
) -> i32 {
    let Some(finished) = finished else {
        return INVALID;
    };
    if info.is_null() {
        return INVALID;
    }
    let output = unsafe { &*info.cast::<Host>() }.shared_texture.clone();
    present_async_with(
        session,
        move |list, canvas, size, capture| render_surface(&output, list, canvas, size, capture),
        move |status| unsafe { finished(status) },
    )
}

fn render_surface(
    output: &SharedTexture,
    list: &DrawList,
    canvas: &mut FrameCanvas<'_>,
    size: [u32; 2],
    capture: Option<SequenceCapture<'_>>,
) -> Result<()> {
    autoreleasepool(|| {
        let mut output = output.lock().unwrap_or_else(|e| e.into_inner());
        let Output { renderer, texture } = output
            .as_mut()
            .ok_or_else(|| Error::new(0, "No shared Metal surface is attached"))?;
        renderer.render_to_texture(list, canvas, size, texture)?;
        if let Some(capture) = capture {
            let pixels = renderer.render(list, canvas, size)?;
            capture.write_bgra(size, pixels.stride(), pixels.pixels())?;
        }
        Ok(())
    })
}

/// # Safety
/// `finished` must remain callable through session destruction. It must return
/// without calling session functions or waiting for the submitting thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_step_async(
    session: Handle,
    tick: u32,
    milliseconds: u32,
    finished: Option<unsafe extern "C" fn(i32, u32)>,
) -> i32 {
    let Some(finished) = finished else {
        return INVALID;
    };
    step_async(
        session,
        tick,
        milliseconds,
        move |status, flags, _| unsafe { finished(status, flags) },
    )
}

/// # Safety
/// `diagnostic` must be writable for `capacity` bytes until `finished` is
/// called. `finished` must remain callable through session destruction.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_step_async_report(
    session: Handle,
    tick: u32,
    milliseconds: u32,
    diagnostic: *mut u8,
    capacity: usize,
    finished: Option<unsafe extern "C" fn(i32, u32, usize)>,
) -> i32 {
    let Some(finished) = finished else {
        return INVALID;
    };
    if diagnostic.is_null() && capacity != 0 {
        return INVALID;
    }
    let address = diagnostic.expose_provenance();
    step_async(
        session,
        tick,
        milliseconds,
        move |status, flags, message| {
            let mut len = capacity.min(message.len());
            while !message.is_char_boundary(len) {
                len -= 1;
            }
            unsafe {
                if len != 0 {
                    ptr::copy_nonoverlapping(
                        message.as_ptr(),
                        ptr::with_exposed_provenance_mut(address),
                        len,
                    );
                }
                finished(status, flags, len);
            }
        },
    )
}
