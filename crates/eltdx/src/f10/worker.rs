use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bytes::Bytes;
use eltdx_runtime::execution::AttemptAuthorization;
use url::Url;

use super::control::Control;
use super::http::{ConnectionKey, IdleConnection, WireReply};
use super::F10Config;
use crate::operation::OperationContext;
use crate::session::OwnerTaskGroup;
use crate::{Error, ErrorKind, Result, TimeoutPhase};

pub(crate) enum Work {
    Connect(Url),
    Post {
        url: Url,
        body: Bytes,
        retain_payload: bool,
        retain_wire: bool,
    },
}
struct State {
    result: Option<Result<WireReply>>,
    done: bool,
}
pub(crate) struct Job {
    state: Mutex<State>,
    changed: Condvar,
    stop: Arc<AtomicBool>,
    _slot: Mutex<Option<Slot>>,
}
impl std::fmt::Debug for Job {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("F10Job").finish_non_exhaustive()
    }
}
impl Job {
    pub fn execute(
        pool: &Pool,
        config: F10Config,
        work: Work,
        authorization: Arc<dyn AttemptAuthorization>,
        context: &OperationContext,
        slot: Slot,
    ) -> Result<WireReply> {
        let job = Arc::new(Self {
            state: Mutex::new(State {
                result: None,
                done: false,
            }),
            changed: Condvar::new(),
            stop: Arc::new(AtomicBool::new(false)),
            _slot: Mutex::new(Some(slot)),
        });
        let registered: Arc<dyn OwnerTaskGroup> = job.clone();
        context
            .owner()
            .register_task_group(Arc::clone(&registered))?;
        let deadline = context
            .sponsor()
            .deadline()
            .unwrap_or_else(|| Instant::now() + config.timeout);
        let control = Control {
            sponsor: context.sponsor(),
            stop: Arc::clone(&job.stop),
            deadline,
        };
        let task = Arc::clone(&job);
        let key = match &work {
            Work::Connect(_) => None,
            Work::Post { url, .. } => Some(ConnectionKey::new(&config, url)),
        };
        let submitted = pool.submit(
            context,
            key,
            Box::new(move |worker, runtime, idle| {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    control.check(TimeoutPhase::Startup)?;
                    if runtime.is_none() {
                        *runtime = Some(
                            tokio::runtime::Builder::new_current_thread()
                                .enable_all()
                                .build()
                                .map_err(|error| {
                                    Error::new(ErrorKind::Internal, "cannot start F10 runtime")
                                        .with_source(error)
                                })?,
                        );
                    }
                    let runtime = runtime.as_ref().ok_or_else(poisoned)?;
                    runtime.block_on(async {
                        match work {
                            Work::Connect(url) => {
                                idle.take();
                                super::http::connect(&config, &url, authorization, &control).await
                            }
                            Work::Post {
                                url,
                                body,
                                retain_payload,
                                retain_wire,
                            } => {
                                super::http::post(
                                    idle,
                                    &worker.ready,
                                    &config,
                                    url,
                                    body,
                                    authorization,
                                    &control,
                                    retain_payload,
                                    retain_wire,
                                )
                                .await
                            }
                        }
                    })
                }));
                let result = match result {
                    Ok(result) => result,
                    Err(_) => {
                        idle.take();
                        runtime.take();
                        Err(Error::new(ErrorKind::Internal, "F10 worker panicked"))
                    }
                };
                if let Some(active) = runtime.as_ref() {
                    active.block_on(async {
                        tokio::task::yield_now().await;
                        tokio::task::yield_now().await;
                    });
                    if active.metrics().num_alive_tasks() != 0 {
                        idle.take();
                        runtime.take();
                    }
                }
                worker
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .running = false;
                let mut state = task
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                state.result = Some(result);
                state.done = true;
                task.changed.notify_all();
            }),
        );
        if let Err(error) = submitted {
            job.state.lock().map_err(|_| poisoned())?.done = true;
            context.owner().unregister_task_group(&registered);
            return Err(error);
        }
        let guard = StopOnDrop(Arc::clone(&job));
        let output = loop {
            if let Err(root) = context.check_boundary(TimeoutPhase::Response) {
                job.stop();
                context.ensure_cleanup_budget()?;
                let deadline = Instant::now()
                    .checked_add(context.cleanup_remaining()?)
                    .ok_or_else(poisoned)?;
                match job.close_until(deadline) {
                    Ok(()) => {
                        context.owner().unregister_task_group(&registered);
                        break Err(root);
                    }
                    Err(cleanup) => {
                        break Err(Error::new(
                            ErrorKind::CancelUnconfirmed,
                            "F10 cancellation could not confirm task release",
                        )
                        .with_source(root)
                        .with_cleanup_failure(cleanup))
                    }
                }
            }
            let mut state = job.state.lock().map_err(|_| poisoned())?;
            if state.done {
                let result = state.result.take().ok_or_else(poisoned)?;
                drop(state);
                if let Err(cleanup) = job.close_until(Instant::now()) {
                    let root = match result {
                        Err(root) => root,
                        Ok(_) => cleanup.clone(),
                    };
                    return Err(Error::new(
                        ErrorKind::CancelUnconfirmed,
                        "F10 completed job could not be released",
                    )
                    .with_source(root)
                    .with_cleanup_failure(cleanup));
                }
                context.owner().unregister_task_group(&registered);
                break result;
            }
            state = job
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .map_err(|_| poisoned())?
                .0;
            drop(state);
        };
        drop(guard);
        output
    }
}
struct StopOnDrop(Arc<Job>);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}
impl OwnerTaskGroup for Job {
    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.changed.notify_all();
    }
    fn close_until(&self, deadline: Instant) -> Result<()> {
        self.stop();
        {
            let mut state = self.state.lock().map_err(|_| poisoned())?;
            while !state.done {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Error::new(
                        ErrorKind::CloseTimeout,
                        "F10 worker did not retire before cleanup deadline",
                    ));
                }
                state = self
                    .changed
                    .wait_timeout(state, remaining.min(Duration::from_millis(2)))
                    .map_err(|_| poisoned())?
                    .0;
            }
        }
        self._slot.lock().map_err(|_| poisoned())?.take();
        Ok(())
    }
    fn completed(&self) -> bool {
        self.state.lock().map(|state| state.done).unwrap_or(false)
    }
}
fn poisoned() -> Error {
    Error::new(ErrorKind::Internal, "F10 job state unavailable")
}

