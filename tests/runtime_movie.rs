#[cfg(feature = "builtin-mpeg")]
use katze_system2::movie::{Decoder, MpegDecoderFactory};
use katze_system2::{
    Result,
    audio::SoundFactory,
    expression::State,
    graphics::{GraphicsFactory, Projection, RenderTarget},
    host::{
        graphics::{GraphicsBackend, TextureFilter, software::SoftwareBackend},
        resources::{ResourceMode, ResourceServices},
    },
    kcs::Program,
    runtime::{KcsFactory, ProgramLoader, RootObject, Runtime, kind},
};
use std::sync::Arc;

struct Loader(Program);
impl ProgramLoader for Loader {
    fn load(&mut self, _: &[u8]) -> Result<Option<Program>> {
        Ok(Some(self.0.clone()))
    }
}

struct Resources;
impl ResourceServices for Resources {
    fn resolve(&mut self, category: &[u8], name: &[u8]) -> Result<Vec<u8>> {
        assert_eq!(
            category,
            if name.starts_with(b"effect_") {
                b"veff".as_slice()
            } else {
                b"movie".as_slice()
            }
        );
        Ok(name.to_vec())
    }
    fn read(&mut self, _: &[u8], _: ResourceMode) -> Result<Option<Vec<u8>>> {
        panic!("movie must open a shared source")
    }
    fn open(
        &mut self,
        name: &[u8],
        mode: ResourceMode,
    ) -> Result<Option<katze_system2::host::storage::SharedSource>> {
        assert_eq!(mode, ResourceMode::LooseFirst);
        Ok(matches!(name, b"clip_7.mpg" | b"effect_7.mpg")
            .then(|| Arc::new(include_bytes!("fixtures/movie/clip.mpg").to_vec()) as _))
    }
}

fn instruction(code: &mut Vec<u8>, opcode: u8, words: &[u32]) {
    code.push(opcode);
    for word in words {
        code.push(3);
        code.extend(word.to_le_bytes());
    }
}

fn call(code: &mut Vec<u8>, index: u32, args: &[u32], handle: bool) {
    if handle {
        code.extend([0x25, 0x13]);
        code.extend(0u32.to_le_bytes());
    }
    for &arg in args {
        instruction(code, 0x25, &[arg]);
    }
    instruction(
        code,
        0x2b,
        &[index, (args.len() as u32 + u32::from(handle)) * 4],
    );
}

type MovieRuntime = Runtime<SoundFactory<GraphicsFactory<KcsFactory<Loader>>>>;

fn setup(code: Vec<u8>, budget: usize, name: &[u8]) -> MovieRuntime {
    let mut data = vec![0; 512];
    data[64..64 + name.len()].copy_from_slice(name);
    data[128..132].copy_from_slice(&7u32.to_le_bytes());
    data[192..197].copy_from_slice(b"play\0");
    data[224..233].copy_from_slice(b"%u[G128]\0");
    let effect = b"effect_%u[G128].mpg\0";
    data[256..256 + effect.len()].copy_from_slice(effect);
    let mut runtime = Runtime::new(
        0,
        kind::ROOT,
        Box::new(RootObject::new(u32::MAX, 1)),
        State::new(0),
        SoundFactory {
            enabled: true,
            fallback: GraphicsFactory {
                fallback: KcsFactory::new(Loader(Program::from_code(&code, data, 128).unwrap())),
            },
        },
    );
    runtime.set_budget(budget, 1 << 20);
    runtime.host_mut().surface_size = [32; 2];
    runtime.set_resources(Resources);
    runtime.drawing_mut().target = Some(RenderTarget::new([32; 2]).unwrap());
    runtime.drawing_mut().enabled = true;
    runtime.set_frame_view(
        Projection::default(),
        *katze_system2::graphics::Transform::default().matrix(),
        TextureFilter::Point,
    );
    assert_eq!(runtime.create(0, kind::SOUND, b"sound", b"").unwrap(), 1);
    assert_eq!(
        runtime.create(0, kind::ORDINARY, b"caller", b"").unwrap(),
        2
    );
    runtime
}

fn word(runtime: &MovieRuntime, address: u32) -> u32 {
    u32::from_le_bytes(
        runtime
            .object(2)
            .unwrap()
            .interpreter()
            .unwrap()
            .read(address, 4)
            .unwrap()
            .try_into()
            .unwrap(),
    )
}

