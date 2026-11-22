use super::{ABSENT, ERROR, Host, INVALID, OK};
use katze_system2::host::input::{ButtonSource, DeviceBinding, DeviceKeys, WheelButtons};
use katze_system2_ffi::host_types::{InputOperation as Op, InputState, KeyBinding};
use std::{ffi::c_void, slice};

pub(super) struct Device {
    keys: DeviceKeys,
    wheel: WheelButtons,
    wheel_events: u32,
    position: [i32; 2],
    active: bool,
    foreground: bool,
    cursor: u32,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            keys: DeviceKeys::new([DeviceBinding::default(); 80]),
            wheel: WheelButtons::default(),
            wheel_events: 0,
            position: [0, 0],
            active: false,
            foreground: true,
            cursor: 1,
        }
    }
}

pub(super) unsafe extern "C" fn configure(
    context: u64,
    bindings: *const KeyBinding,
    count: usize,
) -> i32 {
    if count != 80 {
        return INVALID;
    }
    let host = unsafe { &mut *(context as *mut Host) };
    let mut table = [DeviceBinding::default(); 80];
    for (out, binding) in table
        .iter_mut()
        .zip(unsafe { slice::from_raw_parts(bindings, count) })
    {
        *out = (*binding).into();
    }
    let Ok(keys) = super::support::input_keys(&table, None) else {
        return ERROR;
    };
    host.input.keys = keys;
    OK
}

pub(super) unsafe extern "C" fn sample(context: u64, operation: u32, out: *mut InputState) -> i32 {
    let (host, out) = unsafe { (&mut *(context as *mut Host), &mut *out) };
    let device = &mut host.input;
    match operation {
        n if n == Op::Poll as u32 || n == Op::ClearTouches as u32 => {}
        n if n == Op::Pointer as u32 => {
            [out.x, out.y] = device.position;
            out.value = u32::from(device.active && device.foreground);
        }
        n if n == Op::Key as u32 => {
            let Ok(key) = device.keys.sample(out.key, out.group, out.repeat != 0) else {
                return ERROR;
            };
            out.value = key.mask;
            out.repeat = key.repeat;
        }
        n if n == Op::TakeWheel as u32 => out.value = std::mem::take(&mut device.wheel_events),
        n if n == Op::Foreground as u32 => out.value = u32::from(device.foreground),
        n if n == Op::Finish as u32 => device.wheel.finish(|code, pressed| {
            device.keys.button(ButtonSource::Mouse, code, pressed);
        }),
        n if n == Op::Commit as u32 => device.keys.commit(),
        n if n == Op::ShowCursor as u32 => device.cursor = out.value,
        n if n == Op::CursorVisible as u32 => out.value = device.cursor,
        n if n == Op::SetPointer as u32 => device.position = [out.x, out.y],
        n if n == Op::ClearKeys as u32 => device.keys.clear_pressed(),
        n if n == Op::CancelWheelRepeat as u32 => device.wheel.cancel_repeat(),
        _ => return ABSENT,
    }
    OK
}

/// # Safety
/// `info` must be a live mount. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_pointer(info: *const c_void, x: i32, y: i32, active: u32) {
    if let Some(host) = unsafe { info.cast_mut().cast::<Host>().as_mut() } {
        host.input.position = [x, y];
        host.input.active = active != 0;
    }
}

/// # Safety
/// `info` must be a live mount. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_button(info: *const c_void, source: u32, code: u32, down: u32) {
    let source = match source {
        0 => ButtonSource::Keyboard,
        1 => ButtonSource::Mouse,
        _ => return,
    };
    if let Some(host) = unsafe { info.cast_mut().cast::<Host>().as_mut() } {
        let device = &mut host.input;
        if !device.foreground || code == 0 || code > 255 {
            return;
        }
        if source == ButtonSource::Mouse && matches!(code, 6 | 7) {
            if down != 0 {
                device.wheel_events = device.wheel_events.wrapping_add(1);
                device.wheel.scroll(code == 6, |code, pressed| {
                    device.keys.button(source, code, pressed);
                });
            }
        } else {
            device.keys.button(source, code, down);
        }
    }
}

/// # Safety
/// `info` must be a live mount. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_focus(info: *const c_void, focused: u32) {
    if let Some(host) = unsafe { info.cast_mut().cast::<Host>().as_mut() } {
        let device = &mut host.input;
        device.foreground = focused != 0;
        if !device.foreground {
            device.keys.clear_pressed();
            device.wheel = WheelButtons::default();
            device.wheel_events = 0;
        }
    }
}
