use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eltdx_runtime::engine::SIGNAL_POLL_INTERVAL;

use crate::operation::OperationContext;
use crate::session::OwnerTaskGroup;
use crate::{Error, ErrorKind, Result, TimeoutPhase};

thread_local! {
    static SERVICE_WORKER: Cell<bool> = const { Cell::new(false) };
}

struct Job {
    batch: Option<Arc<()>>,
    action: Box<dyn FnOnce() + Send>,
    cancel: Box<dyn FnOnce(Error) + Send>,
}

impl Job {
    fn cancel(self, error: Error) {
        let Self { action, cancel, .. } = self;
        drop(action);
        cancel(error);
    }
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    workers: Vec<JoinHandle<()>>,
    live: usize,
    active: usize,
    capacity: usize,
    stopped: bool,
    #[cfg(test)]
    submission_failure: Option<Error>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
pub(crate) struct Executor {
    shared: Arc<Shared>,
}

type ServiceAction<Output> = Box<dyn FnOnce() -> Result<Output> + Send>;
type ReadyNotifier = Arc<Mutex<Option<mpsc::Sender<()>>>>;

pub struct PendingService<Output> {
    executor: Arc<Executor>,
    waiting: Option<Job>,
    queued: Arc<Mutex<Option<ServiceAction<Output>>>>,
    receiver: mpsc::Receiver<Result<Output>>,
    ready: ReadyNotifier,
}

impl<Output> PendingService<Output> {
    pub fn notify_when_ready(&mut self, sender: mpsc::Sender<()>) {
        *self.ready.lock().unwrap_or_else(|error| error.into_inner()) = Some(sender.clone());
        let _ = sender.send(());
    }

    pub fn poll(&mut self) -> Result<Option<Result<Output>>> {
        self.wait_timeout(Duration::ZERO)
    }

    pub fn cancel_queued(&mut self) -> bool {
        let action = self
            .queued
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if action.is_some() {
            self.waiting.take();
            drop(action);
            true
        } else {
            false
        }
    }

    pub fn wait_timeout(&mut self, timeout: Duration) -> Result<Option<Result<Output>>> {
        if let Some(job) = self.waiting.take() {
            self.waiting = self.executor.submit(job)?;
            if self.waiting.is_some() {
                thread::sleep(timeout.min(SIGNAL_POLL_INTERVAL));
                return Ok(None);
            }
        }
        match self.receiver.recv_timeout(timeout) {
            Ok(result) => Ok(Some(result)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(closed()),
        }
    }
}

fn notify_ready(notifier: &ReadyNotifier) {
    if let Some(sender) = notifier
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
    {
        let _ = sender.send(());
    }
}

impl<Output> Drop for PendingService<Output> {
    fn drop(&mut self) {
        self.cancel_queued();
    }
}

impl std::fmt::Debug for Executor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServiceExecutor")
            .finish_non_exhaustive()
    }
}

