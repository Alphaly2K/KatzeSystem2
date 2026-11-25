use super::{Bytes, Host, bytes};
use std::{ffi::c_void, mem, slice};

unsafe extern "C" fn capture(context: u64, encoding: u32, text: Bytes) {
    let host = unsafe { &mut *(context as *mut Host) };
    let message = match encoding {
        1 => host
            .game
            .router
            .script_encoding
            .decode_without_bom_handling(unsafe { bytes(text) })
            .0
            .into_owned(),
        2 => {
            let units = if text.len == 0 {
                &[]
            } else {
                unsafe { slice::from_raw_parts(text.data.cast::<u16>(), text.len / 2) }
            };
            String::from_utf16_lossy(units)
        }
        _ => return,
    };
    host.script_messages.push(message);
}

/// # Safety
/// Call on a live mount before creating its session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_enable_script_messages(info: *const c_void) {
    if let Some(host) = unsafe { info.cast_mut().cast::<Host>().as_mut() } {
        host.system_callbacks
            .set_script_message(info as u64, capture);
    }
}

/// # Safety
/// Call on a live mount between session operations or after destroy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_drain_script_messages(
    info: *const c_void,
    report: Option<unsafe extern "C" fn(*const u8, usize)>,
) {
    if let (Some(host), Some(report)) = (unsafe { info.cast_mut().cast::<Host>().as_mut() }, report)
    {
        for message in mem::take(&mut host.script_messages) {
            unsafe { report(message.as_ptr(), message.len()) };
        }
    }
}
