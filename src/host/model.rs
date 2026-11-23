//! Character model playback delegated to the host.

mod config;
mod difference;
mod selection;
pub use config::{ModelBody, ModelConfig, ModelMotion};
pub use selection::{ModelSelection, ModelSource};

use super::{graphics::Surface, resources::ResourceServices};
use crate::{Error, Result, read};
use std::sync::Arc;

/// Settings shared by the character model player and the FES options screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ModelSetting {
    Motion = 1,
    DifferenceEffects = 2,
    InertiaEffects = 3,
    Blink = 4,
    LipSync = 5,
    Fade = 6,
    Interleave = 7,
    InertiaLevel = 8,
    InertiaEnabled = 9,
}

pub trait ModelServices {
    /// Return the current setting, or `None` when the setting is unavailable.
    /// The inertia settings use a group name in the script encoding.
    fn get_setting(&mut self, _setting: ModelSetting, _group: &[u8]) -> Result<Option<i32>> {
        Ok(None)
    }

    /// Change a setting shared by the session's model players.
    fn set_setting(&mut self, _setting: ModelSetting, _group: &[u8], _value: i32) -> Result<()> {
        Ok(())
    }

    /// Restore the model settings to the host's configured defaults.
    fn reset_settings(&mut self) -> Result<()> {
        Ok(())
    }

    /// Reapply the current session effect settings to its live model instances.
    /// Each instance retains its overrides.
    fn refresh_effects(&mut self) -> Result<()> {
        Ok(())
    }

    /// Rebuild the model view for the session's logical surface.
    fn reset_view(&mut self, _size: [u32; 2]) -> Result<()> {
        Ok(())
    }

    /// Open a model and its options from a script selection in the original byte encoding.
    /// Return `None` if the model format or asset is unavailable.
    fn open(&mut self, _selection: &[u8]) -> Result<Option<Box<dyn ModelPlayer>>> {
        Ok(None)
    }

    /// Open a model for a plane selection. A false transition flag applies
    /// the selected differences immediately.
    fn open_for_plane(
        &mut self,
        selection: &[u8],
        _transition: bool,
        resources: Option<&mut dyn ResourceServices>,
    ) -> Result<Option<Box<dyn ModelPlayer>>> {
        match resources {
            Some(resources) => self.open_with_resources(selection, resources),
            None => self.open(selection),
        }
    }

    /// Open a model through the same resource resolver used by the session.
    /// This is called when a resource service is bound. The default delegates
    /// to [`Self::open`] for hosts that manage model resources separately.
    fn open_with_resources(
        &mut self,
        selection: &[u8],
        _resources: &mut dyn ResourceServices,
    ) -> Result<Option<Box<dyn ModelPlayer>>> {
        self.open(selection)
    }
}

/// Maximum byte length of a body option string, excluding the trailing NUL.
pub const MAX_BODY_OPTIONS_BYTES: usize = 0x2ff;