#[test]
fn failed_movie_decode_can_be_stopped_and_retried() -> Result<()> {
    use katze_system2::{
        Error,
        host::{
            graphics::Surface,
            media::DecodeMode,
            movie::{
                MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieFrame,
                MovieMetadata,
            },
            storage::SharedSource,
        },
        movie::Player,
        session::FrameTime,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Factory {
        fail: AtomicBool,
        fail_at: f64,
        sample_rate: u32,
        bad_sample: Option<f32>,
    }
    impl MovieDecoderFactory for Factory {
        fn open(&self, _: SharedSource) -> Result<Box<dyn MovieDecoder>> {
            Ok(Box::new(Clip {
                fail_at: self
                    .fail
                    .swap(false, Ordering::Relaxed)
                    .then_some(self.fail_at),
                sample_rate: self.sample_rate,
                bad_sample: self.bad_sample,
                time: 0.,
            }))
        }
    }
    struct Clip {
        fail_at: Option<f64>,
        sample_rate: u32,
        bad_sample: Option<f32>,
        time: f64,
    }
    impl MovieDecoder for Clip {
        fn metadata(&self) -> MovieMetadata {
            MovieMetadata {
                size: [1, 1],
                frame_rate: 60.,
                sample_rate: self.sample_rate,
                duration: 1. / 60.,
            }
        }
        fn time(&self) -> f64 {
            self.time
        }
        fn rewind(&mut self) -> Result<()> {
            self.time = 0.;
            Ok(())
        }
        fn advance(&mut self, seconds: f64) -> Result<MovieDecoded> {
            let failing = self.fail_at.is_some_and(|at| self.time + 1e-9 >= at);
            let bad_sample = self.bad_sample.filter(|_| failing);
            if failing && bad_sample.is_none() {
                return Err(Error::new(7, "synthetic decode failure"));
            }
            let timestamp = self.time;
            self.time += seconds;
            let sample_frames = (seconds * f64::from(self.sample_rate)).round() as usize;
            Ok(MovieDecoded {
                video: Some(MovieFrame {
                    time: timestamp,
                    surface: Surface::from_bgra([1, 1], vec![0x53, 0x24, 0x14, 0xff])?,
                }),
                audio: (self.sample_rate != 0).then(|| MovieAudio {
                    time: timestamp,
                    samples: vec![bad_sample.unwrap_or(0.25); 2 * sample_frames],
                }),
                ended: self.fail_at.is_none(),
            })
        }
    }

    for mode in [DecodeMode::Inline, DecodeMode::Threaded] {
        for stop_before_retry in [false, true] {
            let mut player = Player::with_decode_mode(
                Arc::new(vec![0]),
                Arc::new(Factory {
                    fail: AtomicBool::new(true),
                    fail_at: 0.,
                    sample_rate: 0,
                    bad_sample: None,
                }),
                mode,
            )?;
            assert_eq!(player.play(1).unwrap_err().offset, 7);
            assert_eq!(player.take_video().err().unwrap().offset, 7);
            if stop_before_retry {
                assert!(!player.stop()?);
                assert!(!player.is_playing()?);
                assert!(player.take_video()?.is_none());
            }
            assert!(player.play(1)?);
            assert_eq!(
                player.take_video()?.unwrap().surface.pixel(0, 0),
                Some(0xff14_2453)
            );
            player.advance(1. / 60.)?;
            assert!(!player.is_playing()?);
        }
    }

    let mut code = Vec::new();
    call(&mut code, 265, &[64], false);
    instruction(&mut code, 0x26, &[0]);
    call(&mut code, 266, &[1], true);
    call(&mut code, 65, &[], false);
    call(&mut code, 269, &[], true);
    instruction(&mut code, 0x26, &[4]);
    call(&mut code, 266, &[1], true);
    instruction(&mut code, 0x26, &[8]);
    call(&mut code, 65, &[], false);
    call(&mut code, 268, &[], true);
    instruction(&mut code, 0x3b, &[]);
    let frame = |tick| FrameTime {
        tick,
        increment: 1,
        system_time_ms: tick * 100,
    };
    let mix = |runtime: &mut MovieRuntime, pcm: &mut [f32]| {
        runtime
            .object_mut(1)
            .unwrap()
            .audio_state_mut()
            .unwrap()
            .mix_stereo(1200, pcm)
    };
    for (sample_rate, bad_sample) in [
        (0, None),
        (1200, None),
        (1200, Some(f32::NAN)),
        (1200, Some(f32::INFINITY)),
    ] {
        let expected = if bad_sample.is_none() {
            Error::new(7, "synthetic decode failure")
        } else {
            Error::new(0, "Invalid movie decoder PCM sample")
        };
        let mut runtime = setup(code.clone(), 4096, b"clip_%u[G128].mpg\0");
        runtime.set_media_decode_mode(DecodeMode::Inline);
        runtime.set_movie_decoder_factory(Factory {
            fail: AtomicBool::new(true),
            fail_at: 0.15,
            sample_rate,
            bad_sample,
        });
        runtime.advance(frame(0))?;
        assert!(runtime.has_exclusive_movie());
        if sample_rate != 0 {
            // With an audio clock the mixer encounters the error before the next update.
            let mut pcm = [0.; 400];
            let error = mix(&mut runtime, &mut pcm).unwrap_err();
            assert_eq!(error.offset, expected.offset);
            assert_eq!(error.message, expected.message);
            assert!(pcm.iter().all(|sample| sample.is_finite()));
        }
        let error = runtime.advance(frame(1)).unwrap_err();
        assert_eq!(error.offset, expected.offset);
        assert_eq!(error.message, expected.message);
        assert!(runtime.has_exclusive_movie());
        runtime.advance(frame(1))?;
        assert_eq!(word(&runtime, 4), 0);
        assert_eq!(word(&runtime, 8), 1);
        if sample_rate != 0 {
            let mut pcm = [0.; 64];
            mix(&mut runtime, &mut pcm)?;
            assert_eq!(pcm[..40], [0.25; 40]);
            assert_eq!(pcm[40..], [0.; 24]);
        }
        runtime.advance(frame(2))?;
        assert!(!runtime.has_exclusive_movie());
        assert!(runtime.drawing().enabled);
    }
    Ok(())
}

#[test]
fn host_movie_decoder_plays_audio_and_silent_tail_after_restart() -> Result<()> {
    use katze_system2::host::{
        graphics::Surface,
        media::DecodeMode,
        movie::{
            MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieFrame, MovieMetadata,
        },
        storage::SharedSource,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Factory {
        opened: Arc<AtomicUsize>,
        sample_rate: u32,
    }
    impl MovieDecoderFactory for Factory {
        fn open(&self, source: SharedSource) -> Result<Box<dyn MovieDecoder>> {
            let mut signature = [0; 4];
            source.read_exact_at(0, &mut signature)?;
            assert_eq!(signature, [0, 0, 1, 0xba]);
            self.opened.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Clip {
                time: 0.,
                sample_rate: self.sample_rate,
            }))
        }
    }

    const CLIP_STEPS: usize = 24;
    const AUDIO_STEPS: usize = 12;

    struct Clip {
        time: f64,
        sample_rate: u32,
    }
    impl MovieDecoder for Clip {
        fn metadata(&self) -> MovieMetadata {
            MovieMetadata {
                size: [2, 2],
                frame_rate: 60.,
                sample_rate: self.sample_rate,
                duration: CLIP_STEPS as f64 / 60.,
            }
        }

        fn time(&self) -> f64 {
            self.time
        }

        fn rewind(&mut self) -> Result<()> {
            self.time = 0.;
            Ok(())
        }

        fn advance(&mut self, seconds: f64) -> Result<MovieDecoded> {
            let time = self.time;
            self.time += seconds;
            let step = (time * 60.).round() as usize;
            let audio = (self.sample_rate != 0 && step < AUDIO_STEPS).then(|| {
                let (first, frames) = match step {
                    1 => (1, 0),
                    2 => (1, 20),
                    _ => (step, 10),
                };
                MovieAudio {
                    time: first as f64 / 60.,
                    samples: [0.25, -0.25].repeat(frames),
                }
            });
            let video = if step >= 3 {
                Some(MovieFrame {
                    time,
                    surface: Surface::from_bgra([2, 2], [0x20, 0x40, 0x80, 0xff].repeat(4))?,
                })
            } else {
                None
            };
            Ok(MovieDecoded {
                video,
                audio,
                ended: self.time + 1e-9 >= self.metadata().duration,
            })
        }
    }

    let mut code = Vec::new();
    call(&mut code, 265, &[64], false);
    instruction(&mut code, 0x26, &[0]);
    call(&mut code, 266, &[1], true);
    call(&mut code, 267, &[], true);
    call(&mut code, 266, &[2], true);
    call(&mut code, 65, &[], false);
    call(&mut code, 269, &[], true);
    instruction(&mut code, 0x26, &[8]);
    call(&mut code, 65, &[], false);
    call(&mut code, 268, &[], true);
    instruction(&mut code, 0x3b, &[]);

    for (mode, detached) in [
        (DecodeMode::Inline, false),
        (DecodeMode::Threaded, false),
        (DecodeMode::Inline, true),
        (DecodeMode::Threaded, true),
    ] {
        let opened = Arc::new(AtomicUsize::new(0));
        let mut runtime = setup(code.clone(), 4096, b"clip_%u[G128].mpg\0");
        runtime.set_media_decode_mode(mode);
        runtime.set_movie_decoder_factory(Factory {
            opened: opened.clone(),
            sample_rate: 600,
        });
        let mut mixer = detached
            .then(|| runtime.connect_task_audio_output(1))
            .transpose()?;
        let mut mix = |runtime: &mut MovieRuntime, output: &mut [f32]| {
            if let Some(mixer) = &mut mixer {
                mixer.render_blocking(600, output)
            } else {
                runtime.mix_task_audio_stereo(1, 600, output)
            }
        };
        runtime.update(0, 1)?;
        assert_ne!(word(&runtime, 0), 0);
        assert_eq!(opened.load(Ordering::Relaxed), 2);
        assert!(!runtime.drawing().enabled);
        let frame =
            runtime.with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [32; 2]))?;
        assert_eq!(frame.pixel(16, 16), Some(0xff00_0000));

        let mut audio = [0.; CLIP_STEPS * 2 * 20];
        let (before_video, remaining) = audio.split_at_mut(3 * 20);
        mix(&mut runtime, before_video)?;
        let frame =
            runtime.with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [32; 2]))?;
        assert_eq!(frame.pixel(16, 16), Some(0xff80_4020));
        mix(&mut runtime, remaining)?;
        for pass in audio.chunks_exact(CLIP_STEPS * 20) {
            let (audible, tail) = pass.split_at(AUDIO_STEPS * 20);
            assert_eq!(audible, [0.25, -0.25].repeat(AUDIO_STEPS * 10).as_slice());
            assert!(tail.iter().all(|&sample| sample == 0.));
        }
        runtime.destroy(1)?;
        runtime.update(1, 1)?;
        runtime.update(2, 1)?;
        assert!(runtime.drawing().enabled);
        assert!(!runtime.has_exclusive_movie());
    }
    let mut runtime = setup(code, 4096, b"clip_%u[G128].mpg\0");
    runtime.destroy(1)?;
    runtime.set_media_decode_mode(DecodeMode::Inline);
    runtime.set_movie_decoder_factory(Factory {
        opened: Arc::new(AtomicUsize::new(0)),
        sample_rate: 0,
    });
    runtime.update(0, 1)?;
    assert!(runtime.has_exclusive_movie());
    assert!(!runtime.drawing().enabled);
    runtime.advance(katze_system2::session::FrameTime {
        tick: 1,
        increment: 1,
        system_time_ms: 50,
    })?;
    assert_eq!(word(&runtime, 8), 1);
    let frame = runtime.with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [32; 2]))?;
    assert_eq!(frame.pixel(16, 16), Some(0xff80_4020));
    runtime.update(2, 1)?;
    assert!(!runtime.has_exclusive_movie());
    assert!(runtime.drawing().enabled);
    Ok(())
}

