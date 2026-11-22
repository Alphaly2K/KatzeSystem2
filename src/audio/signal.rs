use super::{SoundState, output::Action};
use crate::{Error, Result, read};
use std::{num::NonZeroU32, sync::Arc};

pub(crate) const SIGNAL_WINDOWS: usize = 80;
pub(super) type SignalWindow = [u32; SIGNAL_WINDOWS];

#[derive(Clone)]
pub(super) struct AuthoredSignal {
    period_ms: NonZeroU32,
    levels: Arc<[u16]>,
}

impl AuthoredSignal {
    pub(super) fn parse(bytes: &[u8]) -> Result<Option<Self>> {
        if !bytes.starts_with(b"PVL\0") {
            return Ok(None);
        }
        let count = read::u32_at(bytes, 8)? as usize;
        let period_ms = NonZeroU32::new(read::u32_at(bytes, 12)?)
            .ok_or_else(|| Error::new(12, "声音电平表的采样间隔为零"))?;
        let len = count
            .checked_mul(2)
            .filter(|&len| len <= read::MAX_BYTES)
            .ok_or_else(|| Error::new(8, "声音电平表的采样数量超过上限"))?;
        let levels = read::range(bytes, 16, len)?
            .chunks_exact(2)
            .map(|value| u16::from_le_bytes(value.try_into().unwrap()))
            .collect();
        Ok(Some(Self { period_ms, levels }))
    }

    pub(super) fn levels_from(&self, elapsed_ms: u32) -> &[u16] {
        let index = (elapsed_ms / self.period_ms.get()) as usize;
        self.levels.get(index..).unwrap_or_default()
    }
}

impl SoundState {
    /// 启用物理通道的信号测量；逻辑通道先沿当前备用通道解析。
    pub fn set_signal_enabled(&mut self, channel: u32, enabled: bool) {
        if let Some(index) = self.property_channel(channel) {
            self.channels[index].signal_enabled = enabled;
            self.channels[index].playback.set_signal_enabled(enabled);
            self.output_action(index, Action::Signal(enabled));
        }
    }

    pub(super) fn signal_level_at(&self, channel: u32, time_ms: u32) -> u32 {
        let Some(index) = self.property_channel(channel) else {
            return 0;
        };
        let sound = &self.channels[index];
        if let Some(signal) = &sound.authored_signal {
            return signal
                .levels_from(time_ms.wrapping_sub(sound.started_tick))
                .first()
                .copied()
                .map_or(0, u32::from);
        }
        self.signal_level(channel)
    }

    pub(super) fn write_signal_window(
        &self,
        channel: u32,
        time_ms: u32,
        output: Option<&mut [u8]>,
    ) -> usize {
        let Some(index) = self.property_channel(channel) else {
            return 0;
        };
        let sound = &self.channels[index];
        let Some(output) = output else {
            return if sound.authored_signal.is_some() || sound.source.is_some() {
                SIGNAL_WINDOWS
            } else {
                0
            };
        };
        if let Some(signal) = &sound.authored_signal {
            output.fill(0);
            let levels = signal.levels_from(time_ms.wrapping_sub(sound.started_tick));
            let count = levels.len().min(output.len() / 4);
            for (word, &level) in output.chunks_exact_mut(4).zip(levels) {
                word.copy_from_slice(&u32::from(level).to_le_bytes());
            }
            return count;
        }
        let window = match &sound.progress {
            Some(progress) => {
                progress
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .signal
            }
            None => sound.pcm_signal_window(),
        };
        let Some(window) = window else {
            return 0;
        };
        for (word, level) in output.chunks_exact_mut(4).zip(window) {
            word.copy_from_slice(&level.to_le_bytes());
        }
        SIGNAL_WINDOWS.min(output.len() / 4)
    }

    /// 返回当前播放窗口的原始 PCM 变化量，独立于音量和声像。
    pub fn signal_level(&self, channel: u32) -> u32 {
        let Some(index) = self.property_channel(channel) else {
            return 0;
        };
        let sound = &self.channels[index];
        if let Some(progress) = &sound.progress {
            return progress
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .signal
                .as_ref()
                .map_or(0, |window| window[0]);
        }
        sound
            .source
            .as_ref()
            .map_or(0, |source| sound.playback.signal_level(source))
    }
}

#[derive(Clone)]
pub(super) struct Signal {
    enabled: bool,
    step: usize,
    values: SignalWindow,
}

impl Default for Signal {
    fn default() -> Self {
        Self {
            enabled: false,
            step: 0,
            values: [0; SIGNAL_WINDOWS],
        }
    }
}