type Task = Box<
    dyn FnOnce(&Worker, &mut Option<tokio::runtime::Runtime>, &mut Option<IdleConnection>) + Send,
>;

#[derive(Default)]
struct WorkerState {
    handle: Option<JoinHandle<()>>,
    pending: Option<Task>,
    running: bool,
    key: Option<ConnectionKey>,
}
#[derive(Default)]
struct Worker {
    state: Mutex<WorkerState>,
    changed: Condvar,
    stopped: AtomicBool,
    thread: OnceLock<thread::Thread>,
    ready: Arc<tokio::sync::Notify>,
}
impl std::fmt::Debug for Worker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("F10Worker").finish_non_exhaustive()
    }
}
impl Worker {
    fn matches(&self, key: &Option<ConnectionKey>) -> bool {
        self.state
            .lock()
            .map(|state| key.is_none() || state.key.is_none() || state.key == *key)
            .unwrap_or(false)
    }
    fn load(&self) -> usize {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if self.stopped.load(Ordering::Acquire) {
            usize::MAX
        } else {
            usize::from(state.running) + usize::from(state.pending.is_some())
        }
    }
    fn available(&self) -> bool {
        self.state
            .lock()
            .map(|state| !self.stopped.load(Ordering::Acquire) && state.pending.is_none())
            .unwrap_or(false)
    }
    fn submit(self: &Arc<Self>, key: Option<ConnectionKey>, task: Task) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        if self.stopped.load(Ordering::Acquire) {
            return Err(Error::new(ErrorKind::Closed, "F10 worker is closed"));
        }
        if state.pending.is_some() {
            return Err(Error::new(ErrorKind::Internal, "F10 worker queue is full"));
        }
        state.pending = Some(task);
        state.key = key;
        if state.handle.is_none() {
            let worker = Arc::clone(self);
            match thread::Builder::new()
                .name("eltdx-f10-worker".to_owned())
                .spawn(move || worker.run())
            {
                Ok(handle) => state.handle = Some(handle),
                Err(error) => {
                    state.pending.take();
                    return Err(Error::new(ErrorKind::Internal, "cannot spawn F10 worker")
                        .with_source(error));
                }
            }
        }
        if let Some(worker) = self.thread.get() {
            worker.unpark();
        }
        self.ready.notify_one();
        Ok(())
    }
    fn run(&self) {
        let _ = self.thread.set(thread::current());
        let mut runtime: Option<tokio::runtime::Runtime> = None;
        let mut idle: Option<IdleConnection> = None;
        loop {
            let task = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                let task = state.pending.take();
                state.running = task.is_some();
                task
            };
            let Some(task) = task else {
                if self.stopped.load(Ordering::Acquire) {
                    break;
                }
                match (runtime.as_ref(), idle.as_mut()) {
                    (Some(runtime), Some(connection)) => {
                        if runtime.block_on(connection.wait(&self.ready)) {
                            idle.take();
                        }
                    }
                    _ => thread::park(),
                }
                continue;
            };
            task(self, &mut runtime, &mut idle);
            self.state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .running = false;
            self.changed.notify_all();
        }
        drop(idle);
        drop(runtime);
        self.changed.notify_all();
    }
}
impl OwnerTaskGroup for Worker {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.thread.get() {
            worker.unpark();
        }
        self.ready.notify_one();
        self.changed.notify_all();
    }
    fn close_until(&self, deadline: Instant) -> Result<()> {
        self.stop();
        let handle = {
            let mut state = self.state.lock().map_err(|_| poisoned())?;
            while state
                .handle
                .as_ref()
                .is_some_and(|handle| !handle.is_finished())
            {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Error::new(
                        ErrorKind::CloseTimeout,
                        "F10 worker did not stop before cleanup deadline",
                    ));
                }
                state = self
                    .changed
                    .wait_timeout(state, remaining.min(Duration::from_millis(2)))
                    .map_err(|_| poisoned())?
                    .0;
            }
            state.handle.take()
        };
        if let Some(handle) = handle {
            handle
                .join()
                .map_err(|_| Error::new(ErrorKind::Internal, "F10 worker join failed"))?;
        }
        Ok(())
    }
    fn completed(&self) -> bool {
        self.state
            .lock()
            .map(|state| {
                self.stopped.load(Ordering::Acquire)
                    && state
                        .handle
                        .as_ref()
                        .is_none_or(|handle| handle.is_finished())
            })
            .unwrap_or(false)
    }
}
#[derive(Debug)]
pub(crate) struct Pool {
    workers: Mutex<Vec<Arc<Worker>>>,
    maximum: usize,
}
impl Pool {
    pub fn new(maximum: usize) -> Self {
        Self {
            workers: Mutex::new(Vec::new()),
            maximum,
        }
    }
    fn submit(
        &self,
        context: &OperationContext,
        key: Option<ConnectionKey>,
        task: Task,
    ) -> Result<()> {
        let mut workers = self.workers.lock().map_err(|_| poisoned())?;
        let available = workers
            .iter()
            .min_by_key(|worker| (worker.load(), !worker.matches(&key)));
        if available.is_none_or(|worker| worker.load() != 0 || !worker.matches(&key))
            && workers.len() < self.maximum
        {
            let worker = Arc::new(Worker::default());
            context
                .owner()
                .register_task_group(Arc::clone(&worker) as Arc<dyn OwnerTaskGroup>)?;
            workers.push(Arc::clone(&worker));
            worker.submit(key, task)
        } else {
            available
                .filter(|worker| worker.load() == 0)
                .or_else(|| workers.iter().find(|worker| worker.available()))
                .ok_or_else(poisoned)?
                .submit(key, task)
        }
    }
}

