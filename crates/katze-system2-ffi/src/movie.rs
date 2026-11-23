use super::{Bytes, Failure, FfiResult, OK, Status, read_info, source::SourceReader, view};
use katze_system2::{
    Error, Result,
    host::{
        graphics::Surface,
        movie::{
            MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieFrame, MovieMetadata,
        },
        storage::SharedSource,
    },
};

#[repr(C)]
#[derive(Default)]
pub struct Metadata {
    pub width: u32,
    pub height: u32,
    pub sample_rate: u32,
    pub frame_rate: f64,
    pub duration: f64,
}

#[repr(C)]
pub struct Output {
    pub decoded_until: f64,
    pub video_time: f64,
    pub audio_time: f64,
    pub video_bgra: Bytes,
    pub pcm: *const f32,
    pub pcm_samples: usize,
    pub ended: u32,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            decoded_until: 0.,
            video_time: 0.,
            audio_time: 0.,
            video_bgra: Bytes::default(),
            pcm: std::ptr::null(),
            pcm_samples: 0,
            ended: 0,
        }
    }
}

pub type Open = unsafe extern "C" fn(u64, *const SourceReader, *mut u64, *mut Metadata) -> Status;
pub type Advance = unsafe extern "C" fn(u64, u64, f64, *mut Output) -> Status;
pub type Rewind = unsafe extern "C" fn(u64, u64) -> Status;
pub type Close = unsafe extern "C" fn(u64, u64);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MovieHostCallbacks {
    pub struct_size: u32,
    pub reserved: u32,
    pub context: u64,
    pub open: Option<Open>,
    pub advance: Option<Advance>,
    pub rewind: Option<Rewind>,
    pub close: Option<Close>,
}

#[derive(Clone, Copy)]
pub(super) struct Factory {
    context: u64,
    open: Open,
    advance: Advance,
    rewind: Rewind,
    close: Close,
}

impl Factory {
    pub(super) unsafe fn read(info: *const MovieHostCallbacks) -> FfiResult<Self> {
        let info = unsafe { read_info(info)? };
        if info.reserved != 0 {
            return Err(Failure::invalid("Movie host reserved field must be zero"));
        }
        let (Some(open), Some(advance), Some(rewind), Some(close)) =
            (info.open, info.advance, info.rewind, info.close)
        else {
            return Err(Failure::invalid("Movie host callbacks are required"));
        };
        Ok(Self {
            context: info.context,
            open,
            advance,
            rewind,
            close,
        })
    }
}

fn check_status(status: Status, operation: &str) -> Result<()> {
    if status == OK {
        Ok(())
    } else {
        Err(Error::new(
            0,
            format!("Host movie {operation} returned {status}"),
        ))
    }
}

impl MovieDecoderFactory for Factory {
    fn open(&self, source: SharedSource) -> Result<Box<dyn MovieDecoder>> {
        let source = Box::new(source);
        let input = SourceReader::new(&source)?;
        let mut data = Metadata::default();
        let mut token = 0;
        let status = unsafe { (self.open)(self.context, &input, &mut token, &mut data) };
        #[cfg(feature = "builtin-mpeg")]
        if status == super::ABSENT {
            return katze_system2::movie::MpegDecoderFactory.open(*source);
        }
        check_status(status, "open")?;
        Ok(Box::new(Decoder {
            factory: *self,
            token,
            _source: source,
            metadata: MovieMetadata {
                size: [data.width, data.height],
                sample_rate: data.sample_rate,
                frame_rate: data.frame_rate,
                duration: data.duration,
            },
            time: 0.,
        }))
    }
}

struct Decoder {
    factory: Factory,
    token: u64,
    // The host can use the input source until its close callback returns.
    _source: Box<SharedSource>,
    metadata: MovieMetadata,
    time: f64,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { (self.factory.close)(self.factory.context, self.token) };
    }
}

impl MovieDecoder for Decoder {
    fn metadata(&self) -> MovieMetadata {
        self.metadata
    }

    fn time(&self) -> f64 {
        self.time
    }

    fn rewind(&mut self) -> Result<()> {
        check_status(
            unsafe { (self.factory.rewind)(self.factory.context, self.token) },
            "rewind",
        )?;
        self.time = 0.;
        Ok(())
    }

    fn advance(&mut self, seconds: f64) -> Result<MovieDecoded> {
        let mut output = Output::default();
        check_status(
            unsafe {
                (self.factory.advance)(self.factory.context, self.token, seconds, &mut output)
            },
            "advance",
        )?;
        let video = if output.video_bgra.len != 0 {
            let [width, height] = self.metadata.size.map(|x| x as usize);
            if width.checked_mul(height).and_then(|n| n.checked_mul(4))
                != Some(output.video_bgra.len)
            {
                return Err(Error::new(
                    0,
                    "Host movie BGRA length does not match the frame size",
                ));
            }
            let pixels = unsafe { view(output.video_bgra.data, output.video_bgra.len) }
                .map_err(|_| Error::new(0, "Invalid host movie BGRA buffer"))?;
            Some(MovieFrame {
                time: output.video_time,
                surface: Surface::from_bgra(self.metadata.size, pixels.to_vec())?,
            })
        } else {
            None
        };
        let audio = if output.pcm_samples != 0 {
            if output.pcm_samples % 2 != 0 || output.pcm_samples > 16 * 1024 * 1024 {
                return Err(Error::new(0, "Invalid host movie stereo sample count"));
            }
            let samples = unsafe { view(output.pcm, output.pcm_samples) }
                .map_err(|_| Error::new(0, "Invalid host movie PCM buffer"))?;
            Some(MovieAudio {
                time: output.audio_time,
                samples: samples.to_vec(),
            })
        } else {
            None
        };
        self.time = output.decoded_until;
        Ok(MovieDecoded {
            video,
            audio,
            ended: output.ended != 0,
        })
    }
}