#[test]
#[cfg(feature = "builtin-mpeg")]
fn plane_movie_loads_without_exclusive_playback_or_audio_and_keeps_native_return_slot() {
    let mut code = Vec::new();
    instruction(&mut code, 0x25, &[0xdead_beef]);
    call(&mut code, 701, &[0, u32::MAX], false);
    instruction(&mut code, 0x26, &[0]);
    instruction(&mut code, 0x25, &[0xdead_beef]);
    call(&mut code, 701, &[3, 64], false);
    call(&mut code, 654, &[3, 192, 224], false);
    instruction(&mut code, 0x26, &[4]);
    instruction(&mut code, 0x3b, &[]);
    let mut runtime = setup(code, 4096, b"clip_%u[G128].mpg\0");
    runtime.set_movie_decoder_factory(MpegDecoderFactory);
    assert_eq!(runtime.create(0, kind::PLANE, b"layer", b"").unwrap(), 3);
    runtime.update(0, 1).unwrap();
    assert_eq!(word(&runtime, 0), 0xdead_beef);
    assert_eq!(word(&runtime, 4), 0xdead_beef);
    assert!(runtime.drawing().enabled);
    let movie = runtime.drawables().get(3).unwrap();
    assert_eq!(movie.bounds(), [[0.; 3], [32., 32., 0.]]);
    assert_eq!(movie.triangles().len(), 2);
    runtime.drawables_mut().set_display(3, 1);
    assert!(runtime.compose_frame().unwrap().commands.is_empty());
    let mut audio = [1.; 2048];
    runtime
        .object_mut(1)
        .unwrap()
        .audio_state_mut()
        .unwrap()
        .mix_stereo(48000, &mut audio)
        .unwrap();
    assert!(audio.iter().all(|&sample| sample == 0.));
    runtime.destroy(3).unwrap();
    assert!(runtime.drawables().get(3).is_none());

    let mut code = Vec::new();
    call(&mut code, 988, &[0, u32::MAX], false);
    call(&mut code, 988, &[3, 64], false);
    instruction(&mut code, 0x3b, &[]);
    let mut runtime = setup(code, 4096, b"effect_%u[G128].mpg\0");
    runtime.set_movie_decoder_factory(MpegDecoderFactory);
    runtime.host_mut().platform_settings = Some(katze_system2::settings::PlatformSettings {
        etc_disablemovie: 1,
        ..Default::default()
    });
    runtime.create(0, kind::PLANE, b"effect", b"").unwrap();
    runtime.update(0, 1).unwrap();
    assert_eq!(
        runtime.drawables().get(3).unwrap().bounds()[1],
        [32., 32., 0.]
    );
    assert!(runtime.drawing().enabled);

    let mut code = Vec::new();
    call(&mut code, 654, &[0, 192, u32::MAX], false);
    let mut runtime = setup(code, 4096, b"unused\0");
    assert!(runtime.update(0, 1).is_err());
}

