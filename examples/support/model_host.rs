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
use std::{
    cell::RefCell,
    ffi::OsString,
    io::{self, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    rc::Rc,
    sync::Arc,
};

const MODEL_LIMIT: usize = 128 * 1024 * 1024;
const FRAME_LIMIT: usize = 64 * 1024 * 1024;

const BODY_OPTIONS: u16 = 1;
const EFFECTS_MODE: u16 = 2;
const TONE: u16 = 4;
const EFFECTS_ACTIVE: u16 = 8;
const DEFAULT_BODY_OPTIONS: u16 = 16;
const CONFIGURATION: u16 = 32;
const LOAD_TRANSITIONS: u16 = 64;
const ACTION_CONTROL: u16 = 128;
const DIFFERENCE_CONTROL: u16 = 256;
const LIP_SYNC: u16 = 512;
const LIP_TRACK: u16 = 1024;
const FEATURE_MODE: u16 = 2048;
const WAITING_MOTION: u16 = 4096;
const INERTIA_GROUP: u16 = 8192;
const FADE: u16 = 16384;
const COLOR_FILTER: u16 = 32768;

#[derive(Default)]
struct Configuration {
    overrides: Vec<Setting>,
    settings_revision: u64,
    view: Option<[u32; 2]>,
    view_revision: u64,
}

struct Setting {
    key: ModelSetting,
    group: Vec<u8>,
    value: i32,
}

pub(super) struct ModelHost {
    executable: OsString,
    configuration: Rc<RefCell<Configuration>>,
}

impl ModelHost {
    pub(super) fn configured() -> Option<Self> {
        std::env::var_os("KATZE_MODEL_HOST").map(|executable| Self {
            executable,
            configuration: Rc::default(),
        })
    }
}

impl ModelServices for ModelHost {
    fn get_setting(&mut self, key: ModelSetting, group: &[u8]) -> Result<Option<i32>> {
        let config = self.configuration.borrow();
        let value = config
            .overrides
            .iter()
            .find(|s| s.key == key && s.group == group);
        Ok(Some(value.map_or_else(
            || match key {
                ModelSetting::Fade | ModelSetting::Interleave => 0,
                ModelSetting::InertiaLevel => 100,
                _ => 1,
            },
            |s| s.value,
        )))
    }

    fn set_setting(&mut self, key: ModelSetting, group: &[u8], value: i32) -> Result<()> {
        let mut config = self.configuration.borrow_mut();
        if let Some(setting) = config
            .overrides
            .iter_mut()
            .find(|s| s.key == key && s.group == group)
        {
            if setting.value == value {
                return Ok(());
            }
            setting.value = value;
        } else {
            config.overrides.push(Setting {
                key,
                group: group.to_vec(),
                value,
            });
        }
        config.settings_revision += 1;
        Ok(())
    }

    fn reset_settings(&mut self) -> Result<()> {
        let mut config = self.configuration.borrow_mut();
        config.overrides.clear();
        config.settings_revision += 1;
        Ok(())
    }

    fn refresh_effects(&mut self) -> Result<()> {
        self.configuration.borrow_mut().settings_revision += 1;
        Ok(())
    }

    fn reset_view(&mut self, size: [u32; 2]) -> Result<()> {
        let mut config = self.configuration.borrow_mut();
        config.view = Some(size);
        config.view_revision += 1;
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
        let packed = read_bounded(source.psz, MODEL_LIMIT)?;
        let mut player = Player::spawn(&self.executable, Rc::clone(&self.configuration))?;
        player.input.write_all(b"KMOD\x01").map_err(host_error)?;
        for bytes in [
            packed.as_slice(),
            source.initial_motion.as_deref().unwrap_or_default(),
            expression.as_slice(),
            body.as_slice(),
            selection.options,
        ] {
            write_field(&mut player.input, bytes).map_err(host_error)?;
        }
        let Some(capabilities) = read_capabilities(&mut player.output)? else {
            return Ok(None);
        };
        player.capabilities = capabilities;
        player.sync_configuration()?;
        if capabilities & LOAD_TRANSITIONS != 0
            && !player.request_words(b'L', &[u32::from(transition)])?
        {
            return Err(Error::new(
                0,
                "Model host rejected the load transition setting",
            ));
        }
        Ok(Some(Box::new(player)))
    }
}

struct Player {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    last_frame: Option<ModelFrame>,
    capabilities: u16,
    configuration: Rc<RefCell<Configuration>>,
    settings_revision: Option<u64>,
    view_revision: u64,
}

impl Player {
    fn spawn(executable: &OsString, configuration: Rc<RefCell<Configuration>>) -> Result<Self> {
        let mut child = Command::new(executable)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(host_error)?;
        Ok(Self {
            input: child.stdin.take().unwrap(),
            output: child.stdout.take().unwrap(),
            child,
            last_frame: None,
            capabilities: 0,
            configuration,
            settings_revision: None,
            view_revision: 0,
        })
    }

    fn sync_configuration(&mut self) -> Result<()> {
        if self.capabilities & CONFIGURATION == 0 {
            return Ok(());
        }
        let shared = Rc::clone(&self.configuration);
        let config = shared.borrow();
        if self.settings_revision != Some(config.settings_revision) {
            self.send_settings(&config.overrides)?;
            self.settings_revision = Some(config.settings_revision);
        }
        if self.view_revision != config.view_revision {
            if let Some(size) = config.view {
                if !self.request_words(b'V', &size)? {
                    return Err(Error::new(0, "Model host rejected view reset"));
                }
                self.last_frame = None;
            }
            self.view_revision = config.view_revision;
        }
        Ok(())
    }

    fn send_settings(&mut self, overrides: &[Setting]) -> Result<()> {
        let count =
            u32::try_from(overrides.len()).map_err(|_| Error::new(0, "Too many model settings"))?;
        self.input.write_all(b"S").map_err(host_error)?;
        self.input
            .write_all(&count.to_le_bytes())
            .map_err(host_error)?;
        for setting in overrides {
            self.input
                .write_all(&(setting.key as u32).to_le_bytes())
                .map_err(host_error)?;
            write_field(&mut self.input, &setting.group).map_err(host_error)?;
            self.input
                .write_all(&setting.value.to_le_bytes())
                .map_err(host_error)?;
        }
        if !self.accepted()? {
            return Err(Error::new(0, "Model host rejected settings"));
        }
        self.last_frame = None;
        Ok(())
    }

    fn update_action(&mut self, action: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & ACTION_CONTROL != 0 {
            if !self.request_words(b'G', &[action])? {
                return Err(Error::new(0, "Model host rejected action control"));
            }
            self.last_frame = None;
        }
        Ok(())
    }

    fn request_words(&mut self, tag: u8, words: &[u32]) -> Result<bool> {
        self.write_words(tag, words)?;
        self.accepted()
    }

    fn write_words(&mut self, tag: u8, words: &[u32]) -> Result<()> {
        self.input.write_all(&[tag]).map_err(host_error)?;
        for word in words {
            self.input
                .write_all(&word.to_le_bytes())
                .map_err(host_error)?;
        }
        Ok(())
    }

    fn accepted(&mut self) -> Result<bool> {
        match read_tag(&mut self.output)? {
            b'Y' => Ok(true),
            b'N' => Ok(false),
            _ => Err(Error::new(0, "Invalid model host acknowledgement")),
        }
    }
}

impl ModelPlayer for Player {
    fn start_fade(&mut self, duration_ms: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & FADE != 0 && !self.request_words(b'H', &[duration_ms])? {
            return Err(Error::new(0, "Model host rejected fade"));
        }
        Ok(())
    }

    fn set_inertia_group(&mut self, group: Option<&[u8]>, mode: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & INERTIA_GROUP != 0 {
            self.write_words(b'I', &[u32::from(group.is_some()), mode])?;
            if let Some(group) = group {
                write_field(&mut self.input, group).map_err(host_error)?;
            }
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected inertia group override"));
            }
        }
        Ok(())
    }

    fn set_waiting_motion(&mut self, name: Option<&[u8]>) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & WAITING_MOTION != 0 {
            self.write_words(b'W', &[u32::from(name.is_some())])?;
            if let Some(name) = name {
                write_field(&mut self.input, name).map_err(host_error)?;
            }
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected waiting motion"));
            }
        }
        Ok(())
    }

    fn set_feature_mode(&mut self, feature: ModelSetting, mode: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & FEATURE_MODE != 0
            && !self.request_words(b'Q', &[feature as u32, mode])?
        {
            return Err(Error::new(0, "Model host rejected feature mode"));
        }
        Ok(())
    }

    fn start_lip_track(
        &mut self,
        kind: LipSyncTrack,
        data: &[u8],
        started_ms: u32,
    ) -> Result<bool> {
        self.sync_configuration()?;
        let required = LIP_SYNC | LIP_TRACK;
        if self.capabilities & required != required {
            return Ok(false);
        }
        self.write_words(b'J', &[kind as u32, started_ms])?;
        write_field(&mut self.input, data).map_err(host_error)?;
        self.accepted()
    }

    fn update_lip_sync(&mut self, levels: Option<&[u32]>) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & LIP_SYNC != 0 {
            let values = levels.unwrap_or_default();
            self.write_words(b'U', &[u32::from(levels.is_some()), values.len() as u32])?;
            for value in values {
                self.input
                    .write_all(&value.to_le_bytes())
                    .map_err(host_error)?;
            }
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected lip update"));
            }
        }
        Ok(())
    }

    fn set_differences(&mut self, keys: &[u8], mode: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & DIFFERENCE_CONTROL != 0 {
            self.write_words(b'P', &[0, mode])?;
            write_field(&mut self.input, keys).map_err(host_error)?;
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected difference selection"));
            }
            self.last_frame = None;
        }
        Ok(())
    }

    fn current_differences(&mut self) -> Result<Vec<u8>> {
        self.sync_configuration()?;
        if self.capabilities & DIFFERENCE_CONTROL == 0 {
            return Ok(Vec::new());
        }
        self.write_words(b'P', &[1])?;
        read_field(&mut self.output, MAX_CURRENT_DIFFERENCES_BYTES)
    }

    fn clear_effects(&mut self) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & DIFFERENCE_CONTROL != 0 {
            if !self.request_words(b'P', &[3])? {
                return Err(Error::new(0, "Model host rejected effect clear"));
            }
            self.last_frame = None;
        }
        Ok(())
    }

    fn set_difference_scale(
        &mut self,
        scale: ModelDifferenceScale,
        parameter: Option<&[u8]>,
        multiplier: f32,
    ) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & DIFFERENCE_CONTROL != 0 {
            self.write_words(
                b'P',
                &[
                    2,
                    scale as u32,
                    multiplier.to_bits(),
                    u32::from(parameter.is_some()),
                ],
            )?;
            if let Some(name) = parameter {
                write_field(&mut self.input, name).map_err(host_error)?;
            }
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected difference scale"));
            }
            self.last_frame = None;
        }
        Ok(())
    }

    fn attribute(&mut self, index: u32) -> Result<Option<[i32; 3]>> {
        self.sync_configuration()?;
        if self.capabilities & ACTION_CONTROL == 0 || !self.request_words(b'G', &[4, index])? {
            return Ok(None);
        }
        let mut bytes = [0; 12];
        self.output.read_exact(&mut bytes).map_err(host_error)?;
        Ok(Some(std::array::from_fn(|component| {
            let start = component * 4;
            i32::from_le_bytes(bytes[start..start + 4].try_into().unwrap())
        })))
    }

    fn start_action(&mut self, name: &[u8]) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & ACTION_CONTROL != 0 {
            self.input.write_all(b"G\x02\0\0\0").map_err(host_error)?;
            write_field(&mut self.input, name).map_err(host_error)?;
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected action start"));
            }
            self.last_frame = None;
        }
        Ok(())
    }

    fn action_active(&mut self) -> Result<bool> {
        self.sync_configuration()?;
        if self.capabilities & ACTION_CONTROL == 0 {
            return Ok(false);
        }
        self.request_words(b'G', &[3])
    }

    fn clear_actions(&mut self) -> Result<()> {
        self.update_action(0)
    }

    fn advance_action(&mut self) -> Result<()> {
        self.update_action(1)
    }

    fn set_selection_options(&mut self, options: &[u8], transition: bool) -> Result<bool> {
        self.sync_configuration()?;
        if self.capabilities & LOAD_TRANSITIONS != 0
            && !self.request_words(b'L', &[u32::from(transition)])?
        {
            return Err(Error::new(
                0,
                "Model host rejected the load transition setting",
            ));
        }
        self.set_options(options)
    }

    fn set_options(&mut self, options: &[u8]) -> Result<bool> {
        self.sync_configuration()?;
        self.input.write_all(b"O").map_err(host_error)?;
        write_field(&mut self.input, options).map_err(host_error)?;
        self.accepted()
    }

    fn default_body_options(&mut self) -> Result<Vec<u8>> {
        self.sync_configuration()?;
        if self.capabilities & DEFAULT_BODY_OPTIONS == 0 {
            return Ok(Vec::new());
        }
        self.input.write_all(b"D").map_err(host_error)?;
        read_field(&mut self.output, MAX_BODY_OPTIONS_BYTES)
    }

    fn set_body_options(&mut self, options: &[u8]) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & BODY_OPTIONS != 0 {
            self.input.write_all(b"B").map_err(host_error)?;
            write_field(&mut self.input, options).map_err(host_error)?;
            if !self.accepted()? {
                return Err(Error::new(0, "Model host rejected body options"));
            }
        }
        Ok(())
    }

    fn set_effects_mode(&mut self, mode: u32) -> Result<()> {
        self.sync_configuration()?;
        if self.capabilities & EFFECTS_MODE != 0 && !self.request_words(b'E', &[mode])? {
            return Err(Error::new(0, "Model host rejected effect mode"));
        }
        Ok(())
    }

    fn set_color_filter(&mut self, mode: u32) -> Result<bool> {
        self.sync_configuration()?;
        if self.capabilities & COLOR_FILTER == 0 {
            return Ok(false);
        }
        let applied = self.request_words(b'M', &[mode])?;
        self.last_frame = None;
        Ok(applied)
    }

    fn set_tone(&mut self, rgb: [u32; 3]) -> Result<bool> {
        self.sync_configuration()?;
        if self.capabilities & TONE == 0 {
            return Ok(false);
        }
        let applied = self.request_words(b'T', &rgb)?;
        self.last_frame = None;
        Ok(applied)
    }

    fn effects_active(&mut self, system_time_ms: u32) -> Result<bool> {
        self.sync_configuration()?;
        if self.capabilities & EFFECTS_ACTIVE == 0 {
            return Ok(false);
        }
        self.request_words(b'A', &[system_time_ms])
    }

    fn frame(
        &mut self,
        system_time_ms: u32,
        _task_tick: u32,
        _: [f32; 2],
    ) -> Result<Option<ModelFrame>> {
        self.sync_configuration()?;
        let mut request = [b'F', 0, 0, 0, 0];
        request[1..].copy_from_slice(&system_time_ms.to_le_bytes());
        self.input.write_all(&request).map_err(host_error)?;
        match read_tag(&mut self.output)? {
            b'F' => self.last_frame = Some(read_frame(&mut self.output)?),
            b'N' => self.last_frame = None,
            b'R' if self.last_frame.is_some() => (),
            _ => return Err(Error::new(0, "Invalid model host frame response")),
        }
        Ok(self.last_frame.as_ref().map(|frame| ModelFrame {
            pixels: frame.pixels.clone(),
            origin: frame.origin,
        }))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_bounded(source: SharedSource, limit: usize) -> Result<Vec<u8>> {
    let len = usize::try_from(source.len()?)
        .ok()
        .filter(|&len| len <= limit)
        .ok_or_else(|| Error::new(0, "Model host resource exceeds its size limit"))?;
    let mut bytes = vec![0; len];
    source.read_exact_at(0, &mut bytes)?;
    Ok(bytes)
}

fn write_field(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Model host field too large"))?;
    output.write_all(&len.to_le_bytes())?;
    output.write_all(bytes)
}

fn read_field(input: &mut impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut length = [0; 4];
    input.read_exact(&mut length).map_err(host_error)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > limit {
        return Err(Error::new(
            0,
            "Model host response field exceeds its size limit",
        ));
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes).map_err(host_error)?;
    Ok(bytes)
}

fn read_tag(input: &mut impl Read) -> Result<u8> {
    let mut tag = [0];
    input.read_exact(&mut tag).map_err(host_error)?;
    Ok(tag[0])
}

fn read_capabilities(input: &mut impl Read) -> Result<Option<u16>> {
    Ok(match read_tag(input)? {
        b'N' => None,
        b'Y' => Some(0),
        b'B' => Some(BODY_OPTIONS),
        b'E' => Some(BODY_OPTIONS | EFFECTS_MODE),
        b'C' => Some(u16::from(read_tag(input)?)),
        b'X' => {
            let mut mask = [0; 2];
            input.read_exact(&mut mask).map_err(host_error)?;
            Some(u16::from_le_bytes(mask))
        }
        _ => return Err(Error::new(0, "Invalid model host acknowledgement")),
    })
}

fn read_frame(input: &mut impl Read) -> Result<ModelFrame> {
    let mut header = [0; 16];
    input.read_exact(&mut header).map_err(host_error)?;
    let word = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    let size = [word(0), word(4)];
    let len = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|&len| len > 0 && len <= FRAME_LIMIT)
        .ok_or_else(|| Error::new(0, "Invalid model host frame size"))?;
    let mut pixels = vec![0; len];
    input.read_exact(&mut pixels).map_err(host_error)?;
    Ok(ModelFrame {
        pixels: Arc::new(Surface::from_bgra(size, pixels)?),
        origin: [word(8) as i32, word(12) as i32],
    })
}

