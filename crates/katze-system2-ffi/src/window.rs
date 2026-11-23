use super::{Failure, FfiResult, Status, read_info, services::callback_status};
use katze_system2::{
    Result,
    host::{
        graphics::Rect,
        platform::{
            MenuItemRequest, WindowAction, WindowPreferences, WindowRequest, WindowServices,
        },
    },
};

const CONTENT: u32 = 1;
const MODE: u32 = 2;
const FULLSCREEN: u32 = 4;

#[repr(C)]
pub struct Preferences {
    window_size: [u32; 2],
    fullscreen_size: [u32; 2],
    fullscreen: u32,
}

impl From<WindowPreferences> for Preferences {
    fn from(value: WindowPreferences) -> Self {
        Self {
            window_size: value.window_size,
            fullscreen_size: value.fullscreen_size,
            fullscreen: u32::from(value.fullscreen),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct State {
    struct_size: u32,
    flags: u32,
    content_rect: [i32; 4],
    mode: u32,
    fullscreen: u32,
}

impl State {
    pub(super) fn decode(self) -> FfiResult<(Option<Rect>, Option<u32>, Option<bool>)> {
        if self.flags & !(CONTENT | MODE | FULLSCREEN) != 0 {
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
        Ok((
            content,
            (self.flags & MODE != 0).then_some(self.mode),
            (self.flags & FULLSCREEN != 0).then_some(self.fullscreen != 0),
        ))
    }
}

type ToggleFullscreen = unsafe extern "C" fn(u64, *mut u32) -> Status;
type WindowOperation = unsafe extern "C" fn(u64) -> Status;
type ConfirmClose = unsafe extern "C" fn(u64) -> u32;
type OpenSystemProperties = unsafe extern "C" fn(u64, u32);
type RebuildMenu = unsafe extern "C" fn(u64, u32, u32);
type MenuItem = unsafe extern "C" fn(u64, u32, u32, u32);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WindowHostCallbacks {
    pub struct_size: u32,
    pub reserved: u32,
    pub context: u64,
    pub toggle_fullscreen: Option<ToggleFullscreen>,
    pub minimize: Option<WindowOperation>,
    pub confirm_close: Option<ConfirmClose>,
    pub raise: Option<WindowOperation>,
    pub open_system_properties: Option<OpenSystemProperties>,
    pub rebuild_menu: Option<RebuildMenu>,
    pub menu_item: Option<MenuItem>,
}

#[derive(Clone, Copy)]
pub(super) struct Services {
    context: u64,
    fullscreen: bool,
    toggle_fullscreen: Option<ToggleFullscreen>,
    minimize: Option<WindowOperation>,
    confirm_close: Option<ConfirmClose>,
    raise: Option<WindowOperation>,
    open_system_properties: Option<OpenSystemProperties>,
    rebuild_menu: Option<RebuildMenu>,
    menu_item: Option<MenuItem>,
}

impl Services {
    pub(super) unsafe fn read(info: *const WindowHostCallbacks) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("Window host reserved field must be zero"));
        }
        Ok(Self {
            context: info.context,
            fullscreen: false,
            toggle_fullscreen: info.toggle_fullscreen,
            minimize: info.minimize,
            confirm_close: info.confirm_close,
            raise: info.raise,
            open_system_properties: info.open_system_properties,
            rebuild_menu: info.rebuild_menu,
            menu_item: info.menu_item,
        })
    }

    pub(super) fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub(super) fn dispatch_notifications(
        &self,
        requests: Vec<WindowRequest>,
        menu_items: Vec<MenuItemRequest>,
        debug_mode: u32,
    ) {
        for request in requests {
            match request.action {
                WindowAction::OpenSystemProperties => {
                    if let Some(open) = self.open_system_properties {
                        unsafe { open(self.context, request.task_id) };
                    }
                }
                WindowAction::RebuildMenu => {
                    if let Some(rebuild) = self.rebuild_menu {
                        unsafe { rebuild(self.context, request.task_id, debug_mode) };
                    }
                }
                _ => (),
            }
        }
        if let Some(menu_item) = self.menu_item {
            for request in menu_items {
                unsafe {
                    menu_item(
                        self.context,
                        request.task_id,
                        request.command_id,
                        request.value,
                    )
                };
            }
        }
    }
}

impl WindowServices for Services {
    fn toggle_fullscreen(&mut self) -> Result<bool> {
        if let Some(toggle) = self.toggle_fullscreen {
            let mut fullscreen = u32::from(self.fullscreen);
            let status = unsafe { toggle(self.context, &mut fullscreen) };
            if callback_status(status, "toggle fullscreen")? {
                self.fullscreen = fullscreen != 0;
            }
        }
        Ok(self.fullscreen)
    }

    fn minimize(&mut self) -> Result<()> {
        if let Some(minimize) = self.minimize {
            callback_status(unsafe { minimize(self.context) }, "minimize")?;
        }
        Ok(())
    }

    fn raise(&mut self) -> Result<()> {
        if let Some(raise) = self.raise {
            callback_status(unsafe { raise(self.context) }, "raise window")?;
        }
        Ok(())
    }

    fn confirm_close(&mut self) -> bool {
        self.confirm_close
            .is_some_and(|confirm| unsafe { confirm(self.context) != 0 })
    }
}