#[test]
#[cfg(feature = "builtin-mpeg")]
fn movie_natives_play_present_finish_and_release_through_runtime_services() {
    for budget in [1, 4096] {
        let mut code = Vec::new();
        call(&mut code, 265, &[64], false);
        instruction(&mut code, 0x26, &[0]);
        for (index, args, address) in [(266, vec![1], 4), (998, vec![], 8), (269, vec![], 12)] {
            call(&mut code, index, &args, true);
            instruction(&mut code, 0x26, &[address]);
        }
        call(&mut code, 788, &[8, 8, 16, 16], true);
        call(&mut code, 65, &[], false);
        instruction(&mut code, 0x25, &[0x1234_5678]);
        call(&mut code, 996, &[0, 0], false);
        call(&mut code, 996, &[0], true);
        instruction(&mut code, 0x26, &[28]);
        call(&mut code, 269, &[], true);
        instruction(&mut code, 0x26, &[32]);
        call(&mut code, 65, &[], false);
        call(&mut code, 996, &[u32::MAX], true);
        call(&mut code, 65, &[], false);
        call(&mut code, 269, &[], true);
        instruction(&mut code, 0x26, &[16]);
        instruction(&mut code, 0x25, &[0xdead_beef]);
        call(&mut code, 270, &[], true);
        call(&mut code, 997, &[1], true);
        call(&mut code, 65, &[], false);
        call(&mut code, 997, &[0], true);
        call(&mut code, 268, &[], true);
        instruction(&mut code, 0x26, &[20]);
        instruction(&mut code, 0x26, &[24]);
        instruction(&mut code, 0x3b, &[]);
        let mut runtime = setup(code, budget, b"clip_%u[G128].mpg\0");
        runtime.set_movie_decoder_factory(MpegDecoderFactory);
        assert!(!runtime.has_exclusive_movie());
        runtime.update(0, 1).unwrap();
        assert!(runtime.has_exclusive_movie());
        assert_ne!(word(&runtime, 0), 0);
        assert_eq!(word(&runtime, 4), 1);
        assert_eq!(word(&runtime, 12), 1);
        assert!(!runtime.drawing().enabled);
        let decoder =
            Decoder::new(Arc::new(include_bytes!("fixtures/movie/clip.mpg").to_vec())).unwrap();
        assert_eq!(
            word(&runtime, 8),
            (decoder.metadata().duration * 1000.) as u32
        );
        let frame = runtime.compose_frame().unwrap();
        assert_eq!(frame.commands.len(), 4);
        let mut software = RenderTarget::new([32; 2]).unwrap();
        assert!(
            runtime
                .render_frame(
                    &mut software,
                    &Projection::default(),
                    [0.; 16],
                    TextureFilter::Point
                )
                .unwrap()
        );
        let composed = runtime
            .with_frame(|draw, canvas| SoftwareBackend.render(draw, canvas, [32; 2]))
            .unwrap();
        let surface = software.tiles()[0].as_ref().unwrap();
        assert_eq!(surface, &composed);
        assert_eq!(surface.pixel(0, 0), Some(0xff00_0000));
        assert_ne!(surface.pixel(16, 16), Some(0xff00_0000));
        runtime.update(1, 1).unwrap();
        assert_eq!(word(&runtime, 28), 0x1234_5678);
        assert_eq!(word(&runtime, 32), 1);
        assert!(!runtime.drawing().enabled);
        assert_eq!(runtime.compose_frame().unwrap().commands.len(), 2);
        let mut audio = vec![0.; 2 * 9000];
        runtime
            .object_mut(1)
            .unwrap()
            .audio_state_mut()
            .unwrap()
            .mix_stereo(48000, &mut audio)
            .unwrap();
        assert!(audio.iter().any(|&sample| sample.abs() > 0.01));
        runtime.update(2, 1).unwrap();
        assert_eq!(runtime.compose_frame().unwrap().commands.len(), 4);
        runtime.update(3, 1).unwrap();
        assert_eq!(word(&runtime, 16), 0);
        assert!(runtime.has_exclusive_movie());
        assert!(runtime.drawing().enabled);
        assert!(runtime.compose_frame().unwrap().commands.is_empty());
        runtime.update(4, 1).unwrap();
        assert_eq!(word(&runtime, 20), 1);
        assert!(!runtime.has_exclusive_movie());
        assert_eq!(word(&runtime, 24), 0xdead_beef);
        assert!(runtime.drawing().enabled);
        audio.fill(1.);
        runtime
            .object_mut(1)
            .unwrap()
            .audio_state_mut()
            .unwrap()
            .mix_stereo(48000, &mut audio)
            .unwrap();
        assert!(audio.iter().all(|&sample| sample == 0.));
    }
}

