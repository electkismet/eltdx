use super::config::ExConfig;
use super::control::Control;
use super::session::{poisoned, Session, WorkerSlot};
use super::transport::{WireReply, Work};
use crate::operation::OperationContext;
use crate::session::OwnerTaskGroup;
use crate::{Error, ErrorKind, Result, TimeoutPhase};
use eltdx_runtime::execution::AttemptAuthorization;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct State<T> {
    output: Option<Result<T>>,
    done: bool,
}
struct Job<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    stopped: Arc<AtomicBool>,
    slot: Mutex<Option<WorkerSlot>>,
}
impl<T> std::fmt::Debug for Job<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExtensionJob")
            .finish_non_exhaustive()
    }
}
#[allow(
    clippy::too_many_arguments,
    reason = "Keep the checked operation context, query and source provenance explicit."
)]
pub(crate) fn execute<T: Send + 'static>(
    session: Arc<Session>,
    config: ExConfig,
    work: Work,
    maximum_attempts: u32,
    authorization: Arc<dyn AttemptAuthorization>,
    context: &OperationContext,
    slot: WorkerSlot,
    decode: impl FnOnce(WireReply) -> Result<T> + Send + 'static,
) -> Result<T> {
    let owner_stopped = Arc::clone(&session.stopped);
    run_with_runtime(owner_stopped, context, slot, move |control, runtime| {
        control.check(TimeoutPhase::Startup)?;
        if runtime.is_none() {
            *runtime = Some(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| {
                        Error::new(ErrorKind::Internal, "cannot start extension runtime")
                            .with_source(error)
                    })?,
            );
        }
        let runtime = runtime.as_ref().ok_or_else(poisoned)?;
        let exchange = runtime.block_on(super::transport::execute(
            &session,
            &config,
            &work,
            maximum_attempts,
            &authorization,
            &control,
        ));
        let (reply, connection) = exchange?;
        let value = decode(reply)?;
        control.check(TimeoutPhase::Decode)?;
        session.publish(connection, &control.stopped)?;
        Ok(value)
    })
}

pub(crate) fn run<T: Send + 'static>(
    owner_stopped: Arc<AtomicBool>,
    context: &OperationContext,
    slot: WorkerSlot,
    action: impl FnOnce(Control) -> Result<T> + Send + 'static,
) -> Result<T> {
    run_with_runtime(owner_stopped, context, slot, move |control, _runtime| {
        action(control)
    })
}

fn run_with_runtime<T: Send + 'static>(
    owner_stopped: Arc<AtomicBool>,
    context: &OperationContext,
    slot: WorkerSlot,
    action: impl FnOnce(Control, &mut Option<tokio::runtime::Runtime>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let deadline = context.sponsor().deadline().ok_or_else(|| {
        Error::new(
            ErrorKind::Internal,
            "EX public worker needs an absolute deadline",
        )
    })?;
    let worker = Arc::clone(&slot.worker);
    let job = Arc::new(Job {
        state: Mutex::new(State {
            output: None,
            done: false,
        }),
        changed: Condvar::new(),
        stopped: Arc::new(AtomicBool::new(false)),
        slot: Mutex::new(Some(slot)),
    });
    let registered: Arc<dyn OwnerTaskGroup> = job.clone();
    context
        .owner()
        .register_task_group(Arc::clone(&registered))?;
    let control = Control {
        sponsor: context.sponsor(),
        stopped: Arc::clone(&job.stopped),
        owner_stopped,
        deadline,
    };
    let task = Arc::clone(&job);
    let submitted = worker.submit(Box::new(move |runtime| {
        let output =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| action(control, runtime)));
        let output = match output {
            Ok(output) => output,
            Err(_) => {
                runtime.take();
                Err(Error::new(ErrorKind::Internal, "extension worker panicked"))
            }
        };
        if let Some(active) = runtime.as_ref() {
            active.block_on(async {
                tokio::task::yield_now().await;
                tokio::task::yield_now().await;
            });
            if active.metrics().num_alive_tasks() != 0 {
                runtime.take();
            }
        }
        let mut state = task
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.output = Some(output);
        state.done = true;
        task.changed.notify_all();
    }));
    if let Err(error) = submitted {
        job.state.lock().map_err(|_| poisoned())?.done = true;
        context.owner().unregister_task_group(&registered);
        return Err(error);
    }
    let guard = StopOnDrop(Arc::clone(&job));
    let result = loop {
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
                        "extension cancellation could not confirm retirement",
                    )
                    .with_source(root)
                    .with_cleanup_failure(cleanup))
                }
            }
        }
        let mut state = job.state.lock().map_err(|_| poisoned())?;
        if state.done {
            let output = state.output.take().ok_or_else(poisoned)?;
            drop(state);
            if let Err(cleanup) = job.close_until(Instant::now()) {
                let root = match output {
                    Err(root) => root,
                    Ok(_) => cleanup.clone(),
                };
                return Err(Error::new(
                    ErrorKind::CancelUnconfirmed,
                    "extension completed job release unconfirmed",
                )
                .with_source(root)
                .with_cleanup_failure(cleanup));
            }
            context.owner().unregister_task_group(&registered);
            break output;
        }
        state = job
            .changed
            .wait_timeout(state, Duration::from_millis(10))
            .map_err(|_| poisoned())?
            .0;
        drop(state);
    };
    drop(guard);
    result
}
struct StopOnDrop<T: Send + 'static>(Arc<Job<T>>);
impl<T: Send + 'static> Drop for StopOnDrop<T> {
    fn drop(&mut self) {
        self.0.stop();
    }
}
impl<T: Send + 'static> OwnerTaskGroup for Job<T> {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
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
                        "extension worker retirement deadline elapsed",
                    ));
                }
                state = self
                    .changed
                    .wait_timeout(state, remaining.min(Duration::from_millis(2)))
                    .map_err(|_| poisoned())?
                    .0;
            }
        }
        self.slot.lock().map_err(|_| poisoned())?.take();
        Ok(())
    }
    fn completed(&self) -> bool {
        self.state.lock().map(|state| state.done).unwrap_or(false)
    }
}

