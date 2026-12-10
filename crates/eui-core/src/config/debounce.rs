//! A trailing-edge debouncer running on its own thread. Shared by `ConfigStore` and `StateStore`.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Calls an action once, `delay` after the *last* [`Debouncer::poke`]; further pokes inside the
/// window push the deadline back, so a burst of updates results in a single call.
pub(crate) struct Debouncer {
    shared: Arc<Shared>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    delay: Duration,
}

struct State {
    deadline: Option<Instant>,
    stop: bool,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    // The state is two plain fields; a poisoned lock cannot leave it inconsistent.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Debouncer {
    /// Starts the worker thread. `action` runs on that thread.
    pub(crate) fn spawn(name: &str, delay: Duration, action: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                deadline: None,
                stop: false,
            }),
            wake: Condvar::new(),
            delay,
        });
        let worker = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(&worker, &action))
            .ok();
        if handle.is_none() {
            tracing::error!("could not spawn the {name} thread, saves will only happen on flush()");
        }
        Self {
            shared,
            handle: Mutex::new(handle),
        }
    }

    /// Schedules (or reschedules) the action to run `delay` from now.
    pub(crate) fn poke(&self) {
        let mut st = lock(&self.shared.state);
        st.deadline = Some(Instant::now() + self.shared.delay);
        self.shared.wake.notify_all();
    }

    /// Cancels a pending run (used after an explicit flush).
    pub(crate) fn cancel(&self) {
        lock(&self.shared.state).deadline = None;
    }

    /// Stops the worker without running a pending action and joins the thread.
    pub(crate) fn stop(&self) {
        {
            let mut st = lock(&self.shared.state);
            st.stop = true;
            st.deadline = None;
            self.shared.wake.notify_all();
        }
        let handle = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(h) = handle {
            // Never join ourselves (the final Arc could be dropped on the worker thread).
            if h.thread().id() != std::thread::current().id() {
                let _ = h.join();
            }
        }
    }
}

fn run(shared: &Shared, action: &dyn Fn()) {
    let mut st = lock(&shared.state);
    loop {
        if st.stop {
            return;
        }
        match st.deadline {
            None => st = shared.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
            Some(deadline) => {
                let now = Instant::now();
                if now >= deadline {
                    st.deadline = None;
                    drop(st);
                    action();
                    st = lock(&shared.state);
                } else {
                    st = shared
                        .wake
                        .wait_timeout(st, deadline - now)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn burst_collapses_to_one_call() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&count);
        let d = Debouncer::spawn("test-debounce", Duration::from_millis(80), move || {
            c.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..10 {
            d.poke();
        }
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(count.load(Ordering::SeqCst), 1);
        d.poke();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(count.load(Ordering::SeqCst), 2);
        d.stop();
    }

    #[test]
    fn cancel_and_stop_suppress_the_action() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&count);
        let d = Debouncer::spawn("test-debounce2", Duration::from_millis(50), move || {
            c.fetch_add(1, Ordering::SeqCst);
        });
        d.poke();
        d.cancel();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        d.poke();
        d.stop();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
}
