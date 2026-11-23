mod attribute;

use super::{ABSENT, Bytes, Failure, FfiResult, OK, Status, read_info, source::SourceReader, view};
use katze_system2::{
    Error, Result,
    host::{
        graphics::Surface,
        model::{
            LipSyncTrack, MAX_BODY_OPTIONS_BYTES, MAX_CURRENT_DIFFERENCES_BYTES,
            ModelDifferenceScale, ModelFrame, ModelPlayer, ModelSelection, ModelServices,
            ModelSetting,
        },
        resources::ResourceServices,
        storage::SharedSource,
    },
};
use std::sync::Arc;

#[repr(C)]
pub struct Input {
    psz: SourceReader,
    initial_motion: Bytes,
    expression_table: Bytes,
    body_table: Bytes,
    options: Bytes,
    transition: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Output {
    size: [u32; 2],
    origin: [i32; 2],
    bgra: Bytes,
}

pub type Open = unsafe extern "C" fn(u64, *const Input, *mut u64) -> Status;
pub type SetOptions = unsafe extern "C" fn(u64, u64, Bytes, u32) -> Status;
pub type SetMode = unsafe extern "C" fn(u64, u64, u32) -> Status;
pub type SetTone = unsafe extern "C" fn(u64, u64, *const u32) -> Status;
pub type Frame = unsafe extern "C" fn(u64, u64, u32, u32, *mut Output) -> Status;
pub type Close = unsafe extern "C" fn(u64, u64);

type DefaultBodyOptions = unsafe extern "C" fn(u64, u64, *mut Bytes) -> Status;
type GetSetting = unsafe extern "C" fn(u64, u32, Bytes, *mut i32) -> Status;
type SetSetting = unsafe extern "C" fn(u64, u32, Bytes, i32) -> Status;
type ResetSettings = unsafe extern "C" fn(u64) -> Status;
type ActionControl = unsafe extern "C" fn(u64, u64) -> Status;
type ResetView = unsafe extern "C" fn(u64, u32, u32) -> Status;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModelHostCallbacks {
    struct_size: u32,
    reserved: u32,
    context: u64,
    open: Option<Open>,
    set_options: Option<SetOptions>,
    set_body_options: Option<unsafe extern "C" fn(u64, u64, Bytes) -> Status>,
    set_effects_mode: Option<SetMode>,
    set_tone: Option<SetTone>,
    effects_active: Option<SetMode>,
    frame: Option<Frame>,
    close: Option<Close>,
    default_body_options: Option<DefaultBodyOptions>,
    get_setting: Option<GetSetting>,
    set_setting: Option<SetSetting>,
    reset_settings: Option<ResetSettings>,
    reset_view: Option<ResetView>,
    clear_actions: Option<ActionControl>,
    advance_action: Option<ActionControl>,
    start_action: Option<unsafe extern "C" fn(u64, u64, Bytes) -> Status>,
    action_active: Option<ActionControl>,
    attribute: Option<unsafe extern "C" fn(u64, u64, u32, *mut i32) -> Status>,
    set_differences: Option<SetOptions>,
    current_differences: Option<unsafe extern "C" fn(u64, u64, *mut Bytes) -> Status>,
    set_difference_scale: Option<unsafe extern "C" fn(u64, u64, u32, Bytes, f32) -> Status>,
    clear_effects: Option<ActionControl>,
    update_lip_sync: Option<unsafe extern "C" fn(u64, u64, u32, *const u32, usize) -> Status>,
    start_lip_track: Option<unsafe extern "C" fn(u64, u64, u32, Bytes, u32) -> Status>,
    set_feature_mode: Option<unsafe extern "C" fn(u64, u64, u32, u32) -> Status>,
    set_waiting_motion: Option<unsafe extern "C" fn(u64, u64, Bytes) -> Status>,
    set_inertia_group: Option<unsafe extern "C" fn(u64, u64, Bytes, u32) -> Status>,
    refresh_effects: Option<unsafe extern "C" fn(u64) -> Status>,
    start_fade: Option<SetMode>,
    set_color_filter: Option<SetMode>,
    seek_lip_track: Option<SetMode>,
    set_plane_position: Option<unsafe extern "C" fn(u64, u64, f32, f32) -> Status>,
}

#[derive(Clone, Copy)]
pub(super) struct Services {
    callbacks: ModelHostCallbacks,
    open: Open,
    frame: Frame,
    close: Close,
}

impl Services {
    pub(super) unsafe fn read(info: *const ModelHostCallbacks) -> FfiResult<Self> {
        let callbacks = unsafe { read_info(info)? };
        if callbacks.reserved != 0 {
            return Err(Failure::invalid("Model host reserved field must be zero"));
        }
        let (Some(open), Some(frame), Some(close)) =
            (callbacks.open, callbacks.frame, callbacks.close)
        else {
            return Err(Failure::invalid(
                "Model host open, frame and close callbacks are required",
            ));
        };
        Ok(Self {
            callbacks,
            open,
            frame,
            close,
        })
    }
}

impl ModelServices for Services {
    fn get_setting(&mut self, setting: ModelSetting, group: &[u8]) -> Result<Option<i32>> {
        let Some(get) = self.callbacks.get_setting else {
            return Ok(None);
        };
        let mut value = 0;
        let status = unsafe {
            get(
                self.callbacks.context,
                setting as u32,
                Bytes::of(group),
                &mut value,
            )
        };
        Ok(available(status, "get setting")?.then_some(value))
    }