type Task = Box<dyn FnOnce(&mut Option<tokio::runtime::Runtime>) + Send>;

#[derive(Default)]
struct WorkerState {
    handle: Option<JoinHandle<()>>,
    pending: Option<Task>,
}
#[derive(Default)]
pub(crate) struct Worker {
    state: Mutex<WorkerState>,
    changed: Condvar,
    stopped: AtomicBool,
    thread: OnceLock<thread::Thread>,
}
impl std::fmt::Debug for Worker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExtensionWorker")
            .finish_non_exhaustive()
    }
}
impl Worker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    fn submit(self: &Arc<Self>, task: Task) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| poisoned())?;
        if self.stopped.load(Ordering::Acquire) {
            return Err(Error::new(ErrorKind::Closed, "extension worker is closed"));
        }
        if state.pending.is_some() {
            return Err(Error::new(
                ErrorKind::Internal,
                "extension worker queue is full",
            ));
        }
        state.pending = Some(task);
        if state.handle.is_none() {
            let worker = Arc::clone(self);
            match thread::Builder::new()
                .name("eltdx-extension-worker".to_owned())
                .spawn(move || worker.run())
            {
                Ok(handle) => state.handle = Some(handle),
                Err(error) => {
                    state.pending.take();
                    return Err(
                        Error::new(ErrorKind::Internal, "cannot spawn extension worker")
                            .with_source(error),
                    );
                }
            }
        }
        if let Some(worker) = self.thread.get() {
            worker.unpark();
        }
        Ok(())
    }
    fn run(&self) {
        let _ = self.thread.set(thread::current());
        let mut runtime = None;
        loop {
            let task = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                state.pending.take()
            };
            let Some(task) = task else {
                if self.stopped.load(Ordering::Acquire) {
                    break;
                }
                thread::park();
                continue;
            };
            task(&mut runtime);
            self.changed.notify_all();
        }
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
                        "extension worker did not stop before cleanup deadline",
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
                .map_err(|_| Error::new(ErrorKind::Internal, "extension worker join failed"))?;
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::config::ConfigDraft;
    use crate::session::SessionOwner;
    use crate::OperationOptions;

    #[test]
    fn stop_signals_without_waiting_for_worker_state() {
        let worker = Worker::new();
        let state = worker.state.lock().expect("worker state");
        worker.stop();
        assert!(worker.stopped.load(Ordering::Acquire));
        drop(state);
        worker
            .close_until(Instant::now())
            .expect("lazy worker closes");
    }

    #[test]
    fn registered_jobs_reuse_runtime_and_recover_after_panic_before_close() {
        let owner = Arc::new(SessionOwner::new(
            Duration::from_secs(1),
            Duration::from_secs(1),
        ));
        let config = ConfigDraft::default().validate().expect("configuration");
        let session = Session::new(Vec::new());
        let mut observations = Vec::new();
        for step in 0..4 {
            let context = OperationContext::rust_public(
                Instant::now(),
                "reuse",
                Arc::clone(&owner),
                &config,
                &OperationOptions::default(),
            )
            .expect("operation");
            let lease = session.lease(&context).expect("complete exchange lease");
            let output = run_with_runtime(
                Arc::clone(&session.stopped),
                &context,
                lease.worker_slot(),
                move |_control, runtime| {
                    assert_ne!(step, 2, "synthetic worker panic");
                    let reused = runtime.is_some();
                    if runtime.is_none() {
                        *runtime = Some(
                            tokio::runtime::Builder::new_current_thread()
                                .enable_all()
                                .build()
                                .expect("runtime"),
                        );
                    }
                    Ok((thread::current().id(), reused))
                },
            );
            if step == 2 {
                assert_eq!(output.unwrap_err().kind(), ErrorKind::Internal);
            } else {
                observations.push(output.expect("worker completed"));
            }
            lease.accept();
            context.finish().expect("operation finished");
        }
        assert!(!observations[0].1);
        assert!(observations[1].1);
        assert!(!observations[2].1);
        assert!(observations
            .iter()
            .all(|observation| observation.0 == observations[0].0));
        owner.close().expect("owner joins reusable worker");
        owner.close().expect("close remains idempotent");
    }
}
