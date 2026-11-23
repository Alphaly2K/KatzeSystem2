use super::{Failure, FfiResult, Handle};
use crate::session::Session;
use katze_system2::host::audio::Mixer;
use std::{
    cell::Cell,
    collections::BTreeMap,
    panic::{self, AssertUnwindSafe},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
};

type ActiveSession = (SessionMixer, Session);
type Job = Box<dyn FnOnce(&mut Option<ActiveSession>) + Send>;
type Audio = Arc<Mutex<Option<Mixer>>>;

struct SessionMixer(Option<Audio>);

impl Drop for SessionMixer {
    fn drop(&mut self) {
        if let Some(audio) = &self.0 {
            // Drain a mix already in progress before dropping the session callbacks.
            audio.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }
}

struct Worker {
    queue: mpsc::Sender<Job>,
    thread: JoinHandle<FfiResult<()>>,
    audio: Option<Audio>,
}

struct Sessions {
    next: Handle,
    live: BTreeMap<Handle, Worker>,
}

static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions {
    next: 1,
    live: BTreeMap::new(),
});

thread_local! {
    static SESSION_THREAD: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn check_caller() -> FfiResult<()> {
    if SESSION_THREAD.get() {
        return Err(Failure::reentrant());
    }
    Ok(())
}

pub(super) fn start(
    make: impl FnOnce() -> FfiResult<(Session, Option<Mixer>)> + Send + 'static,
) -> FfiResult<Handle> {
    let handle = {
        let mut sessions = SESSIONS.lock().map_err(|_| Failure::internal())?;
        let handle = sessions.next;
        sessions.next = handle.checked_add(1).ok_or_else(Failure::internal)?;
        handle
    };
    let (queue, jobs) = mpsc::channel::<Job>();
    let (ready, status) = mpsc::sync_channel(0);
    // The session and its thread-bound host adapters never leave this thread.
    let thread = thread::Builder::new()
        .name(format!("katze-session-{handle}"))
        .spawn(move || {
            SESSION_THREAD.set(true);
            let (session, mixer) = match make() {
                Ok(value) => value,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return Ok(());
                }
            };
            let audio = SessionMixer(mixer.map(|mixer| Arc::new(Mutex::new(Some(mixer)))));
            if ready.send(Ok(audio.0.clone())).is_err() {
                return Ok(());
            }
            let mut active = Some((audio, session));
            for job in jobs {
                if panic::catch_unwind(AssertUnwindSafe(|| job(&mut active))).is_err() {
                    active.take();
                }
            }
            active.map_or_else(|| Err(Failure::worker_stopped()), |_| Ok(()))
        })
        .map_err(Failure::runtime)?;
    match status.recv() {
        Ok(Ok(audio)) => {
            SESSIONS
                .lock()
                .map_err(|_| Failure::internal())?
                .live
                .insert(
                    handle,
                    Worker {
                        queue,
                        thread,
                        audio,
                    },
                );
            Ok(handle)
        }
        result => {
            thread.join().map_err(|_| Failure::worker_stopped())??;
            result.map_err(|_| Failure::worker_stopped())??;
            Err(Failure::internal())
        }
    }
}

pub(super) fn call<T: Send + 'static>(
    handle: Handle,
    run: impl FnOnce(&mut Session) -> FfiResult<T> + Send + 'static,
) -> FfiResult<T> {
    let (send, receive) = mpsc::sync_channel(0);
    submit(handle, run, move |result| {
        let _ = send.send(result);
    })?;
    receive.recv().map_err(|_| Failure::worker_stopped())?
}

pub(super) fn submit<T: Send + 'static>(
    handle: Handle,
    run: impl FnOnce(&mut Session) -> FfiResult<T> + Send + 'static,
    complete: impl FnOnce(FfiResult<T>) + Send + 'static,
) -> FfiResult<()> {
    let job = Box::new(move |active: &mut Option<ActiveSession>| {
        let result = match active.as_mut() {
            Some((_, session)) => match panic::catch_unwind(AssertUnwindSafe(|| run(session))) {
                Ok(result) => result,
                Err(_) => {
                    // The host may reuse its context after the reply. Drop the
                    // failed session and its audio output before replying.
                    active.take();
                    Err(Failure::worker_stopped())
                }
            },
            None => Err(Failure::worker_stopped()),
        };
        complete(result);
    });
    // Accept work and detach a destroyed handle under the same lock.
    let sessions = SESSIONS.lock().map_err(|_| Failure::internal())?;
    let worker = sessions.live.get(&handle).ok_or_else(Failure::bad_handle)?;
    worker
        .queue
        .send(job)
        .map_err(|_| Failure::worker_stopped())
}