#[test]
fn missing_and_disabled_movies_preserve_the_return_protocol_and_restore_drawing() {
    for disabled in [false, true] {
        let mut code = Vec::new();
        call(
            &mut code,
            265,
            &[if disabled { u32::MAX } else { 64 }],
            false,
        );
        instruction(&mut code, 0x26, &[0]);
        instruction(&mut code, 0x25, &[0xdead_beef]);
        for (index, address) in [(267, 8), (268, 12), (269, 16), (998, 20)] {
            call(&mut code, index, &[0], false);
            instruction(&mut code, 0x26, &[address]);
        }
        call(&mut code, 270, &[0], false);
        instruction(&mut code, 0x26, &[4]);
        instruction(&mut code, 0x3b, &[]);
        let mut runtime = setup(code, 1, b"missing.mpg\0");
        if disabled {
            runtime.host_mut().platform_settings =
                Some(katze_system2::settings::PlatformSettings {
                    etc_disablemovie: 1,
                    ..Default::default()
                });
        }
        runtime.update(0, 1).unwrap();
        assert_eq!(word(&runtime, 0), 0);
        assert_eq!(word(&runtime, 4), 0xdead_beef);
        assert!(runtime.drawing().enabled);
    }
}

#[test]
fn existing_movie_requires_a_host_factory_and_restores_drawing_on_failure() {
    let mut code = Vec::new();
    call(&mut code, 265, &[64], false);
    let mut runtime = setup(code, 4096, b"clip_%u[G128].mpg\0");
    let error = runtime.update(0, 1).unwrap_err();
    assert!(error.message.contains("requires a host decoder factory"));
    assert!(runtime.drawing().enabled);
}

