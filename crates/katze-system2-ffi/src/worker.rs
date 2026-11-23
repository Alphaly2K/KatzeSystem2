use super::{Failure, FfiResult, Handle};
use crate::session::Session;
use katze_system2::host::audio::Mixer;
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
};

type Job = Box<dyn FnOnce(&mut Session) + Send>;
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
    thread: JoinHandle<()>,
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
            match make() {
                Ok((mut session, mixer)) => {
                    let audio = SessionMixer(mixer.map(|mixer| Arc::new(Mutex::new(Some(mixer)))));
                    if ready.send(Ok(audio.0.clone())).is_ok() {
                        for job in jobs {
                            job(&mut session);
                        }
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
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
            thread.join().map_err(|_| Failure::worker_stopped())?;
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
    let job = Box::new(move |session: &mut Session| {
        let _ = send.send(run(session));
    });
    submit(handle, job)?;
    receive.recv().map_err(|_| Failure::worker_stopped())?
}

pub(super) fn submit(handle: Handle, job: Job) -> FfiResult<()> {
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
    thread.join().map_err(|_| Failure::worker_stopped())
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
}
