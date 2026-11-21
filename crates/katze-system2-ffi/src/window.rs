use super::{Failure, FfiResult, OK, Status, read_info};
use katze_system2::{
    Error, Result,
    host::{graphics::Rect, platform::WindowServices},
};

const CONTENT: u32 = 1;
const MODE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct State {
    struct_size: u32,
    flags: u32,
    content_rect: [i32; 4],
    mode: u32,
}

impl State {
    pub(super) fn decode(self) -> FfiResult<(Option<Rect>, Option<u32>)> {
        if self.flags & !(CONTENT | MODE) != 0 {
            return Err(Failure::invalid("Unknown window state flags"));
        }
        let content = if self.flags & CONTENT != 0 {
            let [left, top, right, bottom] = self.content_rect;
            if right < left || bottom < top {
                return Err(Failure::invalid("Invalid window content rectangle"));
            }
            Some(Rect {
                left,
                top,
                right,
                bottom,
            })
        } else {
            None
        };
        Ok((content, (self.flags & MODE != 0).then_some(self.mode)))
    }
}

type ToggleFullscreen = unsafe extern "C" fn(u64, *mut u32) -> Status;
type WindowOperation = unsafe extern "C" fn(u64) -> Status;
type ConfirmClose = unsafe extern "C" fn(u64) -> u32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WindowHostCallbacks {
    struct_size: u32,
    reserved: u32,
    context: u64,
    toggle_fullscreen: Option<ToggleFullscreen>,
    minimize: Option<WindowOperation>,
    confirm_close: Option<ConfirmClose>,
    raise: Option<WindowOperation>,
}

#[derive(Clone, Copy)]
pub(super) struct Services {
    context: u64,
    toggle_fullscreen: ToggleFullscreen,
    minimize: WindowOperation,
    confirm_close: ConfirmClose,
    raise: Option<WindowOperation>,
}

impl Services {
    pub(super) unsafe fn read(info: *const WindowHostCallbacks) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("Window host reserved field must be zero"));
        }
        let (Some(toggle_fullscreen), Some(minimize), Some(confirm_close)) =
            (info.toggle_fullscreen, info.minimize, info.confirm_close)
        else {
            return Err(Failure::invalid("Window host callbacks are required"));
        };
        Ok(Self {
            context: info.context,
            toggle_fullscreen,
            minimize,
            confirm_close,
            raise: info.raise,
        })
    }
}

impl WindowServices for Services {
    fn toggle_fullscreen(&mut self) -> Result<bool> {
        let mut fullscreen = 0;
        let status = unsafe { (self.toggle_fullscreen)(self.context, &mut fullscreen) };
        check_status(status, "toggle fullscreen")?;
        Ok(fullscreen != 0)
    }

    fn minimize(&mut self) -> Result<()> {
        let status = unsafe { (self.minimize)(self.context) };
        check_status(status, "minimize")
    }

    fn raise(&mut self) -> Result<()> {
        if let Some(raise) = self.raise {
            check_status(unsafe { raise(self.context) }, "raise window")?;
        }
        Ok(())
    }

    fn confirm_close(&mut self) -> bool {
        unsafe { (self.confirm_close)(self.context) != 0 }
    }
}

fn check_status(status: Status, operation: &str) -> Result<()> {
    if status == OK {
        Ok(())
    } else {
        Err(Error::new(0, format!("Host {operation} returned {status}")))
    }
}