#[test]
#[cfg(feature = "builtin-mpeg")]
fn plane_movie_sources_release_on_replacement_failure_and_task_cleanup() {
    use katze_system2::{
        graphics::{Drawable, Drawables, PlaneObject},
        kcs::{Host, Interpreter, NativeReturn},
        runtime::TaskObject,
        task::{Command, CommandBuffers},
    };
    struct HostState {
        drawings: Drawables,
        source: Arc<Vec<u8>>,
        enabled: bool,
        opens: usize,
        movie: Option<Decoder>,
    }
    impl ResourceServices for HostState {
        fn read(&mut self, _: &[u8], _: ResourceMode) -> Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn open(
            &mut self,
            name: &[u8],
            mode: ResourceMode,
        ) -> Result<Option<katze_system2::host::storage::SharedSource>> {
            assert_eq!(mode, ResourceMode::LooseFirst);
            self.opens += 1;
            Ok((name == b"clip.mpg").then(|| self.source.clone() as _))
        }
    }
    impl Host for HostState {
        fn call(&mut self, _: u32, _: &[u8], _: &mut Interpreter) -> Result<NativeReturn> {
            unreachable!()
        }
        fn resource_services(&mut self) -> Option<&mut dyn ResourceServices> {
            Some(self)
        }
        fn movie_enabled(&self) -> bool {
            self.enabled
        }
        fn load_plane_movie(
            &mut self,
            _: u32,
            source: katze_system2::host::storage::SharedSource,
            _: bool,
        ) -> Result<[u32; 2]> {
            let movie = Decoder::new(source)?;
            let size = movie.metadata().size;
            self.movie = Some(movie);
            Ok(size)
        }
        fn release_plane_movies(&mut self, _: u32) -> Result<()> {
            self.movie = None;
            Ok(())
        }
        fn drawables(&mut self) -> Option<&mut Drawables> {
            Some(&mut self.drawings)
        }
        fn canvas_layout(&self) -> Result<Option<katze_system2::graphics::CanvasLayout>> {
            katze_system2::graphics::CanvasLayout::new([32; 2], [1; 2], [32; 2]).map(Some)
        }
    }
    let mut host = HostState {
        drawings: Drawables::default(),
        source: Arc::new(include_bytes!("fixtures/movie/clip.mpg").to_vec()),
        enabled: true,
        opens: 0,
        movie: None,
    };
    let mut plane = PlaneObject::new(7);
    let send = |plane: &mut PlaneObject, host: &mut HostState, code, value, record: &mut [u8]| {
        let mut output = 0xdead_beef;
        plane
            .dispatch_command_with_buffers(
                kind::PLANE,
                &Command {
                    target: 7,
                    sender: 19,
                    code,
                    data: [0, value, 0],
                },
                &mut CommandBuffers {
                    data1: Some(record),
                    ..Default::default()
                },
                &mut output,
                host,
                4096,
            )
            .unwrap();
        assert_eq!(output, 0xdead_beef);
    };
    let record = |name: &[u8]| {
        let mut bytes: Vec<_> = [-5.25f32, 13.5, 777.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        bytes.extend(name);
        bytes.push(0);
        bytes
    };
    for clear in [41, 42, 45, 68, 70, 83, 0] {
        send(&mut plane, &mut host, 43, 0, &mut record(b"clip.mpg"));
        assert_eq!(Arc::strong_count(&host.source), 2);
        assert_eq!(plane.size(), [32.; 2]);
        assert_eq!(plane.offset(), [0.; 2]);
        assert_eq!(plane.shape_kind(), 3);
        assert_eq!(
            host.drawings.get(7).unwrap().bounds(),
            [[-5.25, 13.5, 0.], [26.75, 45.5, 0.]]
        );
        if clear == 0 {
            plane.prepare_release(&mut host, 4096).unwrap();
        } else {
            send(&mut plane, &mut host, clear, 0, &mut [0; 32]);
        }
        assert_eq!(Arc::strong_count(&host.source), 1);
    }
    for flags in [0, 1, 2, u32::MAX] {
        send(&mut plane, &mut host, 43, 0, &mut record(b"clip.mpg"));
        send(&mut plane, &mut host, 84, flags, &mut []);
        let previous = host.opens;
        send(&mut plane, &mut host, 43, 0, &mut record(b"missing"));
        assert_eq!(host.opens - previous, usize::from(flags == 1));
        assert!(host.drawings.get(7).is_none());
        assert_eq!(Arc::strong_count(&host.source), 1);
        send(&mut plane, &mut host, 84, 1, &mut []);
    }
    host.enabled = false;
    host.drawings.insert(7, Drawable::default()).unwrap();
    let previous = host.opens;
    send(&mut plane, &mut host, 43, 0, &mut record(b"clip.mpg"));
    assert_eq!(host.opens, previous);
    assert!(host.drawings.get(7).is_none());
    send(&mut plane, &mut host, 44, 0, &mut record(b"clip.mpg"));
    assert_eq!(host.opens, previous + 1);
    assert_eq!(plane.shape_kind(), 4);
    assert_eq!(Arc::strong_count(&host.source), 2);
    send(&mut plane, &mut host, 68, 0, &mut []);
    assert_eq!(Arc::strong_count(&host.source), 1);
}

#[test]
#[cfg(feature = "builtin-mpeg")]
fn releasing_a_plane_movie_preserves_exclusive_movie_drawing_state() {
    let mut code = Vec::new();
    call(&mut code, 701, &[3, 64], false);
    call(&mut code, 702, &[3], false);
    instruction(&mut code, 0x26, &[0]);
    call(&mut code, 266, &[0], true);
    call(&mut code, 265, &[64], false);
    instruction(&mut code, 0x26, &[4]);
    code.extend([0x25, 0x13]);
    code.extend(4u32.to_le_bytes());
    instruction(&mut code, 0x25, &[0]);
    instruction(&mut code, 0x2b, &[266, 8]);
    instruction(&mut code, 0x26, &[12]);
    call(&mut code, 65, &[], false);
    call(&mut code, 268, &[], true);
    instruction(&mut code, 0x26, &[8]);
    call(&mut code, 702, &[3], false);
    instruction(&mut code, 0x26, &[0]);
    call(&mut code, 65, &[], false);
    code.extend([0x25, 0x13]);
    code.extend(4u32.to_le_bytes());
    instruction(&mut code, 0x2b, &[268, 4]);
    instruction(&mut code, 0x3b, &[]);

    let mut runtime = setup(code, 4096, b"clip_%u[G128].mpg\0");
    runtime.set_movie_decoder_factory(MpegDecoderFactory);
    runtime.create(0, kind::PLANE, b"movie", b"").unwrap();
    runtime.update(0, 1).unwrap();
    assert_ne!(word(&runtime, 0), 0);
    assert_ne!(word(&runtime, 4), 0);
    assert_eq!(word(&runtime, 12), 1);
    assert!(runtime.has_exclusive_movie());
    assert!(!runtime.drawing().enabled);

    runtime.update(1, 1).unwrap();
    assert_eq!(word(&runtime, 8), 1);
    assert_eq!(word(&runtime, 0), 0);
    assert!(runtime.has_exclusive_movie());
    assert!(!runtime.drawing().enabled);

    runtime.update(2, 1).unwrap();
    assert!(!runtime.has_exclusive_movie());
    assert!(runtime.drawing().enabled);
}

#[test]
#[cfg(feature = "builtin-mpeg")]
fn plane_movie_handles_play_transform_mix_and_release_independently() {
    use katze_system2::{
        audio::SoundState, graphics::Transform, host::graphics::TextureSource, movie::Player,
    };
    fn stored(code: &mut Vec<u8>, index: u32, address: u32, args: &[u32]) {
        code.extend([0x25, 0x13]);
        code.extend(address.to_le_bytes());
        for &arg in args {
            instruction(code, 0x25, &[arg]);
        }
        instruction(code, 0x2b, &[index, (args.len() as u32 + 1) * 4]);
    }
    fn audio(
        runtime: &mut MovieRuntime,
        mixer: &mut Option<katze_system2::host::audio::Mixer>,
        output: &mut [f32],
    ) {
        if let Some(mixer) = mixer {
            mixer.render(48000, output).unwrap();
        } else {
            runtime
                .object_mut(1)
                .unwrap()
                .audio_state_mut()
                .unwrap()
                .mix_stereo(48000, output)
                .unwrap();
        }
    }
    for connected in [false, true] {
        let mut code = Vec::new();
        call(&mut code, 701, &[3, 64], false);
        call(&mut code, 988, &[4, 256], false);
        for (native, target, address) in [(702, 3, 0), (989, 4, 4), (702, 0, 8), (989, 3, 12)] {
            call(&mut code, native, &[target], false);
            instruction(&mut code, 0x26, &[address]);
        }
        stored(&mut code, 417, 0, &[20]);
        stored(&mut code, 417, 4, &[35]);
        for (handle, address) in [(0, 16), (4, 20)] {
            stored(&mut code, 266, handle, &[0]);
            instruction(&mut code, 0x26, &[address]);
        }
        stored(&mut code, 998, 0, &[]);
        instruction(&mut code, 0x26, &[40]);
        call(&mut code, 65, &[], false);
        stored(&mut code, 996, 0, &[0]);
        call(&mut code, 65, &[], false);
        stored(&mut code, 996, 0, &[1]);
        call(&mut code, 65, &[], false);
        stored(&mut code, 267, 0, &[]);
        instruction(&mut code, 0x26, &[24]);
        call(&mut code, 83, &[3], false);
        call(&mut code, 702, &[3], false);
        instruction(&mut code, 0x26, &[32]);
        stored(&mut code, 269, 4, &[]);
        instruction(&mut code, 0x26, &[28]);
        call(&mut code, 65, &[], false);
        call(&mut code, 83, &[4], false);
        call(&mut code, 989, &[4], false);
        instruction(&mut code, 0x26, &[36]);
        instruction(&mut code, 0x3b, &[]);
        let mut runtime = setup(code, 4096, b"clip_%u[G128].mpg\0");
        runtime.set_movie_decoder_factory(MpegDecoderFactory);
        runtime.create(0, kind::PLANE, b"movie", b"").unwrap();
        runtime.create(0, kind::PLANE, b"effect", b"").unwrap();
        let source = || {
            Arc::new(include_bytes!("fixtures/movie/clip.mpg").to_vec())
                as katze_system2::host::storage::SharedSource
        };
        let mut global = Player::new(source(), Arc::new(MpegDecoderFactory)).unwrap();
        global.set_volume(15);
        global.play(0).unwrap();
        let sound = runtime.object_mut(1).unwrap().audio_state_mut().unwrap();
        sound.set_movie_output(Some(global.audio_output()));
        let mut mixer = connected.then(|| sound.connect_output().unwrap());
        let mut reference = Player::new(source(), Arc::new(MpegDecoderFactory)).unwrap();
        reference.set_volume(70);
        reference.play(0).unwrap();
        let mut expected_sound = SoundState::default();
        expected_sound.set_movie_output(Some(reference.audio_output()));
        runtime.update(0, 1).unwrap();
        assert_ne!(word(&runtime, 0), 0);
        assert_ne!(word(&runtime, 0), word(&runtime, 4));
        assert_eq!(word(&runtime, 8), 0);
        assert_eq!(word(&runtime, 12), 0);
        assert_eq!([word(&runtime, 16), word(&runtime, 20)], [1, 1]);
        assert_eq!(
            word(&runtime, 40),
            (reference.metadata().duration * 1000.) as u32
        );
        assert!(runtime.drawing().enabled);
        for (id, x) in [(3, 3.), (4, 17.)] {
            runtime.drawables_mut().set_display(id, 1);
            runtime.drawables_mut().set_position(id, [x, 4., 0.]);
            runtime.drawables_mut().set_scale(id, [0.5, 0.5, 1.]);
        }
        let frame = runtime.compose_frame().unwrap();
        assert_eq!(frame.commands.len(), 4);
        assert_eq!(&frame.commands[0].vertices[0].position[..2], &[3., 4.]);
        assert_eq!(&frame.commands[2].vertices[0].position[..2], &[17., 4.]);
        let expected_frame = reference.take_video().unwrap().unwrap();
        for command in &frame.commands {
            let TextureSource::Image(image) = &command.texture.as_ref().unwrap().source else {
                panic!("plane movie must use its decoded image");
            };
            assert_eq!(image.as_ref(), &expected_frame.surface);
        }
        assert_eq!(
            frame.commands[0].texture.as_ref().unwrap().uv,
            [[0., 0.], [1., 0.], [1., 1.]]
        );
        let mut drawn = RenderTarget::new([32; 2]).unwrap();
        assert!(drawn.draw_list(&frame, None).unwrap());
        let mut direct = RenderTarget::new([32; 2]).unwrap();
        runtime
            .render_frame(
                &mut direct,
                &Projection::default(),
                *Transform::default().matrix(),
                TextureFilter::Point,
            )
            .unwrap();
        assert_eq!(drawn.tiles(), direct.tiles());
        assert_eq!(drawn.tiles()[0].as_ref().unwrap().pixel(0, 0), Some(0));
        assert_ne!(drawn.tiles()[0].as_ref().unwrap().pixel(8, 8), Some(0));
        for (stage, volume, commands) in
            [(0, 70, 4), (1, 70, 2), (2, 70, 4), (3, 50, 2), (4, 15, 0)]
        {
            if stage != 0 {
                runtime.update(stage, 1).unwrap();
                let frame = runtime.compose_frame().unwrap();
                assert_eq!(frame.commands.len(), commands);
                if stage == 1 {
                    assert_eq!(&frame.commands[0].vertices[0].position[..2], &[17., 4.]);
                }
            }
            reference.set_volume(volume);
            let mut expected = [0.; 2048];
            let mut actual = [0.; 2048];
            expected_sound.mix_stereo(48000, &mut expected).unwrap();
            audio(&mut runtime, &mut mixer, &mut actual);
            assert!(actual.iter().any(|&sample| sample.abs() > 0.001));
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (*a - b).abs() < 1e-6),
                "audio stage {stage}, connected={connected}"
            );
        }
        assert_eq!(word(&runtime, 24), 1);
        assert_eq!(word(&runtime, 28), 1);
        assert_eq!(word(&runtime, 32), 0);
        assert_eq!(word(&runtime, 36), 0);
        assert!(global.is_playing().unwrap());
        runtime
            .object_mut(1)
            .unwrap()
            .audio_state_mut()
            .unwrap()
            .set_movie_output(None);
        global.stop().unwrap();
        let mut silence = [1.; 32];
        audio(&mut runtime, &mut mixer, &mut silence);
        assert_eq!(silence, [0.; 32]);
    }
}

