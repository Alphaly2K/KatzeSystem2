use super::SoundState;
use crate::kcs::{Host, Interpreter};
use crate::runtime::{BaseObject, ObjectFactory, TaskObject, kind};
use crate::task::{Command, CommandBuffers, CommandOutcome, Control, TaskClock};
use crate::{Error, Result, read};

type SpeechConfiguration = dyn FnMut(&[u8], &[u8]) -> Result<()>;

/// 类型 13 的声音任务，持有通道 PCM、装载参数及循环范围。
pub struct SoundObject {
    base: BaseObject,
    audio: SoundState,
    enabled: bool,
    speech_configuration: Option<Box<SpeechConfiguration>>,
}

impl SoundObject {
    /// enabled 对应构造时声音管理器是否存在，与任务时钟暂停分别保存。
    pub fn new(enabled: bool) -> Self {
        Self {
            base: BaseObject::new(),
            audio: SoundState::default(),
            enabled,
            speech_configuration: None,
        }
    }

    pub fn audio(&self) -> &SoundState {
        &self.audio
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 为命令 228 安装语音后端配置回调，按脚本参数顺序接收两段字节。
    pub fn set_speech_configuration(
        &mut self,
        configure: impl FnMut(&[u8], &[u8]) -> Result<()> + 'static,
    ) {
        self.speech_configuration = Some(Box::new(configure));
    }
}

impl TaskObject for SoundObject {
    fn control(&self) -> &Control {
        self.base.control()
    }
    fn clock(&self) -> &TaskClock {
        self.base.clock()
    }
    fn state(&mut self) -> (&mut Control, &mut TaskClock) {
        self.base.state()
    }
    fn interpreter(&self) -> Option<&Interpreter> {
        None
    }
    fn interpreter_mut(&mut self) -> Option<&mut Interpreter> {
        None
    }
    fn audio_state(&self) -> Option<&SoundState> {
        Some(&self.audio)
    }
    fn audio_state_mut(&mut self) -> Option<&mut SoundState> {
        Some(&mut self.audio)
    }
    fn audio_enabled(&self) -> bool {
        self.enabled
    }
    fn set_creation_context(&mut self, context: &[u8]) -> Result<()> {
        self.base.set_creation_context(context)
    }
    fn update_body(&mut self, host: &mut dyn Host, _: u32, _: usize) -> Result<bool> {
        if self.base.control.deletion_requested == 0 && self.enabled {
            self.audio
                .update_idle(self.base.clock.previous_time, host.sound_stereo() != 0)?;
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
        if self.base.control.deletion_requested != 0 {
            return Ok(CommandOutcome::finished(false));
        }
        if !self.enabled {
            *output = 0;
            return Ok(CommandOutcome::finished(false));
        }
        match command.code {
            19 => {
                if host.jtalk_enabled() == 0 {
                    self.audio.configuration_changed();
                }
                *output = 1;
                return Ok(CommandOutcome::finished(false));
            }
            180 | 181 => {
                if command.code == 181 || command.data[0] < 64 {
                    let bytes = buffers
                        .data1
                        .as_deref()
                        .ok_or_else(|| Error::new(0, "声音装载缺少记录缓冲区"))?;
                    let model_services = host.model_services_available();
                    self.audio.load(
                        bytes,
                        host.resource_services(),
                        output,
                        command.code,
                        model_services,
                    )?;
                }
                return Ok(CommandOutcome::finished(false));
            }
            206..=209 => {
                let bytes = buffers
                    .data1
                    .as_deref()
                    .ok_or_else(|| Error::new(0, "声音分组装载缺少记录缓冲区"))?;
                let model_services = host.model_services_available();
                self.audio.load(
                    bytes,
                    host.resource_services(),
                    output,
                    command.code,
                    model_services,
                )?;
                return Ok(CommandOutcome::finished(false));
            }
            225..=227 => {
                if host.jtalk_enabled() == 0 {
                    if command.code == 225 {
                        return Err(Error::new(0, "语音合成关闭时直接装载未定义返回值"));
                    }
                    *output = u32::MAX;
                } else {
                    let synth = host
                        .speech_synthesizer()
                        .ok_or_else(|| Error::new(0, "宿主未提供语音合成"))?;
                    let bytes = buffers
                        .data1
                        .as_deref()
                        .ok_or_else(|| Error::new(0, "语音合成缺少文字记录"))?;
                    *output = self.audio.load_speech(bytes, command.code, synth)?;
                    if command.code == 225 {
                        self.audio
                            .load_speech_tags(bytes, host.resource_services())?;
                    }
                }
                return Ok(CommandOutcome::finished(false));
            }
            228 => {
                if let (Some(first), Some(second)) =
                    (buffers.data0.as_deref(), buffers.data1.as_deref())
                {
                    let synth = host.speech_synthesizer();
                    if self.speech_configuration.is_some() || synth.is_some() {
                        let first = read::zstr(first, 0)?;
                        let second = read::zstr(second, 0)?;
                        if first.len() >= 256 || second.len() >= 256 {
                            return Err(Error::new(0, "语音合成配置超过后端缓冲区容量"));
                        }
                        if let Some(configure) = self.speech_configuration.as_mut() {
                            configure(first, second)?;
                        } else if let Some(synth) = synth {
                            synth.configure(first, second)?;
                        }
                    }
                }
                return Ok(CommandOutcome::finished(false));
            }
            210 => {
                let name = buffers
                    .data1
                    .as_deref()
                    .ok_or_else(|| Error::new(0, "声音组查询缺少名称缓冲区"))?;
                let end = name
                    .iter()
                    .position(|&byte| byte == 0)
                    .ok_or_else(|| Error::new(0, "声音组名称缺少零结尾"))?;
                *output = host.sound_group_id(&name[..end])?;
                return Ok(CommandOutcome::finished(false));
            }
            212 => {
                self.audio
                    .set_signal_enabled(command.data[0], command.data[1] != 0);
                return Ok(CommandOutcome::finished(false));
            }
            213 => {
                *output = self
                    .audio
                    .signal_level_at(command.data[0], host.system_time_ms());
                return Ok(CommandOutcome::finished(false));
            }
            214 => {
                *output = self.audio.write_signal_window(
                    command.data[0],
                    host.system_time_ms(),
                    buffers.data1.as_deref_mut(),
                ) as u32;
                return Ok(CommandOutcome::finished(false));
            }
            215 => {
                *output = 0;
                let channel = command.data[0];
                if channel == u32::MAX || channel < 64 {
                    let bytes = buffers
                        .data1
                        .as_deref()
                        .ok_or_else(|| Error::new(0, "声音 TAG 查询缺少名称缓冲区"))?;
                    *output = self.audio.tag_value(channel, read::zstr(bytes, 0)?);
                }
                return Ok(CommandOutcome::finished(false));
            }
            216 => {
                let bytes = buffers
                    .data1
                    .as_deref()
                    .ok_or_else(|| Error::new(0, "声音 TAG 查询缺少名称缓冲区"))?;
                let name = read::zstr(bytes, 0)?;
                *output = self
                    .audio
                    .channels
                    .iter()
                    .position(|sound| sound.tags.contains_key(name))
                    .map_or(u32::MAX, |channel| channel as u32);
                return Ok(CommandOutcome::finished(false));
            }
            182 => {
                self.audio
                    .unload(command.data[0], self.base.clock.elapsed())?;
                return Ok(CommandOutcome::finished(false));
            }
            183 => {
                self.audio.start(
                    command.data[0],
                    command.data[1],
                    host.system_time_ms(),
                    self.base.clock.elapsed(),
                )?;
                return Ok(CommandOutcome::finished(false));
            }
            184 | 185 | 218 => {
                self.audio.control_pair(
                    command.data[0],
                    command.code,
                    host.system_time_ms(),
                    self.base.clock.elapsed(),
                )?;
                return Ok(CommandOutcome::finished(false));
            }
            186 => {
                *output = u32::from(self.audio.is_playing(command.data[0]));
                return Ok(CommandOutcome::finished(false));
            }
            220 => {
                *output = self
                    .audio
                    .property_channel(command.data[0])
                    .map_or(u32::MAX, |index| {
                        let sound = &self.audio.channels[index];
                        if sound.allocation_flags[0] != 0 || sound.deferred_control.is_some() {
                            u32::MAX
                        } else {
                            sound.clock.elapsed
                        }
                    });
                return Ok(CommandOutcome::finished(false));
            }
            221..=223 => {
                *output = 0;
                if let Some(index) = self.audio.property_channel(command.data[0]) {
                    let sound = &self.audio.channels[index];
                    if command.code == 223 {
                        *output =
                            u32::from(sound.lip_patterns.is_some() || sound.lip_levels.is_some());
                        // A model can distinguish successive voices on this channel.
                        if let Some(revision) =
                            buffers.data0.as_deref_mut().and_then(|b| b.get_mut(..8))
                        {
                            revision.copy_from_slice(&sound.lip_track_revision.to_le_bytes());
                        }
                    } else {
                        let data = if command.code == 221 {
                            &sound.lip_patterns
                        } else {
                            &sound.lip_levels
                        };
                        if let Some(data) = data {
                            if let Some(started) = buffers.data0.as_deref_mut() {
                                let destination = started
                                    .get_mut(..4)
                                    .ok_or_else(|| Error::new(0, "声音口型时间缓冲区不足"))?;
                                destination.copy_from_slice(&sound.started_tick.to_le_bytes());
                            }
                            *output = data.len() as u32;
                            if let Some(destination) = buffers
                                .data1
                                .as_deref_mut()
                                .and_then(|b| b.get_mut(..data.len()))
                            {
                                destination.copy_from_slice(data);
                            }
                        }
                    }
                }
                return Ok(CommandOutcome::finished(false));
            }
            219 => {
                self.audio.change_count(command.data[0], command.data[1])?;
                return Ok(CommandOutcome::finished(false));
            }
            187 => {
                self.audio
                    .set_volume(command.data[0], command.data[1] as i32);
                return Ok(CommandOutcome::finished(false));
            }
            190 => {
                self.audio.set_pan(
                    command.data[0],
                    command.data[1] as i32,
                    host.sound_stereo() != 0,
                );
                return Ok(CommandOutcome::finished(false));
            }
            189 | 192 => {
                self.audio.start_ramp(
                    command.data[0],
                    command.data[1],
                    command.code == 192,
                    self.base.clock.elapsed(),
                );
                return Ok(CommandOutcome::finished(false));
            }
            193 | 194 | 196 | 197 => {
                if let Some(index) = self.audio.property_channel(command.data[0]) {
                    if let Some(bytes) = buffers.data1.as_deref() {
                        let bytes = read::range(
                            bytes,
                            0,
                            match command.code {
                                193 => 8,
                                197 => 4,
                                _ => 12,
                            },
                        )?;
                        let values: Vec<_> = bytes
                            .chunks_exact(4)
                            .map(|word| f32::from_le_bytes(word.try_into().unwrap()))
                            .collect();
                        let sound = &mut self.audio.channels[index];
                        if sound.source.is_some() {
                            match command.code {
                                193 => sound.distance_range[1] = values[1],
                                194 if host.sound_stereo() != 0 => {
                                    sound.set_position([values[0], values[1], values[2]]);
                                }
                                196 => sound.velocity = [values[0], values[1], values[2]],
                                197 => sound.doppler_factor = values[0],
                                _ => {}
                            }
                        }
                    } else if command.data[1] != 0 {
                        return Err(Error::new(0, "声音空间设置缺少记录缓冲区"));
                    }
                }
                self.audio.output_gains();
                return Ok(CommandOutcome::finished(false));
            }
            198 => {
                let bytes = buffers
                    .data1
                    .as_deref_mut()
                    .ok_or_else(|| Error::new(0, "声音渐变查询缺少结果缓冲区"))?;
                read::range(bytes, 0, 4)?;
                let value = self
                    .audio
                    .property_channel(command.data[0])
                    .map_or(0, |index| {
                        u32::from(self.audio.channels[index].ramps.active & 1)
                    });
                bytes[..4].copy_from_slice(&value.to_le_bytes());
                return Ok(CommandOutcome::finished(false));
            }
            188 | 191 => {
                *output = self
                    .audio
                    .property_channel(command.data[0])
                    .and_then(|index| {
                        let sound = &self.audio.channels[index];
                        if command.code == 188 {
                            sound.volume()
                        } else {
                            sound.pan()
                        }
                    })
                    .unwrap_or(0) as u32;
                return Ok(CommandOutcome::finished(false));
            }
            201 => {
                *output = self.audio.duration_ms(command.data[0]);
                return Ok(CommandOutcome::finished(false));
            }
            202 => {
                if let Some(index) = self.audio.property_channel(command.data[0]) {
                    *output = self.audio.channels[index].completed_passes() as u32;
                }
                return Ok(CommandOutcome::finished(false));
            }
            203 => {
                return Err(Error::new(0, "声音命令 203 的原入口未写入查询结果"));
            }
            204 => {
                self.audio
                    .register_group(command.data[0], buffers.data1.as_deref())?;
                return Ok(CommandOutcome::finished(false));
            }
            205 => {
                self.audio.remove_group(command.data[0]);
                return Ok(CommandOutcome::finished(false));
            }
            _ => {}
        }
        if command.code == 199 {
            if let Some(bytes) = buffers.data1.as_deref() {
                let bytes = read::range(bytes, 0, 48)?;
                let start = i64::from_le_bytes(bytes[32..40].try_into().unwrap());
                let end = i64::from_le_bytes(bytes[40..48].try_into().unwrap());
                self.audio.loops.register(&bytes[..32], start, end)?;
            }
            return Ok(CommandOutcome::finished(false));
        }
        if matches!(command.code, 180..=229) {
            return Err(Error::new(
                0,
                format!("声音对象命令 {} 尚未接入", command.code),
            ));
        }
        self.base
            .dispatch_command(kind, command, output, host, budget)
    }
    fn enqueue_message(&mut self, message: [u32; 4]) -> Result<()> {
        self.base.enqueue_message(message)
    }
    fn dispatch_message(
        &mut self,
        message: &mut [u32; 4],
        output: &mut u32,
        host: &mut dyn Host,
        budget: usize,
    ) -> Result<bool> {
        self.base.dispatch_message(message, output, host, budget)
    }
    fn request_delete(&mut self, host: &mut dyn Host, budget: usize) -> Result<bool> {
        if self.enabled && self.base.control.deletion_requested == 0 {
            self.base.request_delete(host, budget)?;
        }
        Ok(true)
    }
}

pub struct SoundFactory<F> {
    pub enabled: bool,
    pub fallback: F,
}

impl<F: ObjectFactory> ObjectFactory for SoundFactory<F> {
    fn external_storage(&self) -> crate::memory::SharedMemory {
        self.fallback.external_storage()
    }

