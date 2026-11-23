use super::{Drawable, Drawables, ImageFilter, PlaneObject};
use crate::{
    Error, Result,
    host::model::{
        MAX_CURRENT_DIFFERENCES_BYTES, ModelDifferenceScale, ModelFrame, ModelPlayer,
        ModelSelection, ModelSetting,
    },
    kcs::{Host, Interpreter},
    read,
    runtime::TaskObject,
    task::{Command, CommandBuffers, CommandOutcome, Control, TaskClock},
};

mod voice;
use voice::VoiceBinding;

pub(crate) const LOAD: u32 = 533;
pub(crate) const SET_EFFECTS_MODE: u32 = 535;
pub(crate) const CLEAR_EFFECTS: u32 = 536;
pub(crate) const BUSY: u32 = 537;
pub(crate) const ATTRIBUTE: u32 = 538;
pub(crate) const SCALE_DIFFERENCE_SPEED: u32 = 539;
pub(crate) const SCALE_DIFFERENCE_VALUE: u32 = 541;
pub(crate) const SET_DIFFERENCES: u32 = 542;
pub(crate) const GET_DIFFERENCES: u32 = 543;
pub(crate) const SET_FILTER: u32 = 544;
pub(crate) const SET_TONE: u32 = 545;
pub(crate) const SET_INERTIA_GROUP: u32 = 547;
pub(crate) const RESET_INERTIA_GROUPS: u32 = 548;
pub(crate) const BIND_VOICE: u32 = 549;
pub(crate) const SET_BLINK_MODE: u32 = 550;
pub(crate) const SET_LIP_MODE: u32 = 551;
pub(crate) const SET_WAITING_MOTION: u32 = 552;
pub(crate) const STOP_WAITING_MOTION: u32 = 553;
pub(crate) const START_FADE: u32 = 554;

pub(crate) const CLEAR_ACTIONS: u32 = 559;
pub(crate) const START_ACTION: u32 = 560;
pub(crate) const ADVANCE_ACTION: u32 = 561;
pub(crate) const ACTION_ACTIVE: u32 = 562;

impl Drawables {
    pub(crate) fn update_model_rectangle(
        &mut self,
        id: u32,
        [x, y]: [f32; 2],
        [width, height]: [f32; 2],
    ) -> bool {
        self.update(id, |drawable| {
            if drawable.bounds() != [[x, y, 0.], [x + width, y + height, 0.]]
                || drawable.image_texture.is_none()
            {
                let shape = Drawable::image_rectangle([x, y, 0.], [width, height]);
                drawable.triangles = shape.triangles;
                drawable.bounds = shape.bounds;
                drawable.image_texture = shape.image_texture;
                drawable.canvas_source = None;
                drawable.canvas_triangles = None;
            }
        })
    }
}

pub(super) struct ModelPlane {
    plane: PlaneObject,
    player: Option<Box<dyn ModelPlayer>>,
    selection: Vec<u8>,
    voice: VoiceBinding,
    filter: ImageFilter,
}

impl ModelPlane {
    pub(super) fn new(id: u32) -> Self {
        Self {
            plane: PlaneObject::new(id),
            player: None,
            selection: Vec::new(),
            voice: VoiceBinding::default(),
            filter: ImageFilter::None,
        }
    }

    fn draw_frame(&self, host: &mut dyn Host, frame: Option<ModelFrame>) -> Result<()> {
        let drawables = host
            .drawables()
            .ok_or_else(|| Error::new(0, "宿主未提供模型绘图对象服务"))?;
        let id = self.plane.id();
        if let Some(mut frame) = frame {
            let origin = frame.origin.map(|coordinate| coordinate as f32);
            let size = frame.pixels.size().map(|axis| axis as f32);
            if drawables.update_model_rectangle(id, origin, size) {
                if self.filter != ImageFilter::None {
                    self.filter
                        .apply_bgra(std::sync::Arc::make_mut(&mut frame.pixels).pixels_mut());
                }
                drawables.set_image(id, Some(frame.pixels));
            }
        } else {
            drawables.set_image(id, None);
        }
        Ok(())
    }
}

impl TaskObject for ModelPlane {
    fn control(&self) -> &Control {
        self.plane.control()
    }

    fn clock(&self) -> &TaskClock {
        self.plane.clock()
    }

    fn state(&mut self) -> (&mut Control, &mut TaskClock) {
        self.plane.state()
    }

    fn interpreter(&self) -> Option<&Interpreter> {
        None
    }

    fn interpreter_mut(&mut self) -> Option<&mut Interpreter> {
        None
    }

    fn set_creation_context(&mut self, context: &[u8]) -> Result<()> {
        self.plane.set_creation_context(context)
    }

    fn register_graphics(&mut self, drawables: &mut Drawables) -> Result<()> {
        let mut drawable = Drawable::image_rectangle([0.; 3], [0.; 2]);
        drawable.display = 1;
        drawables.insert(self.plane.id(), drawable)?;
        Ok(())
    }

