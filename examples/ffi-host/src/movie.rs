use super::{ABSENT, ERROR, OK, support::movie_decoder::Ffmpeg};
use katze_system2::host::movie::{MovieDecoded, MovieDecoder};
use katze_system2_ffi::host_types::{
    Bytes, MovieHostCallbacks, MovieMetadata, MovieOutput, SourceReader,
};
use std::{io::Write, ptr};

const EBML: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
const MAX_MOVIE_BYTES: u64 = 256 * 1024 * 1024;

static CALLBACKS: MovieHostCallbacks = MovieHostCallbacks {
    struct_size: size_of::<MovieHostCallbacks>() as u32,
    reserved: 0,
    context: 0,
    open: Some(open),
    advance: Some(advance),
    rewind: Some(rewind),
    close: Some(close),
};

pub(super) fn callbacks() -> *const MovieHostCallbacks {
    if std::env::var_os("KATZE_FFMPEG_MOVIES").is_some_and(|value| value == "1") {
        &CALLBACKS
    } else {
        ptr::null()
    }
}

struct Movie {
    decoder: Box<dyn MovieDecoder>,
    output: Option<MovieDecoded>,
}

unsafe fn read(input: &SourceReader, mut offset: u64, mut bytes: &mut [u8]) -> bool {
    while !bytes.is_empty() {
        let capacity = bytes.len().min(1 << 20);
        let mut used = 0;
        let status = unsafe {
            (input.read_at)(
                input.source,
                offset,
                bytes.as_mut_ptr(),
                capacity,
                &mut used,
            )
        };
        if status != OK || used == 0 || used > capacity {
            return false;
        }
        offset += used as u64;
        bytes = &mut bytes[used..];
    }
    true
}

unsafe extern "C" fn open(
    _: u64,
    input: *const SourceReader,
    token: *mut u64,
    metadata: *mut MovieMetadata,
) -> i32 {
    let input = unsafe { &*input };
    let mut prefix = [0; EBML.len()];
    if input.len < prefix.len() as u64 {
        return ABSENT;
    }
    if !unsafe { read(input, 0, &mut prefix) } {
        return ERROR;
    }
    if prefix != EBML {
        return ABSENT;
    }
    if input.len > MAX_MOVIE_BYTES {
        eprintln!("WebM exceeds the example host's encoded movie limit");
        return ERROR;
    }
    // A subprocess may close stdin before consuming the entire movie.
    // Pass independent file handles so it cannot raise SIGPIPE in the host.
    let mut file = match tempfile::NamedTempFile::new() {
        Ok(file) => file,
        Err(error) => return report(error),
    };
    if let Err(error) = file.write_all(&prefix) {
        return report(error);
    }
    let mut buffer = vec![0; 1 << 20];
    let mut offset = prefix.len() as u64;
    while offset < input.len {
        let count = (input.len - offset).min(buffer.len() as u64) as usize;
        let chunk = &mut buffer[..count];
        if !unsafe { read(input, offset, chunk) } {
            return ERROR;
        }
        if let Err(error) = file.write_all(chunk) {
            return report(error);
        }
        offset += count as u64;
    }
    let decoder = match Ffmpeg::open_file(move || file.reopen()) {
        Ok(decoder) => decoder,
        Err(error) => return report(error),
    };
    let info = decoder.metadata();
    unsafe {
        metadata.write(MovieMetadata {
            width: info.size[0],
            height: info.size[1],
            sample_rate: info.sample_rate,
            frame_rate: info.frame_rate,
            duration: info.duration,
        });
        token.write(Box::into_raw(Box::new(Movie {
            decoder,
            output: None,
        })) as u64);
    }
    OK
}

unsafe extern "C" fn advance(_: u64, token: u64, seconds: f64, out: *mut MovieOutput) -> i32 {
    let movie = unsafe { &mut *(token as *mut Movie) };
    movie.output = match movie.decoder.advance(seconds) {
        Ok(output) => Some(output),
        Err(error) => return report(error),
    };
    let decoded = movie.output.as_ref().unwrap();
    let mut frame = MovieOutput {
        decoded_until: movie.decoder.time(),
        ended: u32::from(decoded.ended),
        ..MovieOutput::default()
    };
    if let Some(video) = &decoded.video {
        frame.video_time = video.time;
        frame.video_bgra = Bytes::of(video.surface.pixels());
    }
    if let Some(audio) = &decoded.audio {
        frame.audio_time = audio.time;
        frame.pcm = audio.samples.as_ptr();
        frame.pcm_samples = audio.samples.len();
    }
    unsafe { out.write(frame) };
    OK
}

unsafe extern "C" fn rewind(_: u64, token: u64) -> i32 {
    let movie = unsafe { &mut *(token as *mut Movie) };
    movie.output = None;
    movie.decoder.rewind().map_or_else(report, |()| OK)
}

unsafe extern "C" fn close(_: u64, token: u64) {
    drop(unsafe { Box::from_raw(token as *mut Movie) });
}

fn report(error: impl std::fmt::Display) -> i32 {
    eprintln!("{error}");
    ERROR
}
