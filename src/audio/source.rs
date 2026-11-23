use super::{Pcm, VorbisDecoder};
use crate::host::storage::{ReadSource, SharedSource};
use crate::{Error, Result, read};
use std::sync::Arc;

mod cache;
mod stream;
pub(super) use cache::Cache;
use stream::{Stream, Workers};

/// 可重复读取的音频来源；流式 Vorbis 先准备四秒采样，再由独立线程按需预取。
#[derive(Clone)]
pub struct Source {
    rate: u32,
    channels: u8,
    frames: usize,
    data: Data,
}

#[derive(Clone)]
enum Data {
    Pcm(Pcm),
    Streaming(Arc<Stream>),
}

impl From<Pcm> for Source {
    fn from(pcm: Pcm) -> Self {
        Self {
            rate: pcm.sample_rate(),
            channels: pcm.channels(),
            frames: pcm.frames(),
            data: Data::Pcm(pcm),
        }
    }
}

impl Source {
    pub fn from_vorbis(source: SharedSource, whole: bool) -> Result<Self> {
        let decoder = VorbisDecoder::from_shared(source.clone())?;
        Self::prepare(source, decoder, whole, None)
    }

    fn from_vorbis_on_session(source: SharedSource, workers: &mut Workers) -> Result<Self> {
        let decoder = VorbisDecoder::from_shared(source.clone())?;
        if super::pcm::sample_count(decoder.frames(), decoder.channels()).is_ok() {
            return Self::prepare(source, decoder, true, None);
        }
        // Release the host source here. The worker and mixer only retain owned bytes.
        let length = source.len()?;
        if length > read::MAX_BYTES as u64 {
            return Err(Error::new(0, "Ogg Vorbis 数据超过读取上限"));
        }
        let mut encoded = vec![0; length as usize];
        let mut offset = 0;
        for chunk in encoded.chunks_mut(1 << 20) {
            source.read_exact_at(offset, chunk)?;
            offset += chunk.len() as u64;
        }
        drop(decoder);
        drop(source);
        let owned: SharedSource = Arc::new(encoded);
        let decoder = VorbisDecoder::from_shared(owned.clone())?;
        Self::prepare(owned, decoder, false, Some(workers))
    }

