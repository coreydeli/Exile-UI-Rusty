//! Background jobs on the tokio runtime (ADR-0010): HTTP, D-Bus, OCR subprocesses, big file parsing.
//!
//! The core thread never blocks. It starts a job and later receives `Event::JobDone(id, result)`.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::Sender;
use tokio::runtime::{Builder, Handle, Runtime};
use tracing::warn;

use crate::event::{Event, JobId, JobResult};

/// Owns the shared tokio runtime (2 worker threads, ADR-0010). Drop it to shut the runtime down.
pub struct JobRuntime {
    runtime: Runtime,
}

impl JobRuntime {
    /// Starts a runtime with `worker_threads` workers.
    pub fn new(worker_threads: usize) -> std::io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(worker_threads.max(1))
            .thread_name("eui-jobs")
            .enable_all()
            .build()?;
        Ok(Self { runtime })
    }

    /// The default runtime: 2 workers.
    pub fn default_runtime() -> std::io::Result<Self> {
        Self::new(2)
    }

    /// A handle for spawning onto the runtime.
    pub fn handle(&self) -> Handle {
        self.runtime.handle().clone()
    }

    /// A [`JobSpawner`] posting results to `bus`.
    pub fn spawner(&self, bus: Sender<Event>) -> JobSpawner {
        JobSpawner::new(self.handle(), bus)
    }
}

/// Starts jobs and routes their results back to the core loop as `Event::JobDone`.
#[derive(Debug, Clone)]
pub struct JobSpawner {
    handle: Handle,
    bus: Sender<Event>,
    next: Arc<AtomicU64>,
}

impl JobSpawner {
    /// A spawner running on `handle` and posting to `bus`.
    pub fn new(handle: Handle, bus: Sender<Event>) -> Self {
        Self {
            handle,
            bus,
            next: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Allocates a fresh job id without starting anything (for callback-based platform calls,
    /// see [`JobSpawner::completer`]).
    pub fn next_id(&self) -> JobId {
        JobId(self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Runs a future on the runtime. Its output arrives as `Event::JobDone(id, JobResult)`.
    pub fn spawn<F, T>(&self, fut: F) -> JobId
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let id = self.next_id();
        let bus = self.bus.clone();
        self.handle.spawn(async move {
            let out = fut.await;
            post(&bus, id, out);
        });
        id
    }

    /// Runs blocking code (file parsing, subprocesses) on the runtime's blocking pool.
    pub fn spawn_blocking<F, T>(&self, f: F) -> JobId
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let id = self.next_id();
        let bus = self.bus.clone();
        self.handle.spawn_blocking(move || {
            let out = f();
            post(&bus, id, out);
        });
        id
    }

    /// A one-shot callback that posts its argument as the result of job `id`.
    ///
    /// Use it with platform calls that report through a callback:
    /// `let id = jobs.next_id(); clipboard.copy_from_game(timeout, Box::new(jobs.completer(id)));`
    pub fn completer<R: Send + 'static>(&self, id: JobId) -> impl FnOnce(R) + Send + 'static {
        let bus = self.bus.clone();
        move |result| post(&bus, id, result)
    }

    /// The runtime handle, for code that needs to spawn tasks that report differently.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}

fn post<T: Send + 'static>(bus: &Sender<Event>, id: JobId, value: T) {
    if bus.send(Event::JobDone(id, JobResult::new(value))).is_err() {
        warn!(?id, "job finished after the core loop stopped, result dropped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn recv_done(rx: &crossbeam_channel::Receiver<Event>) -> (JobId, JobResult) {
        match rx.recv_timeout(Duration::from_secs(10)).expect("job result") {
            Event::JobDone(id, r) => (id, r),
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn async_job_result_arrives_on_the_bus() {
        let rt = JobRuntime::default_runtime().unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let jobs = rt.spawner(tx);
        let id = jobs.spawn(async { 6 * 7 });
        let (got, result) = recv_done(&rx);
        assert_eq!(got, id);
        assert_eq!(result.downcast::<i32>().unwrap(), 42);
    }

    #[test]
    fn blocking_job_and_unique_ids() {
        let rt = JobRuntime::new(1).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let jobs = rt.spawner(tx);
        let a = jobs.spawn_blocking(|| {
            std::thread::sleep(Duration::from_millis(20));
            "slow".to_string()
        });
        let b = jobs.spawn_blocking(|| "fast".to_string());
        assert_ne!(a, b);
        let mut results = std::collections::HashMap::new();
        for _ in 0..2 {
            let (id, r) = recv_done(&rx);
            results.insert(id, r.downcast::<String>().unwrap());
        }
        assert_eq!(results[&a], "slow");
        assert_eq!(results[&b], "fast");
    }

    #[test]
    fn completer_bridges_callbacks() {
        let rt = JobRuntime::new(1).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let jobs = rt.spawner(tx);
        let id = jobs.next_id();
        let done = jobs.completer::<Result<Option<String>, String>>(id);
        std::thread::spawn(move || done(Ok(Some("clip".into()))));
        let (got, r) = recv_done(&rx);
        assert_eq!(got, id);
        assert_eq!(
            r.downcast::<Result<Option<String>, String>>().unwrap(),
            Ok(Some("clip".to_string()))
        );
    }

    #[test]
    fn result_after_shutdown_is_dropped_quietly() {
        let rt = JobRuntime::new(1).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let jobs = rt.spawner(tx);
        drop(rx);
        let id = jobs.next_id();
        jobs.completer::<u8>(id)(1); // must not panic
    }
}
