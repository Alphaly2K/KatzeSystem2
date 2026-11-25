use std::ffi::{c_char, c_void};
use std::mem::size_of;

use katze_system2_ffi::host_types::{ModelHostCallbacks, MovieHostCallbacks};

use crate::{frames, input, script_log, window};

pub type Mount = *const c_void;
type ScriptMessage = unsafe extern "C" fn(*const u8, usize);
type StepComplete = unsafe extern "C" fn(i32, u32);
type StepReport = unsafe extern "C" fn(i32, u32, usize);
type PresentReport = unsafe extern "C" fn(i32, usize);
type PresentComplete = unsafe extern "C" fn(i32);
type MixStereo = unsafe extern "C" fn(u64, u32, *mut f32, usize) -> i32;

#[repr(C)]
pub struct GameHostApiV1 {
    pub struct_size: u32,
    pub abi_version: u32,
    pub magic: u64,
    pub mount: unsafe extern "C" fn(*const c_char, *const c_char, *const c_char) -> Mount,
    pub unmount: unsafe extern "C" fn(Mount) -> usize,
    pub set_movie_host: unsafe extern "C" fn(Mount, *const MovieHostCallbacks) -> i32,
    pub set_model_host: unsafe extern "C" fn(Mount, *const ModelHostCallbacks) -> i32,
    pub enable_script_messages: unsafe extern "C" fn(Mount),
    pub drain_script_messages: unsafe extern "C" fn(Mount, Option<ScriptMessage>),
    pub pixels: unsafe extern "C" fn(Mount, *mut u8, usize) -> usize,
    pub pointer: unsafe extern "C" fn(Mount, i32, i32, u32),
    pub button: unsafe extern "C" fn(Mount, u32, u32, u32),
    pub focus: unsafe extern "C" fn(Mount, u32),
    pub take_window_action: unsafe extern "C" fn(Mount) -> u32,
    pub step_async: unsafe extern "C" fn(u64, u32, u32, Option<StepComplete>) -> i32,
    pub step_async_report:
        unsafe extern "C" fn(u64, u32, u32, *mut u8, usize, Option<StepReport>) -> i32,
    pub present_async_report:
        unsafe extern "C" fn(u64, *mut u8, usize, Option<PresentReport>) -> i32,
    pub attach_surface: Option<unsafe extern "C" fn(Mount, *mut c_void, u32, u32) -> i32>,
    pub present_surface: Option<unsafe extern "C" fn(Mount, u64) -> i32>,
    pub present_surface_async:
        Option<unsafe extern "C" fn(Mount, u64, Option<PresentComplete>) -> i32>,
    pub audio_start: Option<unsafe extern "C" fn(u64, Option<MixStereo>) -> *mut c_void>,
    pub audio_stop: Option<unsafe extern "C" fn(*mut c_void)>,
}

static API: GameHostApiV1 = GameHostApiV1 {
    struct_size: size_of::<GameHostApiV1>() as u32,
    abi_version: 1,
    magic: u64::from_le_bytes(*b"KATZHOST"),
    mount: crate::katze_game_mount,
    unmount: crate::katze_game_unmount,
    set_movie_host: crate::katze_game_set_movie_host,
    set_model_host: crate::katze_game_set_model_host,
    enable_script_messages: script_log::katze_game_enable_script_messages,
    drain_script_messages: script_log::katze_game_drain_script_messages,
    pixels: crate::katze_game_pixels,
    pointer: input::katze_game_pointer,
    button: input::katze_game_button,
    focus: input::katze_game_focus,
    take_window_action: window::katze_game_take_window_action,
    step_async: frames::katze_game_step_async,
    step_async_report: frames::katze_game_step_async_report,
    present_async_report: frames::katze_game_present_async_report,
    #[cfg(target_os = "macos")]
    attach_surface: Some(crate::metal::katze_game_attach_surface),
    #[cfg(not(target_os = "macos"))]
    attach_surface: None,
    #[cfg(target_os = "macos")]
    present_surface: Some(crate::metal::katze_game_present_surface),
    #[cfg(not(target_os = "macos"))]
    present_surface: None,
    #[cfg(target_os = "macos")]
    present_surface_async: Some(crate::metal::katze_game_present_surface_async),
    #[cfg(not(target_os = "macos"))]
    present_surface_async: None,
    #[cfg(feature = "device-audio")]
    audio_start: Some(crate::audio::katze_game_audio_start),
    #[cfg(not(feature = "device-audio"))]
    audio_start: None,
    #[cfg(feature = "device-audio")]
    audio_stop: Some(crate::audio::katze_game_audio_stop),
    #[cfg(not(feature = "device-audio"))]
    audio_stop: None,
};

/// # Safety
/// A non-null `out_size` must be writable for one `usize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_get_api_v1(out_size: *mut usize) -> *const GameHostApiV1 {
    if !out_size.is_null() {
        unsafe { out_size.write(size_of::<GameHostApiV1>()) };
    }
    &API
}