#[derive(Debug)]
pub(crate) struct Concurrency {
    active: Mutex<usize>,
    changed: Condvar,
    maximum: usize,
}
impl Concurrency {
    pub fn new(maximum: usize) -> Self {
        Self {
            active: Mutex::new(0),
            changed: Condvar::new(),
            maximum,
        }
    }
    pub fn acquire(self: &Arc<Self>, context: &OperationContext) -> Result<Slot> {
        let mut active = self.active.lock().map_err(|_| poisoned())?;
        loop {
            // Completed jobs whose callers observed unconfirmed cleanup stay
            // registered. Reap them outside the gate lock before waiting for a
            // slot, so they cannot strand capacity or deadlock slot release.
            drop(active);
            context.owner().reap_completed_tasks();
            active = self.active.lock().map_err(|_| poisoned())?;
            context.check_boundary(TimeoutPhase::Queue)?;
            if *active < self.maximum {
                *active += 1;
                return Ok(Slot {
                    _lease: Arc::new(Lease(Arc::clone(self))),
                    prerequisites: Vec::new(),
                });
            }
            active = self
                .changed
                .wait_timeout(active, Duration::from_millis(10))
                .map_err(|_| poisoned())?
                .0;
        }
    }
}
#[derive(Clone)]
pub(crate) struct Slot {
    _lease: Arc<Lease>,
    prerequisites: Vec<Slot>,
}
impl Slot {
    /// A probe's serial admission must remain held by the registered job if
    /// its caller cannot confirm cleanup. Clones share the underlying leases.
    pub fn holding(mut self, prerequisite: Slot) -> Self {
        self.prerequisites.push(prerequisite);
        self
    }
}
struct Lease(Arc<Concurrency>);
impl Drop for Lease {
    fn drop(&mut self) {
        let mut active = self
            .0
            .active
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *active = active.saturating_sub(1);
        self.0.changed.notify_one();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::f10::F10Client;
    use crate::OperationOptions;
    use std::sync::mpsc;

    #[test]
    fn stop_signals_without_waiting_for_worker_state() {
        let worker = Worker::default();
        let state = worker.state.lock().expect("worker state");
        worker.stop();
        assert!(worker.stopped.load(Ordering::Acquire));
        drop(state);
        worker
            .close_until(Instant::now())
            .expect("lazy worker closes");
    }

    #[test]
    fn sequential_jobs_reuse_worker_and_runtime_until_owner_close() {
        let client = F10Client::builder().build().expect("lazy owner");
        let context = client
            .context(Instant::now(), "reuse", &OperationOptions::default())
            .expect("operation");
        let pool = Pool::new(1);
        let (sent, received) = mpsc::channel();
        let mut observations = Vec::new();
        for _ in 0..2 {
            let sent = sent.clone();
            pool.submit(
                &context,
                None,
                Box::new(move |_, runtime, _| {
                    let reused = runtime.is_some();
                    if runtime.is_none() {
                        *runtime = Some(
                            tokio::runtime::Builder::new_current_thread()
                                .enable_all()
                                .build()
                                .expect("runtime"),
                        );
                    }
                    sent.send((thread::current().id(), reused))
                        .expect("observation");
                }),
            )
            .expect("worker accepts job");
            observations.push(
                received
                    .recv_timeout(Duration::from_secs(1))
                    .expect("job finished"),
            );
        }
        assert!(!observations[0].1);
        assert!(observations[1].1);
        assert_eq!(observations[0].0, observations[1].0);
        context.finish().expect("operation finished");
        drop(context);
        client.close().expect("owner joins reusable worker");
        let workers = pool.workers.lock().expect("pool");
        assert_eq!(workers.len(), 1);
        assert!(workers[0].state.lock().expect("worker").handle.is_none());
    }
}
