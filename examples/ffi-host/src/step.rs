use super::INVALID;
use katze_system2_ffi::{Handle, step_async};
use std::ptr;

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