impl Executor {
    pub(crate) fn start<Output: Send + 'static>(
        self: &Arc<Self>,
        action: impl FnOnce() -> Result<Output> + Send + 'static,
    ) -> PendingService<Output> {
        let (sender, receiver) = mpsc::channel();
        let cancelled = sender.clone();
        let queued: Arc<Mutex<Option<ServiceAction<Output>>>> =
            Arc::new(Mutex::new(Some(Box::new(action))));
        let work = Arc::clone(&queued);
        let cancellation = Arc::clone(&queued);
        let ready = Arc::new(Mutex::new(None));
        let completed = Arc::clone(&ready);
        let stopped = Arc::clone(&ready);
        let job = Job {
            batch: None,
            action: Box::new(move || {
                let Some(action) = work
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
                else {
                    return;
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
                    .unwrap_or_else(|_| {
                        Err(Error::new(ErrorKind::Internal, "service task panicked"))
                    });
                let _ = sender.send(result);
                notify_ready(&completed);
            }),
            cancel: Box::new(move |error| {
                cancellation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                let _ = cancelled.send(Err(error));
                notify_ready(&stopped);
            }),
        };
        PendingService {
            executor: Arc::clone(self),
            waiting: Some(job),
            queued,
            receiver,
            ready,
        }
    }

    pub(crate) fn prepare(&self, capacity: usize) -> Result<()> {
        let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
        if state.stopped {
            return Err(closed());
        }
        state.capacity = state.capacity.max(capacity.max(1));
        Ok(())
    }

    fn submit(&self, job: Job) -> Result<Option<Job>> {
        let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
        if state.stopped {
            return Err(closed());
        }
        #[cfg(test)]
        if let Some(error) = state.submission_failure.take() {
            return Err(error);
        }
        if state.jobs.len() >= state.capacity {
            return Ok(Some(job));
        }
        let demand = state.capacity.min(state.active + state.jobs.len() + 1);
        while state.live < demand {
            let shared = Arc::clone(&self.shared);
            let worker = thread::Builder::new()
                .name("eltdx-service".into())
                .spawn(move || worker_loop(shared))
                .map_err(|error| {
                    Error::new(ErrorKind::Internal, "cannot start service worker")
                        .with_source(error)
                })?;
            state.live += 1;
            state.workers.push(worker);
        }
        state.jobs.push_back(job);
        self.shared.changed.notify_one();
        Ok(None)
    }

    fn cancel_batch(&self, batch: &Arc<()>, error: &Error) {
        let cancelled = {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let mut cancelled = Vec::new();
            let mut queued = std::mem::take(&mut state.jobs);
            while let Some(job) = queued.pop_front() {
                if job
                    .batch
                    .as_ref()
                    .is_some_and(|queued| Arc::ptr_eq(queued, batch))
                {
                    cancelled.push(job);
                } else {
                    state.jobs.push_back(job);
                }
            }
            self.shared.changed.notify_all();
            cancelled
        };
        for job in cancelled {
            job.cancel(error.clone());
        }
    }
}

fn worker_loop(shared: Arc<Shared>) {
    SERVICE_WORKER.set(true);
    loop {
        let job = {
            let mut state = shared
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            loop {
                if state.stopped {
                    state.live = state.live.saturating_sub(1);
                    shared.changed.notify_all();
                    return;
                }
                if let Some(job) = state.jobs.pop_front() {
                    state.active += 1;
                    shared.changed.notify_all();
                    break job;
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|error| error.into_inner());
            }
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.action));
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        state.active = state.active.saturating_sub(1);
        shared.changed.notify_all();
    }
}

impl OwnerTaskGroup for Executor {
    fn stop(&self) {
        let jobs = {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            state.stopped = true;
            self.shared.changed.notify_all();
            std::mem::take(&mut state.jobs)
        };
        for job in jobs {
            job.cancel(closed());
        }
    }

    fn close_until(&self, deadline: Instant) -> Result<()> {
        self.stop();
        let workers = {
            let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
            if state
                .workers
                .iter()
                .any(|worker| worker.thread().id() == thread::current().id())
            {
                return Err(Error::new(
                    ErrorKind::CloseTimeout,
                    "service worker cannot join itself",
                ));
            }
            while state.live != 0 {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Error::new(
                        ErrorKind::CloseTimeout,
                        "service workers have not retired",
                    ));
                }
                state = self
                    .shared
                    .changed
                    .wait_timeout(state, remaining)
                    .map_err(|_| poisoned())?
                    .0;
            }
            std::mem::take(&mut state.workers)
        };
        for worker in workers {
            worker
                .join()
                .map_err(|_| Error::new(ErrorKind::Internal, "service worker panicked"))?;
        }
        Ok(())
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug)]
pub struct LegacyServicePool {
    executor: Arc<Executor>,
}