    fn set_setting(&mut self, setting: ModelSetting, group: &[u8], value: i32) -> Result<()> {
        if let Some(set) = self.callbacks.set_setting {
            let status = unsafe {
                set(
                    self.callbacks.context,
                    setting as u32,
                    Bytes::of(group),
                    value,
                )
            };
            available(status, "set setting")?;
        }
        Ok(())
    }

    fn reset_settings(&mut self) -> Result<()> {
        if let Some(reset) = self.callbacks.reset_settings {
            available(unsafe { reset(self.callbacks.context) }, "reset settings")?;
        }
        Ok(())
    }

    fn refresh_effects(&mut self) -> Result<()> {
        if let Some(refresh) = self.callbacks.refresh_effects {
            available(
                unsafe { refresh(self.callbacks.context) },
                "refresh model effects",
            )?;
        }
        Ok(())
    }

    fn reset_view(&mut self, [width, height]: [u32; 2]) -> Result<()> {
        if let Some(reset) = self.callbacks.reset_view {
            available(
                unsafe { reset(self.callbacks.context, width, height) },
                "reset view",
            )?;
        }
        Ok(())
    }

    fn open_for_plane(
        &mut self,
        spec: &[u8],
        transition: bool,
        resources: Option<&mut dyn ResourceServices>,
    ) -> Result<Option<Box<dyn ModelPlayer>>> {
        let Some(resources) = resources else {
            return Ok(None);
        };
        let Some(selection) = ModelSelection::parse(spec) else {
            return Ok(None);
        };
        let Some(source) = selection.open(resources)? else {
            return Ok(None);
        };
        let [expression, body] = source.read_difference_tables(resources)?;
        let attributes = if self.callbacks.attribute.is_none() {
            Some(attribute::Attributes::read(&expression, resources)?)
        } else {
            None
        };
        let psz = Box::new(source.psz);
        let input = Input {
            psz: SourceReader::new(&psz)?,
            initial_motion: Bytes::of(source.initial_motion.as_deref().unwrap_or_default()),
            expression_table: Bytes::of(&expression),
            body_table: Bytes::of(&body),
            options: Bytes::of(selection.options),
            transition: u32::from(transition),
        };
        let mut token = 0;
        let status = unsafe { (self.open)(self.callbacks.context, &input, &mut token) };
        if !available(status, "open")? {
            return Ok(None);
        }
        Ok(Some(Box::new(Player {
            services: *self,
            token,
            attributes,
            _psz: psz,
        })))
    }
}

struct Player {
    services: Services,
    token: u64,
    attributes: Option<attribute::Attributes>,
    _psz: Box<SharedSource>,
}

impl ModelPlayer for Player {
    fn start_fade(&mut self, duration_ms: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(start) = callbacks.start_fade {
            let status = unsafe { start(callbacks.context, self.token, duration_ms) };
            available(status, "start model fade")?;
        }
        Ok(())
    }

    fn set_inertia_group(&mut self, group: Option<&[u8]>, mode: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.set_inertia_group {
            let group = group.map(Bytes::of).unwrap_or_default();
            let status = unsafe { callback(callbacks.context, self.token, group, mode) };
            available(status, "set model inertia group")?;
        }
        Ok(())
    }

    fn set_waiting_motion(&mut self, name: Option<&[u8]>) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.set_waiting_motion {
            let name = name.map(Bytes::of).unwrap_or_default();
            let status = unsafe { callback(callbacks.context, self.token, name) };
            available(status, "set waiting motion")?;
        }
        Ok(())
    }

