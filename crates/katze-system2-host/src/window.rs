use super::{ABSENT, Host, OK};
use katze_system2_ffi::host_types::WindowHostCallbacks;
use std::ffi::c_void;

pub(super) fn callbacks() -> WindowHostCallbacks {
    WindowHostCallbacks {
        struct_size: size_of::<WindowHostCallbacks>() as u32,
        reserved: 0,
        context: 0,
        toggle_fullscreen: Some(toggle_fullscreen),
        minimize: Some(minimize),
        confirm_close: None,
        raise: None,
        open_system_properties: None,
        rebuild_menu: None,
        menu_item: None,
    }
}

unsafe extern "C" fn toggle_fullscreen(context: u64, _: *mut u32) -> i32 {
    let host = unsafe { &mut *(context as *mut Host) };
    host.window_actions.push_back(1);
    // The shell confirms the actual state after applying the request.
    ABSENT
}

unsafe extern "C" fn minimize(context: u64) -> i32 {
    let host = unsafe { &mut *(context as *mut Host) };
    host.window_actions.push_back(2);
    OK
}

/// # Safety
/// `info` must be a live mount. Call between session operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_take_window_action(info: *const c_void) -> u32 {
    unsafe { info.cast_mut().cast::<Host>().as_mut() }
        .and_then(|host| host.window_actions.pop_front())
        .unwrap_or(0)
}