impl LegacyServicePool {
    pub fn new(capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(Error::new(
                ErrorKind::InvalidArgument,
                "service pool capacity must be positive",
            ));
        }
        let executor = Arc::new(Executor::default());
        executor.prepare(capacity)?;
        Ok(Self { executor })
    }

    pub fn start<Output: Send + 'static>(
        &self,
        action: impl FnOnce() -> Result<Output> + Send + 'static,
    ) -> PendingService<Output> {
        self.executor.start(action)
    }

    pub fn close_until(&self, deadline: Instant) -> Result<()> {
        self.executor.close_until(deadline)
    }
}

impl Drop for LegacyServicePool {
    fn drop(&mut self) {
        self.executor.stop();
    }
}

pub(crate) fn map_ordered<Input, Output, Task>(
    context: &Arc<OperationContext>,
    capacity: usize,
    inputs: Vec<Input>,
    task: Task,
) -> Result<Vec<Output>>
where
    Input: Send + 'static,
    Output: Send + 'static,
    Task: Fn(usize, Input, &OperationContext) -> Result<Output> + Send + Sync + 'static,
{
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    if SERVICE_WORKER.get() || capacity <= 1 {
        return inputs
            .into_iter()
            .enumerate()
            .map(|(index, input)| {
                context.check_boundary(TimeoutPhase::Admission)?;
                task(index, input, context)
            })
            .collect();
    }
    let maximum = capacity.min(inputs.len()).max(1);
    let executor = context.owner().service_executor(maximum)?;
    let mut results = Vec::with_capacity(inputs.len());
    results.resize_with(inputs.len(), || None);
    let task = Arc::new(task);
    let (sender, receiver) = mpsc::channel();
    let mut inputs = inputs.into_iter().enumerate();
    let mut next = inputs.next();
    let mut waiting = None;
    let mut pending = 0usize;
    let mut failure = None;
    let mut cleanup_failure: Option<(usize, Error)> = None;
    let mut stop = None;
    let batch = Arc::new(());
    let mut queue_cancelled = false;
    loop {
        if stop.is_none() {
            stop = context.check_boundary(TimeoutPhase::Admission).err();
        }
        if stop.is_none() {
            while pending < maximum && failure.is_none() {
                let job = if let Some(job) = waiting.take() {
                    job
                } else if let Some((index, input)) = next.take() {
                    next = inputs.next();
                    make_job(
                        Arc::clone(&batch),
                        index,
                        input,
                        Arc::clone(context),
                        Arc::clone(&task),
                        sender.clone(),
                    )
                } else {
                    break;
                };
                match executor.submit(job) {
                    Ok(None) => pending += 1,
                    Ok(Some(job)) => {
                        waiting = Some(job);
                        break;
                    }
                    Err(error) => {
                        stop = Some(context.stop(error));
                        break;
                    }
                }
            }
        }
        if let Some(error) = &stop {
            if !queue_cancelled {
                waiting.take();
                executor.cancel_batch(&batch, error);
                queue_cancelled = true;
            }
        }
        if pending == 0
            && (stop.is_some() || failure.is_some() || (next.is_none() && waiting.is_none()))
        {
            break;
        }
        let wait_timeout = if stop.is_some() {
            context.ensure_cleanup_budget()?;
            context.cleanup_remaining()?.min(SIGNAL_POLL_INTERVAL)
        } else {
            SIGNAL_POLL_INTERVAL
        };
        match receiver.recv_timeout(wait_timeout) {
            Ok((index, result)) => {
                pending = pending.saturating_sub(1);
                if let Err(error) = &result {
                    if error.kind() == ErrorKind::CancelUnconfirmed
                        && cleanup_failure
                            .as_ref()
                            .is_none_or(|(previous, _)| index < *previous)
                    {
                        cleanup_failure = Some((index, error.clone()));
                    }
                }
                if result.is_err() {
                    failure = Some(failure.map_or(index, |previous: usize| previous.min(index)));
                }
                results[index] = Some(result);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if stop.is_some() && context.cleanup_remaining()?.is_zero() {
                    if let Some((_, error)) = cleanup_failure {
                        return Err(error);
                    }
                    return Err(Error::new(
                        ErrorKind::CancelUnconfirmed,
                        "batch tasks have not retired",
                    )
                    .with_source(stop.take().ok_or_else(poisoned)?)
                    .with_cleanup_failure(Error::new(
                        ErrorKind::Timeout,
                        "batch cleanup deadline elapsed",
                    )));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(closed()),
        }
    }
    if let Some((_, error)) = cleanup_failure {
        return Err(error);
    }
    if let Some(error) = stop {
        return Err(error);
    }
    let mut output = Vec::with_capacity(results.len());
    for result in results {
        match result {
            Some(result) => output.push(result?),
            None => return Err(Error::new(ErrorKind::Internal, "batch result is missing")),
        }
    }
    Ok(output)
}

fn make_job<Input, Output, Task>(
    batch: Arc<()>,
    index: usize,
    input: Input,
    context: Arc<OperationContext>,
    task: Arc<Task>,
    sender: mpsc::Sender<(usize, Result<Output>)>,
) -> Job
where
    Input: Send + 'static,
    Output: Send + 'static,
    Task: Fn(usize, Input, &OperationContext) -> Result<Output> + Send + Sync + 'static,
{
    let cancelled = sender.clone();
    Job {
        batch: Some(batch),
        action: Box::new(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                context.check_boundary(TimeoutPhase::Admission)?;
                task(index, input, &context)
            }))
            .unwrap_or_else(|_| Err(Error::new(ErrorKind::Internal, "batch task panicked")));
            let _ = sender.send((index, result));
        }),
        cancel: Box::new(move |error| {
            let _ = cancelled.send((index, Err(error)));
        }),
    }
}