/// Maximum byte length of a current difference key list, excluding the trailing NUL.
pub const MAX_CURRENT_DIFFERENCES_BYTES: usize = 0x7ff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ModelDifferenceScale {
    Speed = 0,
    Value = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum LipSyncTrack {
    Pattern = 1,
    Level = 2,
}

pub trait ModelPlayer {
    /// Override one named inertia group. A nonzero mode suppresses that group.
    /// A changed mode clears its accumulated motion. `None` restores all groups
    /// to mode zero, leaving the session's inertia settings in effect.
    fn set_inertia_group(&mut self, _group: Option<&[u8]>, _mode: u32) -> Result<()> {
        Ok(())
    }

    /// Select a named waiting motion in the script encoding. `None` stops it.
    fn set_waiting_motion(&mut self, _name: Option<&[u8]>) -> Result<()> {
        Ok(())
    }

    /// Set a model's blink or lip mode. The player combines the model value
    /// with the current session setting before applying it.
    fn set_feature_mode(&mut self, _feature: ModelSetting, _mode: u32) -> Result<()> {
        Ok(())
    }

    /// Start a stored lip track at the voice's session timestamp. Return
    /// `false` to let the runtime try another track or supply PCM levels.
    fn start_lip_track(
        &mut self,
        _kind: LipSyncTrack,
        _data: &[u8],
        _started_ms: u32,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Advance a stored lip track to the sound channel's elapsed logical tick.
    /// `u32::MAX` means a channel transition has suspended the cursor.
    fn seek_lip_track(&mut self, _tick: u32) -> Result<()> {
        Ok(())
    }

    /// Update lip playback before sampling a frame. `levels` begins at the
    /// voice playback cursor and replaces an authored track. `None` stops
    /// lip playback from either source.
    fn update_lip_sync(&mut self, _levels: Option<&[u32]>) -> Result<()> {
        Ok(())
    }

    /// Change the speed or value multiplier for a named difference parameter.
    /// `None` applies the multiplier to all parameters in the current model.
    fn set_difference_scale(
        &mut self,
        _scale: ModelDifferenceScale,
        _parameter: Option<&[u8]>,
        _multiplier: f32,
    ) -> Result<()> {
        Ok(())
    }

    /// Apply difference keys in the script encoding. The mode is the script's DWORD.
    fn set_differences(&mut self, _keys: &[u8], _mode: u32) -> Result<()> {
        Ok(())
    }

    /// Return the currently selected difference keys separated by commas, without a trailing NUL.
    fn current_differences(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    /// Query three signed components from the current model's attribute table.
    fn attribute(&mut self, _index: u32) -> Result<Option<[i32; 3]>> {
        Ok(None)
    }

    /// Start the named model action. The name uses the script encoding.
    fn start_action(&mut self, _name: &[u8]) -> Result<()> {
        Ok(())
    }

    fn action_active(&mut self) -> Result<bool> {
        Ok(false)
    }

    /// Clear queued model actions.
    fn clear_actions(&mut self) -> Result<()> {
        Ok(())
    }

    /// Advance the current model action.
    fn advance_action(&mut self) -> Result<()> {
        Ok(())
    }

    /// Apply the remaining fields of a selection with the same profile, body
    /// and initial motion. Return `false` to open a new player instead.
    /// An error keeps the request pending for retry.
    fn set_options(&mut self, _options: &[u8]) -> Result<bool> {
        Ok(false)
    }

    /// Apply a selection change with an explicit transition policy. FES
    /// selections enable transitions; ordinary KCS loads use the script flag.
    fn set_selection_options(&mut self, options: &[u8], _transition: bool) -> Result<bool> {
        self.set_options(options)
    }

    /// Read the selected model's default body difference keys. The runtime
    /// caches these after a selection change until the script overrides them.
    /// Return bytes in the original encoding, without a trailing NUL.
    fn default_body_options(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    /// Apply the body difference keys from an FES `m2body` command.
    /// Keys retain the original byte encoding. Return an error to retry the command.
    fn set_body_options(&mut self, _options: &[u8]) -> Result<()> {
        Ok(())
    }

    /// Set the effect mode from FES `m2enable_eff`. A new player starts with
    /// mode `1`. The script value is passed through as a DWORD.
    fn set_effects_mode(&mut self, _mode: u32) -> Result<()> {
        Ok(())
    }

    /// Request a fade for the next model update, subject to the current fade
    /// setting. Zero applies without blending. Report an active fade through
    /// [`Self::effects_active`].
    fn start_fade(&mut self, _duration_ms: u32) -> Result<()> {
        Ok(())
    }

    /// Finish active effects, preserving the selected differences and any
    /// explicit fade request queued for the next update.
    fn clear_effects(&mut self) -> Result<()> {
        Ok(())
    }

    /// Apply a color filter to the model layers before compositing them.
    /// Modes 1, 2 and 3 select grayscale, sepia and negative. Other values
    /// disable the filter. Return `false` to supply unfiltered frames and let
    /// the runtime apply the filter to the composited frame.
    fn set_color_filter(&mut self, _mode: u32) -> Result<bool> {
        Ok(false)
    }

    /// Set the plane's RGB percentages before compositing model layers. A new
    /// player starts at `[100; 3]`. Return `false` to let the runtime apply the
    /// tone to the composited frame returned by [`Self::frame`]. A `false`
    /// response requires neutral frames, even after an earlier accepted tone.
    fn set_tone(&mut self, _rgb: [u32; 3]) -> Result<bool> {
        Ok(false)
    }

    /// Report whether a model effect is active at the given session time.
    /// Explicit fades start and finish during model updates. This query
    /// may precede an update, including for a hidden plane.
    /// The default suits players that apply changes immediately.
    fn effects_active(&mut self, _system_time_ms: u32) -> Result<bool> {
        Ok(false)
    }

    /// Sample the model at the session millisecond timestamp and the elapsed
    /// logical tick of its task. `position` is the plane's XY translation
    /// in logical pixels. `None` hides its current frame.
    fn frame(
        &mut self,
        system_time_ms: u32,
        task_tick: u32,
        position: [f32; 2],
    ) -> Result<Option<ModelFrame>>;
}

pub struct ModelFrame {
    pub pixels: Arc<Surface>,
    /// The image top-left relative to the model anchor, in logical pixels
    /// before the FES plane transform is applied.
    pub origin: [i32; 2],
}

/// Unpack a PSZ model resource for a host decoder. `limit` caps the decoded
/// buffer in bytes. The returned bytes retain the original PSB container.
pub fn decode_psz(bytes: &[u8], limit: usize) -> Result<Vec<u8>> {
    let header = read::range(bytes, 0, 16)?;
    if &header[..4] != b"PSZ\0" {
        return Err(Error::new(0, "模型资源缺少 PSZ 标记"));
    }
    let packed = &bytes[16..];
    if read::u32_at(header, 4)? as usize != packed.len() {
        return Err(Error::new(4, "PSZ 压缩长度与资源不匹配"));
    }
    let expected = read::u32_at(header, 8)? as usize;
    let payload = read::inflate_bounded(packed, expected, limit)?;
    if !payload.starts_with(b"PSB\0") {
        return Err(Error::new(16, "PSZ 解包结果缺少 PSB 标记"));
    }
    Ok(payload)
}