fn host_error(error: io::Error) -> Error {
    Error::new(0, format!("Model host: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_open_negotiates_capabilities_without_reading_past_legacy_responses() {
        for (message, expected) in [
            (b"NY".as_slice(), None),
            (b"YY", Some(0)),
            (b"BY", Some(BODY_OPTIONS)),
            (b"EY", Some(BODY_OPTIONS | EFFECTS_MODE)),
            (b"C\x0cY", Some(TONE | EFFECTS_ACTIVE)),
            (b"X\x04\x01Y", Some(TONE | DIFFERENCE_CONTROL)),
        ] {
            let mut input = message;
            assert_eq!(read_capabilities(&mut input).unwrap(), expected);
            assert_eq!(input, b"Y");
        }
        assert!(read_capabilities(&mut b"C".as_slice()).is_err());
        assert!(read_capabilities(&mut b"X\x04".as_slice()).is_err());
    }

    #[test]
    fn model_settings_reset_restores_disabled_fade() -> Result<()> {
        let mut host = ModelHost {
            executable: OsString::new(),
            configuration: Rc::default(),
        };
        assert_eq!(host.get_setting(ModelSetting::Fade, b"")?, Some(0));
        host.set_setting(ModelSetting::Fade, b"", 1)?;
        assert_eq!(host.get_setting(ModelSetting::Fade, b"")?, Some(1));
        host.reset_settings()?;
        assert_eq!(host.get_setting(ModelSetting::Fade, b"")?, Some(0));
        Ok(())
    }

    #[test]
    fn model_frame_rejects_invalid_size_and_truncation() {
        let mut bytes = Vec::new();
        for word in [1u32, 2, (-3i32) as u32, (-4i32) as u32] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend([1, 2, 3, 255, 4, 5, 6, 127]);
        let frame = read_frame(&mut bytes.as_slice()).unwrap();
        assert_eq!(frame.origin, [-3, -4]);
        assert_eq!(frame.pixels.pixel(0, 1), Some(0x7f060504));
        assert!(read_frame(&mut &bytes[..23]).is_err());
        bytes[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_frame(&mut bytes.as_slice()).is_err());
    }
}
