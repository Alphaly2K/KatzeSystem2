use std::collections::HashMap;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;

use super::{ABSENT, BUFFER, Bytes, Failure, Handle, OK, Status, boundary, check_span, worker};

#[repr(C)]
pub struct Replacement {
    source: Bytes,
    translation: Bytes,
}

#[repr(C)]
pub struct TranslationApi {
    version: u32,
    size: u32,
    configure: unsafe extern "C" fn(Handle, u32, *const Replacement, usize) -> Status,
    poll: unsafe extern "C" fn(Handle, *mut u64, *mut u8, usize, *mut usize) -> Status,
    complete: unsafe extern "C" fn(Handle, u64, *const Bytes) -> Status,
}

static API: TranslationApi = TranslationApi {
    version: 1,
    size: size_of::<TranslationApi>() as u32,
    configure,
    poll,
    complete,
};

/// Returns the optional translation extension for the native session ABI.
#[unsafe(no_mangle)]
pub extern "C" fn katze_system2_get_translation_api_v1() -> *const TranslationApi {
    &API
}

unsafe fn text(bytes: Bytes) -> super::FfiResult<Arc<str>> {
    if bytes.len > 16 * 1024 {
        return Err(Failure::invalid("Translation text exceeds the byte limit"));
    }
    let bytes = unsafe { super::view(bytes.data, bytes.len)? };
    std::str::from_utf8(bytes)
        .map(Arc::from)
        .map_err(|_| Failure::invalid("Translation text must be UTF-8"))
}

unsafe extern "C" fn configure(
    handle: Handle,
    online: u32,
    entries: *const Replacement,
    count: usize,
) -> Status {
    boundary(|| {
        if online > 1 || count > 262_144 {
            return Err(Failure::invalid("Invalid translation settings"));
        }
        let entries = unsafe { super::view(entries, count)? };
        let mut replacements = HashMap::new();
        let mut total = 0usize;
        for entry in entries {
            total = total
                .saturating_add(entry.source.len)
                .saturating_add(entry.translation.len);
            if total > 64 * 1024 * 1024 {
                return Err(Failure::invalid("Translation table exceeds the byte limit"));
            }
            replacements.insert(unsafe { text(entry.source)? }, unsafe {
                text(entry.translation)?
            });
        }
        worker::call(handle, move |session| {
            session
                .text_translation()
                .configure(online != 0, replacements);
            Ok(())
        })
    })
}

unsafe extern "C" fn poll(
    handle: Handle,
    out_id: *mut u64,
    output: *mut u8,
    capacity: usize,
    written: *mut usize,
) -> Status {
    let mut result = OK;
    let status = boundary(|| {
        check_span(out_id, 1)?;
        check_span(written, 1)?;
        check_span(output, capacity)?;
        let request = worker::call(handle, move |session| {
            let state = session.text_translation();
            let request = state.peek().cloned();
            if request
                .as_ref()
                .is_some_and(|request| request.source.len() <= capacity)
            {
                state.consume();
            }
            Ok(request)
        })?;
        let Some(request) = request else {
            result = ABSENT;
            return Ok(());
        };
        unsafe { written.write(request.source.len()) };
        if capacity < request.source.len() {
            result = BUFFER;
            return Ok(());
        }
        unsafe {
            ptr::copy_nonoverlapping(request.source.as_ptr(), output, request.source.len());
            out_id.write(request.id);
        }
        Ok(())
    });
    if status == OK { result } else { status }
}

unsafe extern "C" fn complete(handle: Handle, id: u64, value: *const Bytes) -> Status {
    let mut applied = false;
    let status = boundary(|| {
        let value = if value.is_null() {
            None
        } else {
            check_span(value, 1)?;
            Some(unsafe { text(value.read())? })
        };
        applied = worker::call(handle, move |session| {
            Ok(session.text_translation().complete(id, value))
        })?;
        Ok(())
    });
    if status == OK && !applied {
        ABSENT
    } else {
        status
    }
}