#[test]
fn waiting_movie_mix_interpolates_across_a_pending_chunk() -> Result<()> {
    use katze_system2::{
        audio::SoundState,
        host::{
            media::DecodeMode,
            movie::{MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieMetadata},
            storage::SharedSource,
        },
        movie::Player,
    };

    struct Clip(u32);
    impl MovieDecoderFactory for Clip {
        fn open(&self, _: SharedSource) -> Result<Box<dyn MovieDecoder>> {
            Ok(Box::new(Clip(0)))
        }
    }
    impl MovieDecoder for Clip {
        fn metadata(&self) -> MovieMetadata {
            MovieMetadata {
                size: [2048, 2048],
                frame_rate: 60.,
                sample_rate: 60,
                duration: 3. / 60.,
            }
        }
        fn time(&self) -> f64 {
            f64::from(self.0) / 60.
        }
        fn rewind(&mut self) -> Result<()> {
            self.0 = 0;
            Ok(())
        }
        fn advance(&mut self, _: f64) -> Result<MovieDecoded> {
            let time = self.time();
            let sample = self.0 as f32 * 0.5;
            self.0 += 1;
            Ok(MovieDecoded {
                audio: Some(MovieAudio {
                    time,
                    samples: vec![sample; 2],
                }),
                video: None,
                ended: self.0 == 3,
            })
        }
    }

    let mut player =
        Player::with_decode_mode(Arc::new(vec![0]), Arc::new(Clip(0)), DecodeMode::Inline)?;
    player.play(1)?;
    let mut sound = SoundState::default();
    sound.set_movie_output(Some(player.audio_output()));
    let mut mixer = sound.connect_output()?;
    let mut pcm = [0.; 12];
    mixer.render_blocking(120, &mut pcm)?;
    assert_eq!(
        pcm,
        [0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1., 1.]
    );
    assert!(!player.is_playing()?);
    Ok(())
}