impl Signal {
    pub(super) fn new(rate: u32, channels: u8) -> Self {
        Self {
            step: (rate.wrapping_mul(u32::from(channels) * 2) / 2 / 10) as usize,
            ..Self::default()
        }
    }
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(super) fn level(&self, position: usize, channels: u8) -> u32 {
        self.levels_from(position, channels)
            .first()
            .copied()
            .unwrap_or(0)
    }
    pub(super) fn levels_from(&self, position: usize, channels: u8) -> &[u32] {
        position
            .saturating_mul(usize::from(channels) * 2)
            .checked_div(self.step)
            .and_then(|index| self.values.get(index..))
            .unwrap_or_default()
    }
    pub(super) fn refresh(&mut self, samples: &[i16], channels: u8) {
        if !self.enabled {
            return;
        }
        for (index, value) in self.values.iter_mut().enumerate() {
            *value = measure_range(samples, index * self.step, self.step, channels);
        }
    }
    pub(super) fn set_values(&mut self, values: SignalWindow) {
        self.values = values;
    }
    pub(super) fn step(&self) -> usize {
        self.step
    }
}

pub(super) fn measure_range(samples: &[i16], start: usize, length: usize, channels: u8) -> u32 {
    let end = (start + length).min(samples.len() * 2);
    if start >= end {
        return 0;
    }
    if start.is_multiple_of(2) && end.is_multiple_of(2) {
        return measure(&samples[start / 2..end / 2], channels);
    }
    let read = |position: usize| {
        let low = samples[position / 2].to_le_bytes()[position % 2];
        let high = samples[position.div_ceil(2)].to_le_bytes()[(position + 1) % 2];
        i16::from_le_bytes([low, high])
    };
    let values: Vec<_> = (start..end.saturating_sub(1))
        .step_by(2)
        .map(read)
        .collect();
    measure(&values, channels)
}

pub(super) fn measure(samples: &[i16], channels: u8) -> u32 {
    let channels = usize::from(channels);
    let frames = samples.len() / channels;
    if frames == 0 {
        return 0;
    }
    let mut sum = 0u32;
    for pair in samples.windows(channels * 2).step_by(channels) {
        let difference: u32 = pair[..channels]
            .iter()
            .zip(&pair[channels..])
            .map(|(&a, &b)| (i32::from(a) - i32::from(b)).unsigned_abs())
            .sum();
        sum = sum.wrapping_add(difference / channels as u32);
    }
    sum / frames as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Pcm, Source, playback::Playback};

    #[test]
    fn signal_windows_follow_raw_buffered_and_streamed_samples_on_both_mixing_paths() {
        assert_eq!(measure(&[0, 1000, -1000, 3000], 1), 1750);
        assert_eq!(
            measure(&[0, 0, 1000, -1000, -1000, 1000, 3000, -3000], 2),
            1750
        );
        assert_eq!(measure(&[20000; 8], 1), 0);
        let mut signal = Signal::new(80, 1);
        signal.set_enabled(true);
        signal.refresh(&[0, 1000, -1000, 3000], 1);
        assert_eq!(signal.level(0, 1), 1750);
        signal.set_enabled(false);
        signal.refresh(&[20000; 4], 1);
        assert_eq!(signal.level(0, 1), 1750);
        for whole in [false, true] {
            for connected in [false, true] {
                for initially_enabled in [false, true] {
                    let source: Source = Pcm::new(80, 1, [0, 4000, 0, 4000].repeat(200))
                        .unwrap()
                        .into();
                    let mut playback = Playback::new(&source, whole, 0).unwrap();
                    playback.prepare_signal(&source, initially_enabled).unwrap();
                    playback.start(&source, 1, [0, -1]).unwrap();
                    let mut sound = SoundState::default();
                    sound.channels[3].source = Some(source);
                    sound.channels[3].playback = playback;
                    sound.channels[3].signal_enabled = initially_enabled;
                    sound.channels[0].linked = Some(3);
                    assert_eq!(
                        sound.signal_level(0),
                        if initially_enabled { 3000 } else { 0 }
                    );
                    let mut mixer = connected.then(|| sound.connect_output().unwrap());
                    sound.set_signal_enabled(0, true);
                    sound.set_volume(0, 0);
                    for index in 0..100 {
                        let mut samples = [0.; 8];
                        if let Some(mixer) = &mut mixer {
                            mixer.render(80, &mut samples).unwrap();
                        } else {
                            sound.mix_stereo(80, &mut samples).unwrap();
                        }
                        assert_eq!(samples, [0.; 8]);
                        let level = if whole && index >= 79 { 0 } else { 3000 };
                        assert_eq!(sound.signal_level(0), level);
                        let mut window = [0; 8];
                        assert_eq!(sound.write_signal_window(0, 0, Some(&mut window)), 2);
                        assert_eq!(u32::from_le_bytes(window[..4].try_into().unwrap()), level);
                        if index == 1 {
                            assert_eq!(u32::from_le_bytes(window[4..].try_into().unwrap()), 3000);
                        }
                    }
                    sound.set_signal_enabled(0, false);
                    assert_eq!(sound.signal_level(0), if whole { 0 } else { 3000 });
                    assert_eq!(sound.signal_level(64), 0);
                    assert_eq!(sound.signal_level(u32::MAX), 0);
                }
            }
        }
    }
}