fn poisoned() -> Error {
    Error::new(ErrorKind::Internal, "service executor state is poisoned")
}

fn closed() -> Error {
    Error::new(ErrorKind::Closed, "service executor is closed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigDraft;
    use crate::operation::{CancellationToken, OperationOptions};
    use crate::session::SessionOwner;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn context(options: OperationOptions) -> Arc<OperationContext> {
        context_with_cleanup(options, Duration::from_secs(1))
    }

    fn context_with_cleanup(
        options: OperationOptions,
        cleanup_timeout: Duration,
    ) -> Arc<OperationContext> {
        let config = ConfigDraft {
            cleanup_timeout,
            ..ConfigDraft::default()
        }
        .validate()
        .unwrap();
        let owner = Arc::new(SessionOwner::new(
            Duration::from_secs(2),
            Duration::from_secs(2),
        ));
        Arc::new(
            OperationContext::rust_public(
                Instant::now(),
                "scheduler_test",
                owner,
                &config,
                &options,
            )
            .unwrap(),
        )
    }

    fn close_context(context: Arc<OperationContext>) {
        let owner = Arc::clone(context.owner());
        drop(context);
        owner.close().unwrap();
    }

    #[test]
    fn legacy_service_pool_reuses_workers_and_joins_on_close() {
        let pool = LegacyServicePool::new(1).unwrap();
        assert!(pool
            .executor
            .shared
            .state
            .lock()
            .unwrap()
            .workers
            .is_empty());
        let mut identities = HashSet::new();
        for _ in 0..4 {
            let mut pending = pool.start(|| Ok(thread::current().id()));
            let output = pending
                .wait_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap()
                .unwrap();
            identities.insert(output);
        }
        assert_eq!(identities.len(), 1);
        pool.close_until(Instant::now() + Duration::from_secs(1))
            .unwrap();
        let state = pool.executor.shared.state.lock().unwrap();
        assert_eq!(state.live, 0);
        assert!(state.workers.is_empty());
        drop(state);
        let mut rejected = pool.start(|| Ok(()));
        assert_eq!(rejected.poll().unwrap_err().kind(), ErrorKind::Closed);
        pool.close_until(Instant::now() + Duration::from_secs(1))
            .unwrap();
    }

    #[test]
    fn legacy_service_pool_rejects_zero_capacity() {
        assert_eq!(
            LegacyServicePool::new(0).unwrap_err().kind(),
            ErrorKind::InvalidArgument,
        );
    }

    #[test]
    fn slow_first_item_does_not_block_replenishment_or_change_order() {
        let context = context(OperationOptions::default().with_timeout(Duration::from_secs(2)));
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        let output = map_ordered(
            &context,
            2,
            vec![0usize, 1, 2, 3],
            move |index, value, _| {
                if index == 0 {
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                } else if index == 2 {
                    release.send(()).unwrap();
                }
                Ok(value)
            },
        )
        .unwrap();
        assert_eq!(output, vec![0, 1, 2, 3]);
        context.finish().unwrap();
        close_context(context);
    }

    #[test]
    fn workers_are_reused_and_nested_batches_complete() {
        let context = context(OperationOptions::default());
        let first = map_ordered(&context, 2, vec![0usize; 8], |_, _, _| {
            Ok(thread::current().id())
        })
        .unwrap();
        let second = map_ordered(&context, 2, vec![0usize; 8], |_, _, _| {
            Ok(thread::current().id())
        })
        .unwrap();
        let threads = first.into_iter().chain(second).collect::<HashSet<_>>();
        assert!(threads.len() <= 2);
        let nested = map_ordered(&context, 2, vec![1usize, 2, 3], |_, value, parent| {
            map_ordered(
                &Arc::new(parent.clone()),
                2,
                vec![value, value],
                |_, child, _| Ok(child),
            )
        })
        .unwrap();
        assert_eq!(nested, vec![vec![1, 1], vec![2, 2], vec![3, 3]]);
        context.finish().unwrap();
        close_context(context);
    }

    #[test]
    fn concurrent_batches_share_the_same_worker_limit() {
        let context = context(OperationOptions::default());
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let run_batch = {
            let context = Arc::clone(&context);
            let active = Arc::clone(&active);
            let peak = Arc::clone(&peak);
            move || {
                map_ordered(&context, 2, vec![0usize; 12], move |_, _, _| {
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(1));
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(thread::current().id())
                })
                .unwrap()
            }
        };
        let caller = thread::spawn(run_batch.clone());
        let local = run_batch();
        let remote = caller.join().unwrap();
        assert!(peak.load(Ordering::SeqCst) <= 2);
        assert_eq!(active.load(Ordering::SeqCst), 0);
        assert!(
            local
                .into_iter()
                .chain(remote)
                .collect::<HashSet<_>>()
                .len()
                <= 2
        );
        context.finish().unwrap();
        close_context(context);
    }

    #[test]
    fn queued_service_cancellation_does_not_wait_for_an_active_service() {
        let context = context(OperationOptions::default());
        let executor = context.owner().service_executor(1).unwrap();
        assert!(executor.shared.state.lock().unwrap().workers.is_empty());
        let (release, released) = mpsc::channel();
        let (started, running) = mpsc::channel();
        let mut first = executor.start(move || {
            started.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(1)).unwrap();
            Ok(1usize)
        });
        assert!(first
            .wait_timeout(Duration::from_millis(1))
            .unwrap()
            .is_none());
        running.recv_timeout(Duration::from_secs(1)).unwrap();
        let called = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&called);
        let mut second = executor.start(move || {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok(2usize)
        });
        assert!(second
            .wait_timeout(Duration::from_millis(1))
            .unwrap()
            .is_none());
        assert!(second.cancel_queued());
        release.send(()).unwrap();
        assert_eq!(
            first
                .wait_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap()
                .unwrap(),
            1
        );
        context.finish().unwrap();
        close_context(context);
        assert_eq!(called.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn pending_service_notifications_wake_for_any_completed_task() {
        let context = context(OperationOptions::default());
        let executor = context.owner().service_executor(2).unwrap();
        let (release, released) = mpsc::channel();
        let (ready, notifications) = mpsc::channel();
        let mut first = executor.start(move || {
            released.recv_timeout(Duration::from_secs(1)).unwrap();
            Ok(1usize)
        });
        first.notify_when_ready(ready.clone());
        let mut second = executor.start(|| Ok(2usize));
        second.notify_when_ready(ready);
        assert!(first.poll().unwrap().is_none());
        let output = loop {
            if let Some(output) = second.poll().unwrap() {
                break output.unwrap();
            }
            notifications.recv_timeout(Duration::from_secs(1)).unwrap();
        };
        assert_eq!(output, 2);
        assert!(first.poll().unwrap().is_none());
        release.send(()).unwrap();
        assert_eq!(
            first
                .wait_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap()
                .unwrap(),
            1
        );
        context.finish().unwrap();
        close_context(context);
    }

    #[test]
    fn completed_service_cancellation_stays_distinct_from_channel_errors() {
        let context = context(OperationOptions::default());
        let executor = context.owner().service_executor(1).unwrap();
        for kind in [ErrorKind::Cancelled, ErrorKind::CancelUnconfirmed] {
            let mut service = executor.start(move || {
                let error = Error::new(kind, "completed service cancellation");
                Err::<usize, _>(if kind == ErrorKind::CancelUnconfirmed {
                    error.with_cleanup_failure(Error::new(ErrorKind::Timeout, "cleanup failed"))
                } else {
                    error
                })
            });
            let completed = service
                .wait_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap();
            let error = completed.unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(
                error.cleanup_failure().is_some(),
                kind == ErrorKind::CancelUnconfirmed
            );
        }
        let mut disconnected = executor.start(|| Ok(1usize));
        assert!(disconnected.cancel_queued());
        let channel_error = disconnected.wait_timeout(Duration::ZERO).unwrap_err();
        assert_eq!(channel_error.kind(), ErrorKind::Closed);
        let mut rejected = executor.start(|| Ok(1usize));
        executor.stop();
        let submission_error = rejected.wait_timeout(Duration::ZERO).unwrap_err();
        assert_eq!(submission_error.kind(), ErrorKind::Closed);
        context.finish().unwrap();
        close_context(context);
    }

    #[test]
    fn errors_keep_input_order_and_all_started_work_retires() {
        let context = context(OperationOptions::default());
        let active = Arc::new(AtomicUsize::new(0));
        let running = Arc::clone(&active);
        let output = map_ordered(&context, 2, vec![0usize, 1, 2, 3], move |index, _, _| {
            running.fetch_add(1, Ordering::SeqCst);
            running.fetch_sub(1, Ordering::SeqCst);
            if index <= 1 {
                Err(Error::new(ErrorKind::Protocol, format!("item-{index}")))
            } else {
                Ok(index)
            }
        });
        assert_eq!(output.unwrap_err().message(), "item-0");
        assert_eq!(active.load(Ordering::SeqCst), 0);
        close_context(context);
    }

    #[test]
    fn cancellation_stops_submission_and_retires_work() {
        let token = CancellationToken::default();
        let context = context(OperationOptions::default().with_cancellation(token.clone()));
        let result = map_ordered(&context, 2, (0usize..100).collect(), move |_, value, _| {
            token.cancel();
            Ok(value)
        });
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Cancelled);
        close_context(context);
    }

    #[test]
    fn cancellation_keeps_unconfirmed_child_retirement_visible() {
        let token = CancellationToken::default();
        let context = context(OperationOptions::default().with_cancellation(token.clone()));
        let result: Result<Vec<usize>> = map_ordered(&context, 2, vec![0usize], move |_, _, _| {
            token.cancel();
            Err(
                Error::new(ErrorKind::CancelUnconfirmed, "child retirement unconfirmed")
                    .with_cleanup_failure(Error::new(ErrorKind::Timeout, "cleanup failed")),
            )
        });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::CancelUnconfirmed);
        assert!(error.cleanup_failure().is_some());
        close_context(context);
    }

    #[test]
    fn cancelled_batch_releases_queued_work_while_other_workers_stay_busy() {
        struct DroppedInput(mpsc::Sender<()>);

        impl Drop for DroppedInput {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let token = CancellationToken::default();
        let context = context_with_cleanup(
            OperationOptions::default().with_cancellation(token.clone()),
            Duration::from_millis(50),
        );
        let executor = context.owner().service_executor(2).unwrap();
        let blocked = Arc::new((Mutex::new(false), Condvar::new()));
        let (started, running) = mpsc::channel();
        let mut services = Vec::new();
        for value in 0..2 {
            let blocked = Arc::clone(&blocked);
            let started = started.clone();
            let mut service = executor.start(move || {
                started.send(()).unwrap();
                let released = blocked.0.lock().unwrap();
                let (released, _) = blocked
                    .1
                    .wait_timeout_while(released, Duration::from_secs(1), |released| !*released)
                    .unwrap();
                assert!(*released);
                Ok(value)
            });
            assert!(service
                .wait_timeout(Duration::from_millis(1))
                .unwrap()
                .is_none());
            running.recv_timeout(Duration::from_secs(1)).unwrap();
            services.push(service);
        }
        let (dropped, drops) = mpsc::channel();
        let called = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&called);
        let batch_context = Arc::clone(&context);
        let caller = thread::spawn(move || {
            map_ordered(
                &batch_context,
                2,
                vec![DroppedInput(dropped.clone()), DroppedInput(dropped)],
                move |_, _, _| {
                    observed.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
        });
        let state = executor.shared.state.lock().unwrap();
        let (state, _) = executor
            .shared
            .changed
            .wait_timeout_while(state, Duration::from_secs(1), |state| state.jobs.len() != 2)
            .unwrap();
        assert_eq!(state.jobs.len(), 2);
        drop(state);
        token.cancel();
        let result = caller.join().unwrap();
        let queued = executor.shared.state.lock().unwrap().jobs.len();
        let dropped_before_release = drops.try_iter().count();
        let retained_contexts = Arc::strong_count(&context);
        *blocked.0.lock().unwrap() = true;
        blocked.1.notify_all();
        for (value, service) in services.iter_mut().enumerate() {
            assert_eq!(
                service
                    .wait_timeout(Duration::from_secs(1))
                    .unwrap()
                    .unwrap()
                    .unwrap(),
                value
            );
        }
        close_context(context);
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Cancelled);
        assert_eq!(queued, 0);
        assert_eq!(dropped_before_release, 2);
        assert_eq!(retained_contexts, 1);
        assert_eq!(called.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn cleanup_receive_wait_is_capped_by_the_remaining_budget() {
        let token = CancellationToken::default();
        let context = context_with_cleanup(
            OperationOptions::default().with_cancellation(token.clone()),
            Duration::from_millis(1),
        );
        let (release_first, first_released) = mpsc::channel();
        let first_released = Mutex::new(first_released);
        let (release_second, second_released) = mpsc::channel();
        let second_released = Mutex::new(second_released);
        let (started, running) = mpsc::channel();
        let (finished, completed) = mpsc::channel();
        let batch_context = Arc::clone(&context);
        let caller = thread::spawn(move || {
            let result = map_ordered(
                &batch_context,
                2,
                vec![0usize, 1],
                move |index, _, child| {
                    started.send(()).unwrap();
                    if index == 0 {
                        first_released
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(1))
                            .unwrap();
                        Ok(())
                    } else {
                        second_released
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(1))
                            .unwrap();
                        child.check_boundary(TimeoutPhase::Response)
                    }
                },
            );
            finished.send(result).unwrap();
        });
        running.recv_timeout(Duration::from_secs(1)).unwrap();
        running.recv_timeout(Duration::from_secs(1)).unwrap();
        token.cancel();
        release_second.send(()).unwrap();
        let observed = Instant::now();
        while !context.budget.state.lock().unwrap().cleanup_claimed {
            assert!(observed.elapsed() < Duration::from_secs(1));
            thread::yield_now();
        }
        let result = completed.recv_timeout(Duration::from_millis(15));
        release_first.send(()).unwrap();
        caller.join().unwrap();
        close_context(context);
        let error = result.unwrap().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::CancelUnconfirmed);
        assert!(error.cleanup_failure().is_some());
    }

    #[test]
    fn submission_failure_stops_started_siblings_and_preserves_cleanup_errors() {
        for unconfirmed in [false, true] {
            let token = CancellationToken::default();
            let context = context_with_cleanup(
                OperationOptions::default().with_cancellation(token.clone()),
                Duration::from_millis(50),
            );
            let executor = context.owner().service_executor(2).unwrap();
            let failed_executor = Arc::clone(&executor);
            let stopped = Arc::new(AtomicUsize::new(0));
            let observed = Arc::clone(&stopped);
            let called = Arc::new(AtomicUsize::new(0));
            let observed_calls = Arc::clone(&called);
            let (started, running) = mpsc::channel();
            let running = Mutex::new(running);
            let result = map_ordered(
                &context,
                2,
                vec![0usize, 1, 2],
                move |index, value, child| {
                    observed_calls.fetch_add(1, Ordering::SeqCst);
                    if index == 0 {
                        started.send(()).unwrap();
                        let began = Instant::now();
                        loop {
                            if let Err(root) = child.check_boundary(TimeoutPhase::Response) {
                                observed.fetch_add(1, Ordering::SeqCst);
                                return if unconfirmed {
                                    Err(Error::new(
                                        ErrorKind::CancelUnconfirmed,
                                        "sibling retirement failed",
                                    )
                                    .with_source(root)
                                    .with_cleanup_failure(
                                        Error::new(ErrorKind::Timeout, "sibling cleanup expired"),
                                    ))
                                } else {
                                    Err(root)
                                };
                            }
                            if began.elapsed() >= Duration::from_millis(100) {
                                return Ok(value);
                            }
                            thread::yield_now();
                        }
                    } else {
                        assert_eq!(index, 1);
                        running
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(1))
                            .unwrap();
                        failed_executor
                            .shared
                            .state
                            .lock()
                            .unwrap()
                            .submission_failure = Some(
                            Error::new(ErrorKind::Internal, "cannot start service worker")
                                .with_source(std::io::Error::other("injected spawn failure")),
                        );
                        Ok(value)
                    }
                },
            );
            let stopped_before_return = stopped.load(Ordering::SeqCst);
            close_context(context);
            assert!(!token.is_cancelled());
            let error = result.unwrap_err();
            if unconfirmed {
                assert_eq!(error.kind(), ErrorKind::CancelUnconfirmed);
                assert_eq!(
                    error.cleanup_failure().unwrap().message(),
                    "sibling cleanup expired"
                );
            } else {
                assert_eq!(error.kind(), ErrorKind::Internal);
                assert_eq!(error.message(), "cannot start service worker");
            }
            assert_eq!(stopped_before_return, 1);
            assert_eq!(called.load(Ordering::SeqCst), 2);
            let state = executor.shared.state.lock().unwrap();
            assert!(state.jobs.is_empty());
            assert_eq!(state.active, 0);
            assert_eq!(state.live, 0);
            assert!(state.workers.is_empty());
        }
    }

    #[test]
    fn later_unconfirmed_retirement_takes_priority_over_an_earlier_task_error() {
        let context = context(OperationOptions::default());
        let result: Result<Vec<usize>> =
            map_ordered(&context, 2, vec![0usize, 1], |index, _, _| {
                if index == 0 {
                    Err(Error::new(ErrorKind::Protocol, "earlier task failed"))
                } else {
                    Err(
                        Error::new(ErrorKind::CancelUnconfirmed, "later retirement failed")
                            .with_cleanup_failure(Error::new(
                                ErrorKind::Timeout,
                                "cleanup expired",
                            )),
                    )
                }
            });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::CancelUnconfirmed);
        assert_eq!(error.message(), "later retirement failed");
        assert!(error.cleanup_failure().is_some());
        close_context(context);
    }
}