#[test]
fn prefetch_preserves_the_due_frame_when_presenting_before_audio() -> Result<()> {
    use katze_system2::{
        host::{
            graphics::Surface,
            media::DecodeMode,
            movie::{
                MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieFrame,
                MovieMetadata,
            },
            storage::SharedSource,
        },
        movie::Player,
    };

    struct Clip;
    struct Decoder(u32);
    impl MovieDecoderFactory for Clip {
        fn open(&self, _: SharedSource) -> Result<Box<dyn MovieDecoder>> {
            Ok(Box::new(Decoder(0)))
        }
    }
    impl MovieDecoder for Decoder {
        fn metadata(&self) -> MovieMetadata {
            MovieMetadata {
                size: [1, 1],
                frame_rate: 64.,
                sample_rate: 64,
                duration: 1.,
            }
        }
        fn time(&self) -> f64 {
            f64::from(self.0) / 64.
        }
        fn rewind(&mut self) -> Result<()> {
            self.0 = 0;
            Ok(())
        }
        fn advance(&mut self, _: f64) -> Result<MovieDecoded> {
            let audio_time = self.time();
            self.0 += 1;
            Ok(MovieDecoded {
                video: Some(MovieFrame {
                    time: self.time() + 1. / 64.,
                    surface: Surface::new([1, 1])?,
                }),
                audio: Some(MovieAudio {
                    time: audio_time,
                    samples: vec![0.25; 2],
                }),
                ended: self.0 == 64,
            })
        }
    }

    let mut player =
        Player::with_decode_mode(Arc::new(Vec::new()), Arc::new(Clip), DecodeMode::Inline)?;
    player.play(1)?;
    let audio = player.audio_output();
    for tick in 0..40 {
        player.advance(1. / 64.)?;
        if [20, 35].contains(&tick) {
            assert_eq!(
                player.take_video()?.map(|frame| frame.time),
                Some(f64::from(tick) / 64.)
            );
        }
        audio.mix_stereo(64, &mut [0.; 2])?;
    }
    Ok(())
}

#[test]
fn device_mix_advances_through_prefetched_silence() -> Result<()> {
    use katze_system2::{
        host::{
            graphics::Surface,
            media::DecodeMode,
            movie::{
                MovieAudio, MovieDecoded, MovieDecoder, MovieDecoderFactory, MovieFrame,
                MovieMetadata,
            },
            storage::SharedSource,
        },
        movie::Player,
    };

    #[derive(Clone, Copy)]
    struct Clip(u32);
    impl MovieDecoderFactory for Clip {
        fn open(&self, _: SharedSource) -> Result<Box<dyn MovieDecoder>> {
            Ok(Box::new(*self))
        }
    }
    impl MovieDecoder for Clip {
        fn metadata(&self) -> MovieMetadata {
            MovieMetadata {
                size: [1, 1],
                frame_rate: 64.,
                sample_rate: 512,
                duration: 0.5,
            }
        }
        fn time(&self) -> f64 {
            f64::from(self.0) / 64.
        }
        fn rewind(&mut self) -> Result<()> {
            self.0 = 0;
            Ok(())
        }
        fn advance(&mut self, _: f64) -> Result<MovieDecoded> {
            let time = self.time();
            let audio = (16..24).contains(&self.0).then(|| MovieAudio {
                time,
                samples: vec![0.5; 16],
            });
            self.0 += 1;
            Ok(MovieDecoded {
                video: Some(MovieFrame {
                    time,
                    surface: Surface::new([1, 1])?,
                }),
                audio,
                ended: self.0 == 32,
            })
        }
    }

    let mut player = Player::with_decode_mode(
        Arc::new(Vec::new()),
        Arc::new(Clip(0)),
        DecodeMode::SessionBound,
    )?;
    assert!(player.play(1)?);
    let audio = player.audio_output();

    // A device block consumes only what the session has already decoded.
    let mut block = [0.25; 16];
    audio.mix_stereo(512, &mut block)?;
    assert_eq!(player.time(), 1. / 64.);
    assert_eq!(block, [0.25; 16]);
    let mut without_refill = [0.25; 128];
    audio.mix_stereo(512, &mut without_refill)?;
    assert_eq!(player.time(), 7. / 64.);
    assert_eq!(without_refill, [0.25; 128]);

    for step in 7..32 {
        player.advance(1. / 64.)?;
        let mut block = [0.25; 16];
        audio.mix_stereo(512, &mut block)?;
        assert_eq!(player.time(), f64::from(step + 1) / 64.);
        assert_eq!(
            block,
            [if (16..24).contains(&step) { 0.75 } else { 0.25 }; 16]
        );
    }
    assert!(!player.is_playing()?);
    assert_eq!(player.take_video()?.unwrap().time, 31. / 64.);
    assert!(player.play(2)?);
    for step in 0..64 {
        player.advance(1. / 64.)?;
        let mut block = [0.; 16];
        audio.mix_stereo(512, &mut block)?;
        assert_eq!(player.time(), f64::from(step + 1) / 64.);
        assert_eq!(
            block,
            [if (16..24).contains(&(step % 32)) {
                0.5
            } else {
                0.
            }; 16]
        );
    }
    assert!(!player.is_playing()?);
    Ok(())
}
