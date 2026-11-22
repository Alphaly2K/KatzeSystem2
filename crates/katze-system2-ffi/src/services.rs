use super::{ABSENT, Bytes, Failure, FfiResult, HostCallbacks, OK, Status};
use katze_system2::{Error, Result};

mod input;
mod storage;

pub(super) use input::{ConfigureInput, Input};
pub use input::{InputOperation, InputState, KeyBinding};
pub(super) use storage::{Close, Open, ReadAt, Resources, Store};
pub use storage::{Name, OpenRequest, OpenedSource, StoreMetadata, StoreOperation, StoreRequest};

#[derive(Clone, Copy)]
pub(super) struct Host(pub(super) HostCallbacks);

impl Host {
    pub(super) fn new(host: HostCallbacks) -> FfiResult<Self> {
        if host.reserved != 0 {
            return Err(Failure::invalid("Host table reserved field must be zero"));
        }
        if host.open.is_none() || host.read_at.is_none() || host.close.is_none() {
            return Err(Failure::invalid(
                "Host open, read_at and close are required",
            ));
        }
        Ok(Self(host))
    }
}

pub(super) fn callback_status(status: Status, operation: &str) -> Result<bool> {
    match status {
        OK => Ok(true),
        ABSENT => Ok(false),
        status => Err(Error::new(0, format!("Host {operation} returned {status}"))),
    }
}