    fn create_unloaded_ordinary(&mut self, id: u32) -> Result<Box<dyn TaskObject>> {
        self.fallback.create_unloaded_ordinary(id)
    }

    fn load_kcs_program(&mut self, name: &[u8]) -> Result<Option<crate::kcs::Program>> {
        self.fallback.load_kcs_program(name)
    }

    fn create(&mut self, id: u32, object_kind: u32, name: &[u8]) -> Result<Box<dyn TaskObject>> {
        if object_kind == kind::SOUND {
            Ok(Box::new(SoundObject::new(self.enabled)))
        } else {
            self.fallback.create(id, object_kind, name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Pcm, playback::Playback};
    use crate::{expression::State, kcs::CoreHost};

    fn output_state() -> SoundState {
        let mut sound = SoundState::default();
        let channel = &mut sound.channels[0];
        let pcm: crate::audio::Source = Pcm::new(8, 1, vec![8192, 16384, 24576, 16384])
            .unwrap()
            .into();
        channel.playback = Playback::new(&pcm, true, 0).unwrap();
        channel.source = Some(pcm);
        channel.requested_volume = 100.0;
        sound
    }

    #[test]
    fn completed_pass_queries_follow_links_and_preserve_invalid_output() {
        let mut numbers = State::new(0);
        let mut host = CoreHost::new(&mut numbers);
        for enabled in [true, false] {
            let mut sound = SoundObject::new(enabled);
            sound.audio.channels[5].playback.completed = 2;
            sound.audio.channels[5].linked = Some(37);
            sound.audio.channels[37].playback.completed = 0x1_0000_0004;
            for (channel, expected) in [
                (5, 4),
                (37, 4),
                (63, 0),
                (64, 0xabcdef01),
                (u32::MAX, 0xabcdef01),
            ] {
                let mut output = 0xabcdef01;
                sound
                    .dispatch_command(
                        kind::SOUND,
                        &Command {
                            sender: 0,
                            target: 1,
                            code: 202,
                            data: [channel, 0, 0],
                        },
                        &mut output,
                        &mut host,
                        1,
                    )
                    .unwrap();
                assert_eq!(output, if enabled { expected } else { 0 });
            }
        }
    }

    #[test]
    fn alternate_fade_promotes_the_incoming_loop_without_restarting_its_samples() {
        for (detached, change_volume) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut sound = SoundState::default();
            let old = Pcm::new(8, 1, vec![8192; 16]).unwrap().into();
            let new = Pcm::new(8, 1, (1..=16).map(|i| -256 * i).collect())
                .unwrap()
                .into();
            for (index, source, volume, name) in [(2, old, 80.0, b"old"), (34, new, 100.0, b"new")]
            {
                let channel = &mut sound.channels[index];
                channel.playback = Playback::new(&source, true, 0).unwrap();
                channel.source = Some(source);
                channel.file = name.to_vec();
                channel.requested_volume = volume;
            }
            let mut mixer = detached.then(|| sound.connect_output().unwrap());
            let mut render = |sound: &mut SoundState, expected: f32| {
                let mut samples = [0.0; 2];
                if let Some(mixer) = &mut mixer {
                    mixer.render(8, &mut samples).unwrap();
                } else {
                    sound.mix_stereo(8, &mut samples).unwrap();
                }
                assert_eq!(samples, [expected; 2]);
            };
            sound.start(2, 0, 150, 9).unwrap();
            sound.channels[2].linked = Some(34);
            sound.channels[34].parameters = [1, 4];
            sound.start(2, 0, 151, 11).unwrap();
            assert_eq!(sound.channel(34).unwrap().volume(), Some(0));
            render(&mut sound, 0.25 * 0.8);
            for (frame, (now, old, new)) in [(11, 60, 25), (12, 40, 50), (13, 20, 75), (15, 0, 100)]
                .into_iter()
                .enumerate()
            {
                let new = if change_volume && now > 12 { 50 } else { new };
                sound.update_idle(now, true).unwrap();
                assert_eq!(sound.channel(2).unwrap().volume(), Some(old));
                assert_eq!(sound.channel(34).unwrap().volume(), Some(new));
                let old_gain = old as f32 / 100.0;
                let new_gain = new as f32 / 100.0;
                render(
                    &mut sound,
                    0.25 * old_gain - (frame + 2) as f32 / 128.0 * new_gain,
                );
                if change_volume && now == 12 {
                    sound.set_volume(2, 50);
                }
            }
            assert_eq!(sound.channel(2).unwrap().file(), b"old");
            assert_eq!(sound.channel(34).unwrap().position_frames(), 5);
            sound.update_idle(16, true).unwrap();
            assert_eq!(sound.channel(2).unwrap().file(), b"new");
            assert_eq!(sound.property_channel(2), Some(2));
            assert_eq!(sound.channel(2).unwrap().started_tick(), 151);
            assert_eq!(sound.channel(2).unwrap().position_frames(), 5);
            assert!(sound.channel(34).unwrap().pcm().is_none());
            render(&mut sound, -6.0 / if change_volume { 256.0 } else { 128.0 });
            sound.set_volume(2, 50);
            render(&mut sound, -7.0 / 256.0);
            assert_eq!(sound.channel(2).unwrap().position_frames(), 7);
        }
    }

    #[test]
    fn explicit_alternate_ramp_releases_the_old_channel_when_finished_or_cancelled() {
        for cancel in [false, true] {
            let mut sound = output_state();
            sound.channels[32] = sound.channels[0].clone();
            sound.start(0, 0, 1, 10).unwrap();
            sound.start(32, 0, 2, 10).unwrap();
            sound.channels[0].linked = Some(32);
            sound.channels[32].parameters = [1, 4];
            sound.channels[32].pcm_volume = 55;
            sound.start_ramp(0, (4 << 16) | 100, false, 11);
            sound.update_idle(11, true).unwrap();
            assert_eq!(sound.channel(32).unwrap().volume(), Some(66));
            assert!(sound.channel(0).unwrap().is_playing());
            assert!(sound.channel(32).unwrap().is_playing());
            let volume = if cancel {
                sound.set_volume(0, 50);
                sound.update_idle(12, true).unwrap();
                50
            } else {
                sound.update_idle(15, true).unwrap();
                assert_eq!(sound.channel(32).unwrap().volume(), Some(100));
                assert!(sound.channel(0).unwrap().is_playing());
                sound.update_idle(16, true).unwrap();
                100
            };
            assert_eq!(sound.property_channel(0), Some(0));
            assert_eq!(sound.channel(0).unwrap().started_tick(), 2);
            assert_eq!(sound.channel(0).unwrap().volume(), Some(volume));
            assert!(sound.channel(32).unwrap().pcm().is_none());
            let mut samples = [0.0; 2];
            sound.mix_stereo(8, &mut samples).unwrap();
            assert_eq!(samples, [0.25 * volume as f32 / 100.0; 2]);
        }
    }

    #[test]
    fn grouped_release_fades_old_loop_out_of_both_mixers_and_keeps_new_music() {
        for connected in [false, true] {
            let mut sound = output_state();
            let old: crate::audio::Source = Pcm::new(8, 1, vec![8192; 4]).unwrap().into();
            let new: crate::audio::Source = Pcm::new(8, 1, vec![-4096; 4]).unwrap().into();
            for (channel, pcm) in sound.channels.iter_mut().zip([old, new]) {
                channel.playback = Playback::new(&pcm, true, 0).unwrap();
                channel.source = Some(pcm);
                channel.requested_volume = 100.0;
                channel.grouped = true;
            }
            let mut mixer = connected.then(|| sound.connect_output().unwrap());
            let render = |sound: &mut SoundState, mixer: &mut Option<super::super::Mixer>| {
                let mut samples = [0.0; 16];
                if let Some(mixer) = mixer {
                    mixer.render(16, &mut samples).unwrap();
                } else {
                    sound.mix_stereo(16, &mut samples).unwrap();
                }
                samples
            };
            sound.start(0, 0, 7, 0).unwrap();
            assert_eq!(render(&mut sound, &mut mixer), [0.25; 16]);
            sound.unload(0, 20).unwrap();
            sound.start(1, 0, 8, 0).unwrap();
            for (now, volume) in [(21, 88), (24, 74), (29, 0), (30, 0)] {
                sound.update_idle(now, true).unwrap();
                assert_eq!(sound.channel(0).unwrap().volume(), Some(volume));
                let expected = 0.25 * volume as f32 / 100.0 - 0.125;
                assert!(
                    render(&mut sound, &mut mixer)
                        .iter()
                        .all(|sample| (sample - expected).abs() < 0.000001)
                );
                if now == 24 {
                    sound.unload(0, now).unwrap();
                }
            }
            assert!(sound.channel(0).unwrap().is_playing());
            sound.update_idle(31, true).unwrap();
            assert!(sound.channel(0).unwrap().pcm().is_none());
            assert!(!sound.channel(0).unwrap().is_playing());
            assert_eq!(sound.channel(0).unwrap().started_tick(), u32::MAX);
            assert_eq!(sound.channel_time(0).unwrap(), 0);
            assert_eq!(render(&mut sound, &mut mixer), [-0.125; 16]);
            assert!(sound.channel(1).unwrap().is_playing());
        }
    }

    #[test]
    fn grouped_pause_and_stop_finish_the_fade_then_restore_gain_for_replay() {
        for code in [184, 185] {
            let mut sound = output_state();
            sound.channels[0].grouped = true;
            let mut mixer = sound.connect_output().unwrap();
            sound.start(0, 0, 7, 0).unwrap();
            mixer.render(8, &mut [0.0; 2]).unwrap();
            sound.control_pair(0, code, 0, 20).unwrap();
            assert!(sound.channel(0).unwrap().is_playing());
            sound.update_idle(30, true).unwrap();
            let mut samples = [1.0; 2];
            mixer.render(8, &mut samples).unwrap();
            assert_eq!(samples, [0.0; 2]);
            let position = sound.channel(0).unwrap().position_frames();
            sound.update_idle(31, true).unwrap();
            assert!(!sound.channel(0).unwrap().is_playing());
            assert!(sound.channel(0).unwrap().pcm().is_some());
            assert_eq!(sound.channel(0).unwrap().volume(), Some(100));
            mixer.render(8, &mut samples).unwrap();
            assert_eq!(samples, [0.0; 2]);
            assert_eq!(
                sound.channel(0).unwrap().position_frames(),
                if code == 184 { position } else { 0 }
            );
            sound.start(0, 0, 8, 0).unwrap();
            mixer.render(8, &mut samples).unwrap();
            assert_eq!(samples, [if code == 184 { 0.75 } else { 0.25 }; 2]);
        }
    }

    #[test]
    fn output_mixer_advances_without_task_updates_and_keeps_controls_and_progress() {
        let mut sound = output_state();
        let mut mixer = sound.connect_output().unwrap();
        assert!(sound.connect_output().is_err());
        assert!(sound.read_channel(0, 1).is_err());
        assert!(sound.mix_stereo(8, &mut [0.0; 2]).is_err());
        sound.start(0, 1, 7, 0).unwrap();
        assert!(sound.channel(0).unwrap().is_playing());
        let mut sample = [0.0; 2];
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.25; 2]);
        assert_eq!(sound.channel(0).unwrap().position_frames(), 1);
        sound.control_pair(0, 184, 0, 0).unwrap();
        assert!(!sound.channel(0).unwrap().is_playing());
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.0; 2]);
        sound.start(0, 1, 8, 0).unwrap();
        sound.set_volume(0, 50);
        sound.set_pan(0, -100, true);
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.25, 0.0]);
        let (mut mixer, tail) = std::thread::spawn(move || {
            let mut tail = [0.0; 6];
            mixer.render(8, &mut tail).unwrap();
            (mixer, tail)
        })
        .join()
        .unwrap();
        assert_eq!(tail, [0.375, 0.0, 0.25, 0.0, 0.0, 0.0]);
        assert!(!sound.channel(0).unwrap().is_playing());
        assert_eq!(sound.channel(0).unwrap().completed_passes(), 1);
        sound.set_volume(0, 100);
        sound.set_pan(0, 0, true);
        sound.start(0, 0, 9, 0).unwrap();
        mixer.render(8, &mut [0.0; 18]).unwrap();
        assert!(sound.channel(0).unwrap().is_playing());
        sound.change_count(0, 1).unwrap();
        mixer.render(8, &mut [0.0; 8]).unwrap();
        assert!(!sound.channel(0).unwrap().is_playing());
        sound.start(0, 2, 10, 0).unwrap();
        sound.control_pair(0, 185, 0, 0).unwrap();
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.0; 2]);
        assert_eq!(sound.channel(0).unwrap().position_frames(), 0);
        sound.start(0, 1, 11, 0).unwrap();
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.25; 2]);
        sound.unload(0, 0).unwrap();
        mixer.render(8, &mut sample).unwrap();
        assert_eq!(sample, [0.0; 2]);
    }

    #[test]
    fn returning_a_mixer_preserves_the_next_sample_and_pending_controls() {
        let mut reference = output_state();
        let mut sound = output_state();
        reference.start(0, 0, 1, 0).unwrap();
        sound.start(0, 0, 1, 0).unwrap();
        let mut mixer = sound.connect_output().unwrap();
        let mut other = output_state();
        let mut other_mixer = other.connect_output().unwrap();

        let (mut expected, mut actual) = ([0.0; 8], [0.0; 8]);
        reference.mix_stereo(12, &mut expected[..6]).unwrap();
        mixer.render(12, &mut actual[..6]).unwrap();
        assert_eq!(actual[..6], expected[..6]);
        assert!(sound.disconnect_output(&mut other_mixer).is_err());
        assert!(sound.connect_output().is_err());
        other.disconnect_output(&mut other_mixer).unwrap();

        reference.change_count(0, 2).unwrap();
        sound.change_count(0, 2).unwrap();
        reference.set_pan(0, -20, true);
        sound.set_pan(0, -20, true);
        sound.disconnect_output(&mut mixer).unwrap();
        assert!(mixer.render(12, &mut actual).is_err());
        reference.mix_stereo(12, &mut expected).unwrap();
        sound.mix_stereo(12, &mut actual).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(
            sound.channel(0).unwrap().remaining_plays(),
            reference.channel(0).unwrap().remaining_plays()
        );

        let mut replacement = sound.connect_output().unwrap();
        assert!(sound.disconnect_output(&mut mixer).is_err());
        reference.mix_stereo(12, &mut expected).unwrap();
        replacement.render(12, &mut actual).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn pending_output_controls_keep_newer_status_and_replacement_gain() {
        let mut sound = output_state();
        let mut mixer = sound.connect_output().unwrap();
        sound.start(0, 0, 1, 0).unwrap();
        mixer.render(8, &mut [0.0; 2]).unwrap();
        let progress = sound.channels[0].progress.as_ref().unwrap().clone();
        let status = progress.lock().unwrap();
        mixer.render(8, &mut [0.0; 2]).unwrap();
        drop(status);
        sound.control_pair(0, 185, 0, 0).unwrap();
        sound.start(0, 1, 2, 0).unwrap();
        assert!(sound.channel(0).unwrap().is_playing());
        mixer.render(8, &mut [0.0; 8]).unwrap();
        assert!(!sound.channel(0).unwrap().is_playing());
        sound.set_volume(0, 50);
        sound.channels[0].pcm_volume = 100;
        sound.output_replace(0);
        sound.start(0, 1, 3, 0).unwrap();
        let mut output = [0.0; 2];
        mixer.render(8, &mut output).unwrap();
        assert_eq!(output, [0.125; 2]);
        drop(mixer);
        assert!(sound.channel(0).unwrap().is_playing());
        let mut tail = [0.0; 8];
        sound.mix_stereo(8, &mut tail).unwrap();
        assert_eq!(tail, [0.25, 0.25, 0.375, 0.375, 0.25, 0.25, 0.0, 0.0]);
        assert!(!sound.channel(0).unwrap().is_playing());
    }

    #[test]
    fn configuration_notification_preserves_playback_and_marks_query_positions() {
        let mut numbers = State::new(0);
        let mut host = CoreHost::new(&mut numbers);
        let mut object = SoundObject::new(true);
        for index in [7, 11, 63] {
            let channel = &mut object.audio.channels[index];
            channel.source = Some(Pcm::new(8000, 1, vec![1, 2]).unwrap().into());
            channel.playback.playing = true;
        }
        object.audio.channels[7].grouped = true;
        object.audio.channels[7].linked = Some(11);
        object.audio.channels[11].playback.playing = false;
        for channel in &mut object.audio.channels {
            channel.allocation_flags = [37, 41];
            channel.ramps.remaining = [17.0, 19.0];
            channel.ramps.active = 3;
        }
        let command = Command {
            target: 1,
            sender: 37,
            code: 19,
            data: [u32::MAX; 3],
        };
        host.host.system_settings = Some(crate::settings::SystemSettings::default());
        for (modern, enabled) in [0, 1, 0x8000_0000]
            .into_iter()
            .flat_map(|modern| [1, 0x8000_0000, 0].map(|enabled| (modern, enabled)))
        {
            host.host.sound_config_enabled = modern;
            host.host.system_settings.as_mut().unwrap().jtalk_enabled = enabled;
            object.audio.channels[0].allocation_flags = [37, 41];
            object.audio.channels[0].ramps.remaining = [17.0, 19.0];
            let mut output = 99;
            let result = object
                .dispatch_command(kind::SOUND, &command, &mut output, &mut host, 1)
                .unwrap();
            assert!(result.done && !result.propagate);
            assert_eq!(output, 1);
            let first = &object.audio.channels[0];
            assert_eq!(
                first.allocation_flags,
                [if enabled == 0 { 1 } else { 37 }, 41]
            );
            assert_eq!(
                first.ramps.remaining,
                [if enabled == 0 { 0.0 } else { 17.0 }, 19.0]
            );
            for channel in &object.audio.channels[1..] {
                assert_eq!(channel.allocation_flags, [37, 41]);
                assert_eq!(channel.ramps.remaining, [17.0, 19.0]);
                assert_eq!(channel.ramps.active, 3);
            }
            assert!(object.audio.channels[7].is_playing());
            assert!(!object.audio.channels[11].is_playing());
        }
        host.host.system_settings = None;
        object.audio.channels[7].grouped = false;
        object.audio.channels[63].grouped = true;
        object.audio.channels[63].linked = Some(63);
        for _ in 0..2 {
            object
                .dispatch_command(kind::SOUND, &command, &mut 99, &mut host, 1)
                .unwrap();
            assert_eq!(object.audio.channels[1].allocation_flags, [1, 41]);
            assert_eq!(object.audio.channels[1].ramps.remaining, [0.0, 19.0]);
            assert!(object.audio.channels[63].is_playing());
        }
        object.base.control.deletion_requested = -1;
        let mut output = 99;
        object
            .dispatch_command(kind::SOUND, &command, &mut output, &mut host, 1)
            .unwrap();
        assert_eq!(output, 99);
        let mut disabled = SoundObject::new(false);
        disabled
            .dispatch_command(kind::SOUND, &command, &mut output, &mut host, 1)
            .unwrap();
        assert_eq!(output, 0);
    }
}