    fn update_body(&mut self, host: &mut dyn Host, increment: u32, budget: usize) -> Result<bool> {
        if !self.plane.update_body(host, increment, budget)? {
            return Ok(false);
        }
        let task_tick = self.plane.clock().elapsed();
        if let Some(player) = &mut self.player {
            self.voice.update(self.plane.id(), player.as_mut(), host)?;
            let [x, y, _] = host
                .drawables()
                .and_then(|drawables| drawables.get(self.plane.id()))
                .map_or([0.; 3], |drawable| drawable.transform().position());
            let frame = player.frame(host.system_time_ms(), task_tick, [x, y])?;
            self.draw_frame(host, frame)?;
        }
        Ok(true)
    }

    fn dispatch_command(
        &mut self,
        kind: u32,
        command: &Command,
        output: &mut u32,
        host: &mut dyn Host,
        budget: usize,
    ) -> Result<CommandOutcome> {
        self.dispatch_command_with_buffers(
            kind,
            command,
            &mut CommandBuffers::default(),
            output,
            host,
            budget,
        )
    }

    fn dispatch_command_with_buffers(
        &mut self,
        kind: u32,
        command: &Command,
        buffers: &mut CommandBuffers<'_>,
        output: &mut u32,
        host: &mut dyn Host,
        budget: usize,
    ) -> Result<CommandOutcome> {
        if self.control().deletion_requested != 0 {
            return Ok(CommandOutcome::finished(false));
        }
        match command.code {
            LOAD => {
                let selection = buffers
                    .data1
                    .as_deref()
                    .map(crate::resource::terminated)
                    .ok_or_else(|| Error::new(0, "缺少模型选择参数"))?;
                let transition = command.data[0] != 0;
                let reused = match (
                    ModelSelection::parse(&self.selection),
                    ModelSelection::parse(selection),
                    &mut self.player,
                ) {
                    (Some(previous), Some(next), Some(player)) if previous.same_source(&next) => {
                        player.set_selection_options(next.options, transition)?
                    }
                    _ => false,
                };
                if !reused {
                    self.player = if selection.is_empty() {
                        None
                    } else {
                        host.open_model(selection, transition)?
                    };
                    self.voice.player_replaced();
                    self.filter = ImageFilter::None;
                    self.draw_frame(host, None)?;
                }
                self.selection.clear();
                self.selection.extend_from_slice(selection);
            }
            ATTRIBUTE => {
                let bytes = buffers
                    .data1
                    .as_deref_mut()
                    .and_then(|bytes| bytes.get_mut(..12))
                    .ok_or_else(|| Error::new(0, "模型属性输出缓冲区不足"))?;
                let values = match &mut self.player {
                    Some(player) => player.attribute(command.data[0])?.unwrap_or_default(),
                    None => [0; 3],
                };
                for (word, value) in bytes.chunks_exact_mut(4).zip(values) {
                    word.copy_from_slice(&value.to_le_bytes());
                }
            }
            SET_EFFECTS_MODE => {
                if let Some(player) = &mut self.player {
                    player.set_effects_mode(command.data[0])?;
                }
            }
            CLEAR_EFFECTS => {
                if let Some(player) = &mut self.player {
                    player.clear_effects()?;
                }
            }
            SCALE_DIFFERENCE_SPEED | SCALE_DIFFERENCE_VALUE => {
                if let Some(player) = &mut self.player {
                    let parameter = buffers.data0.as_deref().map(crate::resource::terminated);
                    let multiplier = buffers
                        .data1
                        .as_deref()
                        .ok_or_else(|| Error::new(0, "缺少模型差分倍率"))?;
                    let scale = if command.code == SCALE_DIFFERENCE_SPEED {
                        ModelDifferenceScale::Speed
                    } else {
                        ModelDifferenceScale::Value
                    };
                    player.set_difference_scale(
                        scale,
                        parameter,
                        f32::from_bits(read::u32_at(multiplier, 0)?),
                    )?;
                }
            }
            SET_DIFFERENCES => {
                if let Some(player) = &mut self.player {
                    let keys = buffers
                        .data1
                        .as_deref()
                        .map(crate::resource::terminated)
                        .ok_or_else(|| Error::new(0, "缺少模型差分参数"))?;
                    player.set_differences(keys, command.data[0])?;
                }
            }
            GET_DIFFERENCES => {
                let Some(destination) = buffers.data1.as_deref_mut() else {
                    return Ok(CommandOutcome::finished(false));
                };
                let keys = match &mut self.player {
                    Some(player) => player.current_differences()?,
                    None => Vec::new(),
                };
                if keys.len() > MAX_CURRENT_DIFFERENCES_BYTES
                    || keys.len() >= destination.len()
                    || keys.contains(&0)
                {
                    return Err(Error::new(0, "无效的当前模型差分键"));
                }
                destination[..keys.len()].copy_from_slice(&keys);
                destination[keys.len()] = 0;
                *output = (keys.len() + 1) as u32;
            }
            SET_FILTER => {
                if let Some(player) = &mut self.player {
                    let mode = command.data[1];
                    self.filter = if player.set_color_filter(mode)? {
                        ImageFilter::None
                    } else {
                        match mode {
                            1 => ImageFilter::Mono,
                            2 => ImageFilter::Sepia,
                            3 => ImageFilter::Negative,
                            _ => ImageFilter::None,
                        }
                    };
                }
            }
            SET_TONE => {
                let rgb = buffers
                    .data1
                    .as_deref()
                    .ok_or_else(|| Error::new(0, "缺少模型色调参数"))?;
                let tone = [
                    read::u32_at(rgb, 0)?,
                    read::u32_at(rgb, 4)?,
                    read::u32_at(rgb, 8)?,
                ];
                if let Some(drawable) = host
                    .drawables()
                    .and_then(|drawables| drawables.entries.get_mut(&self.plane.id()))
                {
                    drawable.model_tone = (tone != [100; 3]).then_some(tone);
                }
            }
            SET_INERTIA_GROUP | RESET_INERTIA_GROUPS => {
                if let Some(player) = &mut self.player {
                    let group = if command.code == SET_INERTIA_GROUP {
                        Some(
                            buffers
                                .data0
                                .as_deref()
                                .map(crate::resource::terminated)
                                .ok_or_else(|| Error::new(0, "缺少模型惯性组名称"))?,
                        )
                    } else {
                        None
                    };
                    player.set_inertia_group(group, command.data[1])?;
                }
            }
            BIND_VOICE => {
                self.voice
                    .bind(self.plane.id(), command.data[1], command.data[0] != 0, host)?
            }
            SET_BLINK_MODE | SET_LIP_MODE => {
                if let Some(player) = &mut self.player {
                    let feature = if command.code == SET_BLINK_MODE {
                        ModelSetting::Blink
                    } else {
                        ModelSetting::LipSync
                    };
                    player.set_feature_mode(feature, command.data[0])?;
                }
            }
            SET_WAITING_MOTION | STOP_WAITING_MOTION => {
                if let Some(player) = &mut self.player {
                    let name = if command.code == SET_WAITING_MOTION {
                        Some(
                            buffers
                                .data1
                                .as_deref()
                                .map(crate::resource::terminated)
                                .ok_or_else(|| Error::new(0, "缺少模型待机动作名称"))?,
                        )
                    } else {
                        None
                    };
                    player.set_waiting_motion(name)?;
                }
            }
            START_FADE => {
                if let Some(player) = &mut self.player {
                    player.start_fade(command.data[1])?;
                }
            }
            START_ACTION => {
                if let Some(player) = &mut self.player {
                    let name = buffers
                        .data1
                        .as_deref()
                        .map(crate::resource::terminated)
                        .ok_or_else(|| Error::new(0, "缺少模型动作名称"))?;
                    player.start_action(name)?;
                }
                *output = 0;
            }
            ACTION_ACTIVE => {
                *output = match &mut self.player {
                    Some(player) => u32::from(player.action_active()?),
                    None => 0,
                };
            }
            CLEAR_ACTIONS | ADVANCE_ACTION => {
                if let Some(player) = &mut self.player {
                    if command.code == CLEAR_ACTIONS {
                        player.clear_actions()?;
                    } else {
                        player.advance_action()?;
                    }
                }
            }
            BUSY => {
                *output = match &mut self.player {
                    Some(player) => player.effects_active(host.system_time_ms())? as u32,
                    None => 0,
                };
            }
            _ => {
                return self
                    .plane
                    .dispatch_command_with_buffers(kind, command, buffers, output, host, budget);
            }
        }
        Ok(CommandOutcome::finished(false))
    }

    fn enqueue_message(&mut self, message: [u32; 4]) -> Result<()> {
        self.plane.enqueue_message(message)
    }

    fn dispatch_message(
        &mut self,
        message: &mut [u32; 4],
        output: &mut u32,
        host: &mut dyn Host,
        budget: usize,
    ) -> Result<bool> {
        self.plane.dispatch_message(message, output, host, budget)
    }

    fn request_delete(&mut self, host: &mut dyn Host, budget: usize) -> Result<bool> {
        self.plane.request_delete(host, budget)
    }

    fn prepare_release(&mut self, host: &mut dyn Host, budget: usize) -> Result<bool> {
        if !self.plane.prepare_release(host, budget)? {
            return Ok(false);
        }
        self.voice.bind(self.plane.id(), u32::MAX, false, host)?;
        self.player = None;
        Ok(true)
    }
}
