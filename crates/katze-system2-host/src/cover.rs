use crate::support;
use std::{
    ffi::{CStr, c_char},
    panic::catch_unwind,
};

type EntrySink = unsafe extern "C" fn(usize, *const u8, usize);
type ImageSink = unsafe extern "C" fn(*const u8, usize, u32, u32);

/// # Safety
/// `path` must be a valid UTF-8 C string. The callback borrows each entry name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_cover_list_v1(
    path: *const c_char,
    sink: Option<EntrySink>,
) -> i32 {
    let Some(sink) = sink else { return 0 };
    if path.is_null() {
        return 0;
    }
    catch_unwind(|| {
        let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
            return 0;
        };
        let Ok(archive) = support::Archive::open(path) else {
            return 0;
        };
        for (index, (name, _, _, len)) in archive.entries().enumerate() {
            if len > 0 && len <= 32 * 1024 * 1024 && name.to_ascii_lowercase().ends_with(".hg3") {
                unsafe { sink(index, name.as_ptr(), name.len()) };
            }
        }
        1
    })
    .unwrap_or(0)
}

/// # Safety
/// `path` must be a valid UTF-8 C string. The callback borrows RGBA8 pixels.
/// A negative entry refers to an unpacked image file.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_cover_decode_v1(
    path: *const c_char,
    entry: i32,
    sink: Option<ImageSink>,
) -> i32 {
    let Some(sink) = sink else { return 0 };
    if path.is_null() {
        return 0;
    }
    catch_unwind(|| {
        let path = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
        let source = if entry < 0 {
            support::open_file(path)?
        } else {
            support::Archive::open(path)
                .ok()?
                .open_index(entry as usize)
                .ok()??
        };
        if source.len().ok()? > 32 * 1024 * 1024 {
            return None;
        }
        let frame = katze_system2::hg3::decode_frame_from(source.as_ref(), None).ok()??;
        let [width, height] = frame.info.size;
        let mut pixels = frame.pixels;
        if pixels.len() > 64 * 1024 * 1024 {
            return None;
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        unsafe { sink(pixels.as_ptr(), pixels.len(), width, height) };
        Some(1)
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}
