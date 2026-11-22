use sdl2::audio::{AudioCallback, AudioSpecDesired};
use std::{
    ffi::c_void,
    ptr,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
};

pub type MixStereo = unsafe extern "C" fn(u64, u32, *mut f32, usize) -> i32;

struct Pull {
    session: u64,
    mix: MixStereo,
    rate: u32,
}

impl AudioCallback for Pull {
    type Channel = f32;

    fn callback(&mut self, output: &mut [f32]) {
        let status = unsafe {
            (self.mix)(
                self.session,
                self.rate,
                output.as_mut_ptr(),
                output.len() / 2,
            )
        };
        if status != 0 {
            output.fill(0.);
        }
    }
}

struct Output {
    stop: Sender<()>,
    worker: JoinHandle<()>,
}

fn open(session: u64, mix: MixStereo) -> Result<Output, String> {
    let (ready, result) = mpsc::sync_channel(0);
    let (stop, wait) = mpsc::channel();
    // SDL audio initialization and destruction stay on one native thread.
    let worker = thread::Builder::new()
        .name("katze-device-audio".into())
        .spawn(move || {
            let run = || {
                let sdl = sdl2::init()?;
                let audio = sdl.audio()?;
                let device = audio.open_playback(
                    None,
                    &AudioSpecDesired {
                        freq: Some(48_000),
                        channels: Some(2),
                        samples: Some(512),
                    },
                    |spec| Pull {
                        session,
                        mix,
                        rate: spec.freq as u32,
                    },
                )?;
                if device.spec().channels != 2 || device.spec().freq <= 0 {
                    return Err("Audio device cannot supply stereo PCM".into());
                }
                if ready.send(Ok(())).is_ok() {
                    device.resume();
                    let _ = wait.recv();
                }
                Ok::<(), String>(())
            };
            if let Err(error) = run() {
                let _ = ready.send(Err(error));
            }
        })
        .map_err(|error| error.to_string())?;
    match result.recv() {
        Ok(Ok(())) => Ok(Output { stop, worker }),
        result => {
            let _ = worker.join();
            result.map_err(|error| error.to_string())??;
            Err("Audio output stopped during startup".into())
        }
    }
}

/// # Safety
/// `mix` must remain callable on the audio thread until output stops, and the
/// session must remain live for the same duration.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_audio_start(
    session: u64,
    mix: Option<MixStereo>,
) -> *mut c_void {
    let Some(mix) = mix.filter(|_| session != 0) else {
        return ptr::null_mut();
    };
    match open(session, mix) {
        Ok(output) => Box::into_raw(Box::new(output)).cast(),
        Err(error) => {
            eprintln!("Cannot open audio output: {error}");
            ptr::null_mut()
        }
    }
}

/// # Safety
/// Pass a live audio output once, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn katze_game_audio_stop(output: *mut c_void) {
    if !output.is_null() {
        let output = unsafe { Box::from_raw(output.cast::<Output>()) };
        let _ = output.stop.send(());
        let _ = output.worker.join();
    }
}
