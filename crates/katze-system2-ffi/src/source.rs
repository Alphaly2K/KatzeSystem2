use super::{Failure, Status, boundary, check_span, ptr};
use katze_system2::{Result, host::storage::SharedSource};
use std::ffi::c_void;

#[repr(C)]
pub struct SourceReader {
    pub len: u64,
    pub source: *const c_void,
    pub read_at: unsafe extern "C" fn(*const c_void, u64, *mut u8, usize, *mut usize) -> Status,
}

impl SourceReader {
    pub(super) fn new(source: &SharedSource) -> Result<Self> {
        Ok(Self {
            len: source.len()?,
            source: ptr::from_ref(source).cast(),
            read_at: read_input,
        })
    }
}

unsafe extern "C" fn read_input(
    source: *const c_void,
    offset: u64,
    out: *mut u8,
    capacity: usize,
    out_read: *mut usize,
) -> Status {
    boundary(|| {
        let source = source.cast::<SharedSource>();
        check_span(source, 1)?;
        check_span(out_read, 1)?;
        check_span(out, capacity)?;
        unsafe { out_read.write(0) };
        if capacity == 0 {
            return Ok(());
        }
        let source = unsafe { &*source };
        let available = source
            .len()
            .map_err(Failure::runtime)?
            .saturating_sub(offset);
        let length = capacity
            .min(1 << 20)
            .min(available.try_into().unwrap_or(usize::MAX));
        if length == 0 {
            return Ok(());
        }
        let mut buffer = vec![0; length];
        let read = source
            .read_at(offset, &mut buffer)
            .map_err(Failure::runtime)?;
        if read > buffer.len() {
            return Err(Failure::runtime("Resource source returned too many bytes"));
        }
        unsafe {
            ptr::copy_nonoverlapping(buffer.as_ptr(), out, read);
            out_read.write(read);
        }
        Ok(())
    })
}
