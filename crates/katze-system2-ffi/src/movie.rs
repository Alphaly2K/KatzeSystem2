use super::{Bytes, Failure, FfiResult, OK, Status, boundary, check_span, ptr, read_info, view};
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
use std::ffi::c_void;

#[repr(C)]
pub struct MovieInput {
    len: u64,
    source: *const c_void,
    read_at: unsafe extern "C" fn(*const c_void, u64, *mut u8, usize, *mut usize) -> Status,
}

#[repr(C)]
#[derive(Default)]
pub struct Metadata {
    width: u32,
    height: u32,
    sample_rate: u32,
    frame_rate: f64,
    duration: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct Output {
    decoded_until: f64,
    video_time: f64,
    audio_time: f64,
    video_bgra: Bytes,
    pcm: *const f32,
    pcm_samples: usize,
    ended: u32,
}

pub type Open = unsafe extern "C" fn(u64, *const MovieInput, *mut u64, *mut Metadata) -> Status;
pub type Advance = unsafe extern "C" fn(u64, u64, f64, *mut Output) -> Status;
pub type Rewind = unsafe extern "C" fn(u64, u64) -> Status;
pub type Close = unsafe extern "C" fn(u64, u64);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MovieHostV1 {
    struct_size: u32,
    reserved: u32,
    context: u64,
    open: Option<Open>,
    advance: Option<Advance>,
    rewind: Option<Rewind>,
    close: Option<Close>,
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
    pub(super) unsafe fn read(info: *const MovieHostV1) -> FfiResult<Self> {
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

unsafe extern "C" fn read_input(
    source: *const c_void,
    offset: u64,
    out: *mut u8,
    capacity: usize,
    out_read: *mut usize,
) -> Status {
    boundary(|| {
        let source = source.cast::<SharedSource>();
        check_span(source, 1)?;
        check_span(out_read, 1)?;
        check_span(out, capacity)?;
        unsafe { out_read.write(0) };
        if capacity == 0 {
            return Ok(());
        }
        let source = unsafe { &*source };
        let available = source
            .len()
            .map_err(Failure::runtime)?
            .saturating_sub(offset);
        let length = capacity
            .min(1 << 20)
            .min(available.try_into().unwrap_or(usize::MAX));
        if length == 0 {
            return Ok(());
        }
        let mut buffer = vec![0; length];
        let read = source
            .read_at(offset, &mut buffer)
            .map_err(Failure::runtime)?;
        if read > buffer.len() {
            return Err(Failure::runtime("Movie source returned too many bytes"));
        }
        unsafe {
            ptr::copy_nonoverlapping(buffer.as_ptr(), out, read);
            out_read.write(read);
        }
        Ok(())
    })
}

impl MovieDecoderFactory for Factory {
    fn open(&self, source: SharedSource) -> Result<Box<dyn MovieDecoder>> {
        let source = Box::new(source);
        let input = MovieInput {
            len: source.len()?,
            source: ptr::from_ref(source.as_ref()).cast(),
            read_at: read_input,
        };
        let mut data = Metadata::default();
        let mut token = 0;
        check_status(
            unsafe { (self.open)(self.context, &input, &mut token, &mut data) },
            "open",
        )?;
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