pub(super) fn mix(handle: Handle, rate: u32, count: usize) -> FfiResult<Vec<f32>> {
    let audio = SESSIONS
        .lock()
        .map_err(|_| Failure::internal())?
        .live
        .get(&handle)
        .ok_or_else(Failure::bad_handle)?
        .audio
        .clone();
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(count).map_err(Failure::runtime)?;
    pcm.resize(count, 0.);
    if let Some(audio) = audio {
        let mut audio = audio.lock().map_err(|_| Failure::internal())?;
        audio
            .as_mut()
            .ok_or_else(Failure::bad_handle)?
            .render(rate, &mut pcm)
            .map_err(Failure::runtime)?;
        Ok(pcm)
    } else {
        call(handle, move |session| {
            session.mix(rate, &mut pcm)?;
            Ok(pcm)
        })
    }
}

pub(super) fn stop(handle: Handle) -> FfiResult<()> {
    let Worker { queue, thread, .. } = SESSIONS
        .lock()
        .map_err(|_| Failure::internal())?
        .live
        .remove(&handle)
        .ok_or_else(Failure::bad_handle)?;
    drop(queue);
    thread.join().map_err(|_| Failure::worker_stopped())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use katze_system2::audio::SoundState;

    #[test]
    fn session_unwind_disconnects_the_detached_mixer() {
        let mut sound = SoundState::default();
        let audio = Arc::new(Mutex::new(Some(sound.connect_output().unwrap())));
        let worker_audio = Arc::clone(&audio);
        let thread = thread::spawn(move || {
            let _audio = SessionMixer(Some(worker_audio));
            panic!("synthetic session failure");
        });
        assert!(thread.join().is_err());
        assert!(audio.lock().unwrap().is_none());
    }

    #[test]
    fn pending_steps_complete_when_the_session_worker_fails() {
        use crate::{
            ABSENT, Bytes, CreateInfo, HostCallbacks, INTERNAL, OK, create,
            host_types::{OpenRequest, OpenedSource},
        };
        use std::{mem::size_of, ptr, time::Duration};

        const SCRIPT: &[u8] = b"KCS\0\x02\0\0\0\0\0\0\0\x34\0\0\0\x01\0\0\0\x35\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\x80\0\0\0\x35\0\0\0\0\0\0\0\x01\0\0\0\x78\x9c\xb3\x06\0\0\x3c\0\x3c";
        unsafe extern "C" fn open(
            _: u64,
            request: *const OpenRequest,
            out: *mut OpenedSource,
        ) -> i32 {
            let request = unsafe { &*request };
            let Ok(name) =
                (unsafe { crate::view(request.name.bytes.data, request.name.bytes.len) })
            else {
                return ABSENT;
            };
            if request.kind != 1 || name != b"main.kcs" {
                return ABSENT;
            }
            unsafe {
                out.write(OpenedSource {
                    token: 1,
                    len: SCRIPT.len() as u64,
                })
            };
            OK
        }
        unsafe extern "C" fn read(
            _: u64,
            _: u64,
            offset: u64,
            data: *mut u8,
            capacity: usize,
            out: *mut usize,
        ) -> i32 {
            let source = &SCRIPT[offset as usize..];
            let len = capacity.min(source.len());
            unsafe {
                ptr::copy_nonoverlapping(source.as_ptr(), data, len);
                out.write(len);
            }
            OK
        }
        unsafe extern "C" fn close(_: u64, _: u64) {}

        let host = HostCallbacks {
            struct_size: size_of::<HostCallbacks>() as u32,
            reserved: 0,
            context: 0,
            open: Some(open),
            read_at: Some(read),
            close: Some(close),
            store: None,
            input: None,
            render: None,
            configure_input: None,
        };
        let mut info: CreateInfo = unsafe { std::mem::zeroed() };
        info.struct_size = size_of::<CreateInfo>() as u32;
        info.flags = crate::DETACHED_AUDIO;
        info.host = &host;
        info.startup_xml = Bytes::of(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><document><SCREEN><width>16</width><height>16</height></SCREEN><INT><int00><name>kcs</name><ext>kcs</ext></int00></INT></document>");
        info.entry = Bytes::of(b"main");
        let mut handle = 0;
        assert_eq!(unsafe { create(&info, &mut handle) }, OK);
        let (entered, ready) = mpsc::channel();
        let (resume, pending) = mpsc::channel();
        let failing = thread::spawn(move || {
            crate::present_with(handle, move |_, _, _, _| {
                entered.send(()).unwrap();
                pending.recv().unwrap();
                panic!("synthetic host presentation failure");
            })
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let (complete, result) = mpsc::channel();
        assert_eq!(
            crate::step_async(handle, 1, 16, move |status, flags, message| {
                complete.send((status, flags, message.to_owned())).unwrap();
            }),
            OK
        );
        resume.send(()).unwrap();
        assert_eq!(failing.join().unwrap(), INTERNAL);
        assert_eq!(
            result.recv_timeout(Duration::from_secs(2)),
            Ok((INTERNAL, 0, "Session thread stopped unexpectedly".into()))
        );
        assert!(matches!(
            mix(handle, 48_000, 2),
            Err(Failure(crate::HANDLE, _))
        ));
        assert_eq!(crate::destroy(handle), INTERNAL);
        assert_eq!(
            crate::step_async(handle, 2, 32, |_, _, _| unreachable!()),
            crate::HANDLE
        );
    }
}