    fn prepare(
        source: SharedSource,
        mut decoder: VorbisDecoder<'static, dyn ReadSource>,
        whole: bool,
        workers: Option<&mut Workers>,
    ) -> Result<Self> {
        let rate = decoder.sample_rate();
        let channels = decoder.channels();
        let frames = decoder.frames();
        let prefill_frames = (u64::from(rate) * 4).min(frames as u64) as usize;
        let prefill = super::pcm::sample_count(prefill_frames, channels)?;
        let mut samples = Vec::new();
        if whole || frames <= prefill_frames {
            super::pcm::sample_count(frames, channels)?;
            while let Some(packet) = decoder.read_packet()? {
                samples.extend(packet);
            }
            return Pcm::new(rate, channels, samples).map(Self::from);
        }
        while samples.len() < prefill {
            let Some(packet) = decoder.read_packet()? else {
                break;
            };
            samples.extend(packet);
        }
        let stream = Stream::new(
            channels,
            frames,
            samples.into(),
            source,
            move |seek| {
                if let Some(frame) = seek {
                    decoder.seek_frame(frame)?;
                }
                decoder.read_packet()
            },
            workers,
        )?;
        Ok(Self {
            rate,
            channels,
            frames,
            data: Data::Streaming(Arc::new(stream)),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn channels(&self) -> u8 {
        self.channels
    }
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// 显式解码并缓存完整 PCM；整段数据仍受 PCM 容量上限约束。
    pub fn pcm(&self) -> Result<&Pcm> {
        match &self.data {
            Data::Pcm(pcm) => Ok(pcm),
            Data::Streaming(stream) => stream.pcm(),
        }
    }

    /// 读取完整采样帧；所需数据仍在预取时等待，失败保留输出。
    pub fn read_frames(&self, offset: usize, output: &mut [i16]) -> Result<()> {
        self.read(offset, output, true).map(|_| ())
    }

    /// 数据或缓冲锁暂不可用时返回 false 并保留输出，不等待解码线程。
    pub fn try_read_frames(&self, offset: usize, output: &mut [i16]) -> Result<bool> {
        self.read(offset, output, false)
    }

    fn read(&self, offset: usize, output: &mut [i16], wait: bool) -> Result<bool> {
        let channels = self.channels as usize;
        if output.len() > read::MAX_BYTES / 2
            || !output.len().is_multiple_of(channels)
            || offset
                .checked_add(output.len() / channels)
                .is_none_or(|end| end > self.frames)
        {
            return Err(Error::new(0, "声音来源读取范围、容量或采样帧对齐无效"));
        }
        if output.is_empty() {
            return Ok(true);
        }
        let start = offset * channels;
        match &self.data {
            Data::Pcm(pcm) => {
                output.copy_from_slice(&pcm.samples()[start..start + output.len()]);
                Ok(true)
            }
            Data::Streaming(stream) => stream.read(start, output, wait),
        }
    }

    #[cfg(test)]
    fn prefetched(
        rate: u32,
        channels: u8,
        frames: usize,
        prefix: Vec<i16>,
        next: impl FnMut(Option<usize>) -> Result<Option<Vec<i16>>> + Send + 'static,
    ) -> Result<Self> {
        let stream = Stream::new(
            channels,
            frames,
            prefix.into(),
            Arc::new(Vec::new()),
            next,
            None,
        )?;
        Ok(Self {
            rate,
            channels,
            frames,
            data: Data::Streaming(Arc::new(stream)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn oversized_stream_releases_host_source_before_prefetch_and_stops_with_session() {
        struct HostSource(Vec<u8>, std::thread::ThreadId, mpsc::Sender<()>);

        impl ReadSource for HostSource {
            fn len(&self) -> Result<u64> {
                assert_eq!(std::thread::current().id(), self.1);
                Ok(self.0.len() as u64)
            }

            fn read_at(&self, offset: u64, output: &mut [u8]) -> Result<usize> {
                assert_eq!(std::thread::current().id(), self.1);
                self.0.read_at(offset, output)
            }
        }

        impl Drop for HostSource {
            fn drop(&mut self) {
                assert_eq!(std::thread::current().id(), self.1);
                self.2.send(()).unwrap();
            }
        }

        let bytes = include_bytes!("../../tests/fixtures/audio/stereo-8000-stream.ogg");
        let expected = super::super::decode_vorbis(bytes).unwrap();
        let mut oversized = bytes.to_vec();
        // Only the declared length needs to cross the cap. Play from the valid
        // leading pages and leave the synthetic tail unread.
        let last_page = bytes.windows(4).rposition(|page| page == b"OggS").unwrap();
        let frames = read::MAX_BYTES / 4 + 1;
        oversized[last_page + 6..last_page + 14].copy_from_slice(&(frames as u64).to_le_bytes());
        oversized[last_page + 22..last_page + 26].fill(0);
        let mut crc = 0u32;
        for &byte in &oversized[last_page..] {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                let high_bit = crc & (1 << 31) != 0;
                crc <<= 1;
                if high_bit {
                    crc ^= 0x04c11db7;
                }
            }
        }
        oversized[last_page + 22..last_page + 26].copy_from_slice(&crc.to_le_bytes());
        let (closed, close) = mpsc::channel();
        let mut cache = Cache::default();
        let source = cache
            .load_on_session(Arc::new(HostSource(
                oversized,
                std::thread::current().id(),
                closed,
            )))
            .unwrap();
        close.try_recv().unwrap();
        assert_eq!(source.frames(), frames);
        assert!(source.pcm().is_err());
        let start = 33_000;
        let mut output = [0; 512];
        source.read_frames(start, &mut output).unwrap();
        assert_eq!(
            output,
            expected.samples()[start * 2..start * 2 + output.len()]
        );

        drop(cache);
        assert!(source.read_frames(start, &mut output).is_err());
    }

    #[test]
    fn streaming_stereo_seeks_across_prefetch_windows_without_changing_samples() {
        let bytes = include_bytes!("../../tests/fixtures/audio/stereo-8000-stream.ogg");
        let expected = super::super::decode_vorbis(bytes).unwrap();
        let source = Source::from_vorbis(Arc::new(bytes.to_vec()), false).unwrap();
        for frame in [90000, 33001, 70000, expected.frames() - 257, 0, 64017] {
            let count = (expected.frames() - frame).min(512) * 2;
            let mut output = vec![0; count];
            source.read_frames(frame, &mut output).unwrap();
            assert_eq!(output, expected.samples()[frame * 2..frame * 2 + count]);
        }
        assert_eq!(source.pcm().unwrap(), &expected);
    }

    #[test]
    fn streamed_vorbis_preserves_prefix_tail_and_complete_pcm() {
        let bytes = include_bytes!("../../tests/fixtures/audio/mono-8000-long.ogg");
        let expected = super::super::decode_vorbis(bytes).unwrap();
        let source = Source::from_vorbis(Arc::new(bytes.to_vec()), false).unwrap();
        assert!(matches!(source.data, Data::Streaming(_)));
        assert_eq!(source.sample_rate(), expected.sample_rate());
        assert_eq!(source.channels(), expected.channels());
        assert_eq!(source.frames(), expected.frames());
        let mut prefix = [0; 256];
        source.read_frames(0, &mut prefix).unwrap();
        assert_eq!(prefix, expected.samples()[..prefix.len()]);
        let mut tail = [0; 257];
        source
            .read_frames(expected.frames() - tail.len(), &mut tail)
            .unwrap();
        assert_eq!(tail, expected.samples()[expected.frames() - tail.len()..]);
        assert_eq!(source.pcm().unwrap(), &expected);
        let clone = source.clone();
        drop(source);
        assert_eq!(clone.pcm().unwrap(), &expected);
        let mut invalid = [7; 2];
        assert!(clone.try_read_frames(clone.frames(), &mut invalid).is_err());
        assert_eq!(invalid, [7; 2]);
    }

    #[test]
    fn pending_reads_preserve_output_and_wake_with_data_or_errors() {
        for fail in [false, true] {
            let (sender, receiver) = mpsc::channel::<Result<Option<Vec<i16>>>>();
            let source =
                Source::prefetched(1, 2, 4, vec![1, 2, 3, 4], move |_| receiver.recv().unwrap())
                    .unwrap();
            let mut output = [77; 4];
            assert!(source.try_read_frames(0, &mut output).unwrap());
            assert_eq!(output, [1, 2, 3, 4]);
            output.fill(77);
            assert!(!source.try_read_frames(2, &mut output).unwrap());
            assert_eq!(output, [77; 4]);
            let Data::Streaming(shared) = &source.data else {
                unreachable!()
            };
            let guard = shared.state.buffer.lock().unwrap();
            assert!(source.try_read_frames(0, &mut output).unwrap());
            output.fill(77);
            assert!(!source.try_read_frames(2, &mut output).unwrap());
            assert_eq!(output, [77; 4]);
            assert!(source.try_read_frames(4, &mut []).unwrap());
            drop(guard);
            let waiting = source.clone();
            let worker = std::thread::spawn(move || {
                let mut output = [77; 4];
                (waiting.read_frames(2, &mut output), output)
            });
            if fail {
                sender
                    .send(Err(Error::new(19, "synthetic decode failure")))
                    .unwrap();
                assert_eq!(
                    worker.join().unwrap(),
                    (Err(Error::new(19, "synthetic decode failure")), [77; 4])
                );
                assert_eq!(
                    source.try_read_frames(2, &mut [0; 4]).unwrap_err().offset,
                    19
                );
            } else {
                sender.send(Ok(Some(vec![5, 6, 7, 8]))).unwrap();
                assert_eq!(worker.join().unwrap(), (Ok(()), [5, 6, 7, 8]));
            }
        }
    }

    #[test]
    fn releasing_the_source_cancels_prefetch_after_the_current_packet() {
        struct Producer {
            entered: mpsc::Sender<()>,
            proceed: mpsc::Receiver<()>,
            dropped: mpsc::Sender<()>,
        }
        impl Producer {
            fn packet(&self) -> Result<Option<Vec<i16>>> {
                self.entered.send(()).unwrap();
                self.proceed.recv().unwrap();
                Ok(Some(vec![3, 4]))
            }
        }
        impl Drop for Producer {
            fn drop(&mut self) {
                let _ = self.dropped.send(());
            }
        }
        let (entered, enter_receiver) = mpsc::channel();
        let (proceed, proceed_receiver) = mpsc::channel();
        let (dropped, drop_receiver) = mpsc::channel();
        let producer = Producer {
            entered,
            proceed: proceed_receiver,
            dropped,
        };
        let source = Source::prefetched(1, 1, 4, vec![1, 2], move |_| producer.packet()).unwrap();
        enter_receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        let Data::Streaming(shared) = &source.data else {
            unreachable!()
        };
        let weak = Arc::downgrade(shared);
        drop(source);
        assert!(weak.upgrade().is_none());
        proceed.send(()).unwrap();
        drop_receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}