    fn set_feature_mode(&mut self, feature: ModelSetting, mode: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.set_feature_mode {
            let status = unsafe { callback(callbacks.context, self.token, feature as u32, mode) };
            available(status, "set model feature mode")?;
        }
        Ok(())
    }

    fn start_lip_track(
        &mut self,
        kind: LipSyncTrack,
        data: &[u8],
        started_ms: u32,
    ) -> Result<bool> {
        let callbacks = self.services.callbacks;
        let (Some(callback), Some(_)) = (callbacks.start_lip_track, callbacks.update_lip_sync)
        else {
            return Ok(false);
        };
        let status = unsafe {
            callback(
                callbacks.context,
                self.token,
                kind as u32,
                Bytes::of(data),
                started_ms,
            )
        };
        available(status, "start lip track")
    }

    fn seek_lip_track(&mut self, tick: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.seek_lip_track {
            available(
                unsafe { callback(callbacks.context, self.token, tick) },
                "seek lip track",
            )?;
        }
        Ok(())
    }

    fn update_lip_sync(&mut self, levels: Option<&[u32]>) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.update_lip_sync {
            let (values, count) = levels.map_or((std::ptr::null(), 0), |levels| {
                (levels.as_ptr(), levels.len())
            });
            let status = unsafe {
                callback(
                    callbacks.context,
                    self.token,
                    u32::from(levels.is_some()),
                    values,
                    count,
                )
            };
            available(status, "update lip sync")?;
        }
        Ok(())
    }

    fn set_difference_scale(
        &mut self,
        scale: ModelDifferenceScale,
        parameter: Option<&[u8]>,
        multiplier: f32,
    ) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.set_difference_scale {
            let status = unsafe {
                callback(
                    callbacks.context,
                    self.token,
                    scale as u32,
                    parameter.map(Bytes::of).unwrap_or_default(),
                    multiplier,
                )
            };
            available(status, "scale differences")?;
        }
        Ok(())
    }

    fn set_differences(&mut self, keys: &[u8], mode: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.set_differences {
            let status = unsafe { callback(callbacks.context, self.token, Bytes::of(keys), mode) };
            available(status, "set differences")?;
        }
        Ok(())
    }

    fn current_differences(&mut self) -> Result<Vec<u8>> {
        let callbacks = self.services.callbacks;
        let Some(callback) = callbacks.current_differences else {
            return Ok(Vec::new());
        };
        let mut output = Bytes::default();
        let status = unsafe { callback(callbacks.context, self.token, &mut output) };
        if !available(status, "current differences")? {
            return Ok(Vec::new());
        }
        if output.len > MAX_CURRENT_DIFFERENCES_BYTES {
            return Err(Error::new(0, "Host model current differences are too long"));
        }
        unsafe { output.copy() }
            .map_err(|_| Error::new(0, "Invalid host model current differences"))
    }

    fn attribute(&mut self, index: u32) -> Result<Option<[i32; 3]>> {
        if let Some(callback) = self.services.callbacks.attribute {
            let mut values = [0; 3];
            let status = unsafe {
                callback(
                    self.services.callbacks.context,
                    self.token,
                    index,
                    values.as_mut_ptr(),
                )
            };
            return Ok(available(status, "query attribute")?.then_some(values));
        }
        Ok(self.attributes.as_ref().and_then(|table| table.get(index)))
    }

    fn start_action(&mut self, name: &[u8]) -> Result<()> {
        if let Some(callback) = self.services.callbacks.start_action {
            available(
                unsafe { callback(self.services.callbacks.context, self.token, Bytes::of(name)) },
                "start action",
            )?;
        }
        Ok(())
    }

    fn action_active(&mut self) -> Result<bool> {
        match self.services.callbacks.action_active {
            Some(callback) => available(
                unsafe { callback(self.services.callbacks.context, self.token) },
                "query action",
            ),
            None => Ok(false),
        }
    }

    fn clear_actions(&mut self) -> Result<()> {
        if let Some(callback) = self.services.callbacks.clear_actions {
            available(
                unsafe { callback(self.services.callbacks.context, self.token) },
                "clear actions",
            )?;
        }
        Ok(())
    }

    fn advance_action(&mut self) -> Result<()> {
        if let Some(callback) = self.services.callbacks.advance_action {
            available(
                unsafe { callback(self.services.callbacks.context, self.token) },
                "advance action",
            )?;
        }
        Ok(())
    }

    fn set_options(&mut self, options: &[u8]) -> Result<bool> {
        self.set_selection_options(options, true)
    }

    fn set_selection_options(&mut self, options: &[u8], transition: bool) -> Result<bool> {
        let callbacks = self.services.callbacks;
        let Some(set_options) = callbacks.set_options else {
            return Ok(false);
        };
        available(
            unsafe {
                set_options(
                    callbacks.context,
                    self.token,
                    Bytes::of(options),
                    u32::from(transition),
                )
            },
            "set options",
        )
    }

    fn default_body_options(&mut self) -> Result<Vec<u8>> {
        let Some(callback) = self.services.callbacks.default_body_options else {
            return Ok(Vec::new());
        };
        let mut output = Bytes::default();
        let status = unsafe { callback(self.services.callbacks.context, self.token, &mut output) };
        if !available(status, "default body options")? {
            return Ok(Vec::new());
        }
        if output.len > MAX_BODY_OPTIONS_BYTES {
            return Err(Error::new(
                0,
                "Host model default body options are too long",
            ));
        }
        unsafe { output.copy() }
            .map_err(|_| Error::new(0, "Invalid host model default body options"))
    }

    fn set_body_options(&mut self, options: &[u8]) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(set_body_options) = callbacks.set_body_options {
            let status =
                unsafe { set_body_options(callbacks.context, self.token, Bytes::of(options)) };
            require_ok(status, "set body options")?;
        }
        Ok(())
    }

    fn set_effects_mode(&mut self, mode: u32) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(set_effects_mode) = callbacks.set_effects_mode {
            let status = unsafe { set_effects_mode(callbacks.context, self.token, mode) };
            require_ok(status, "set effects mode")?;
        }
        Ok(())
    }

    fn clear_effects(&mut self) -> Result<()> {
        let callbacks = self.services.callbacks;
        if let Some(callback) = callbacks.clear_effects {
            available(
                unsafe { callback(callbacks.context, self.token) },
                "clear effects",
            )?;
        }
        Ok(())
    }

    fn set_color_filter(&mut self, mode: u32) -> Result<bool> {
        let callbacks = self.services.callbacks;
        let Some(set_filter) = callbacks.set_color_filter else {
            return Ok(false);
        };
        available(
            unsafe { set_filter(callbacks.context, self.token, mode) },
            "set model color filter",
        )
    }

    fn set_tone(&mut self, rgb: [u32; 3]) -> Result<bool> {
        let callbacks = self.services.callbacks;
        let Some(set_tone) = callbacks.set_tone else {
            return Ok(false);
        };
        available(
            unsafe { set_tone(callbacks.context, self.token, rgb.as_ptr()) },
            "set tone",
        )
    }

    fn effects_active(&mut self, time: u32) -> Result<bool> {
        let callbacks = self.services.callbacks;
        let Some(effects_active) = callbacks.effects_active else {
            return Ok(false);
        };
        available(
            unsafe { effects_active(callbacks.context, self.token, time) },
            "check effects",
        )
    }

    fn frame(&mut self, time: u32, task_tick: u32, [x, y]: [f32; 2]) -> Result<Option<ModelFrame>> {
        let callbacks = self.services.callbacks;
        if let Some(position) = callbacks.set_plane_position {
            let status = unsafe { position(callbacks.context, self.token, x, y) };
            available(status, "set model plane position")?;
        }
        let mut output = Output::default();
        let status = unsafe {
            (self.services.frame)(
                self.services.callbacks.context,
                self.token,
                time,
                task_tick,
                &mut output,
            )
        };
        if !available(status, "frame")? {
            return Ok(None);
        }
        let [width, height] = output.size.map(|value| value as usize);
        let length = width.checked_mul(height).and_then(|n| n.checked_mul(4));
        if length != Some(output.bgra.len) || !(1..=256 * 1024 * 1024).contains(&output.bgra.len) {
            return Err(Error::new(0, "Invalid host model frame size"));
        }
        let pixels = unsafe { view(output.bgra.data, output.bgra.len) }
            .map_err(|_| Error::new(0, "Invalid host model BGRA buffer"))?;
        Ok(Some(ModelFrame {
            pixels: Arc::new(Surface::from_bgra(output.size, pixels.to_vec())?),
            origin: output.origin,
        }))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe { (self.services.close)(self.services.callbacks.context, self.token) };
    }
}

fn available(status: Status, operation: &str) -> Result<bool> {
    if status == ABSENT {
        return Ok(false);
    }
    require_ok(status, operation)?;
    Ok(true)
}

fn require_ok(status: Status, operation: &str) -> Result<()> {
    if status != OK {
        return Err(Error::new(
            0,
            format!("Host model {operation} returned {status}"),
        ));
    }
    Ok(())
}
