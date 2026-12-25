//! Lazy domain pools share owner policy, but never their wire connections.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use crate::config::ClientConfig;
use crate::error::{Error, ErrorKind, Result, TimeoutPhase};
use crate::hq::executor::HqExecutor;
use crate::operation::OperationContext;
use eltdx_runtime::engine::Engine;

#[derive(Debug, Default)]
pub(crate) struct DomainPools {
    auction: Mutex<Option<Engine>>,
    money_flow: Mutex<Option<Engine>>,
    money_flow_probes: Mutex<HashMap<String, Arc<ProbeEngine>>>,
}

impl DomainPools {
    pub(crate) fn auction(&self, config: &ClientConfig) -> Result<Engine> {
        lazy_engine(&self.auction, config, auction_hosts(config))
    }
    pub(crate) fn money_flow(&self, config: &ClientConfig) -> Result<Engine> {
        lazy_engine(&self.money_flow, config, money_flow_hosts(config))
    }
    pub(crate) fn money_probe(
        &self,
        executor: &HqExecutor,
        context: &OperationContext,
        base: &Engine,
        config: &ClientConfig,
        endpoint: &str,
    ) -> Result<ProbeLease> {
        context.check_boundary(TimeoutPhase::Queue)?;
        if !money_flow_hosts(config).iter().any(|host| host == endpoint) {
            return Err(Error::new(
                ErrorKind::InvalidArgument,
                "money-flow probe endpoint is outside its catalog",
            ));
        }
        let probe = {
            let mut probes = self.money_flow_probes.lock().map_err(|_| poisoned())?;
            match probes.get(endpoint) {
                Some(probe) => Arc::clone(probe),
                None => {
                    probes.try_reserve(1).map_err(|error| {
                        Error::new(
                            ErrorKind::LimitExceeded,
                            "unable to reserve money-flow probe engines",
                        )
                        .with_source(error)
                    })?;
                    let engine = executor.owner().endpoint_engine(base, endpoint, || {
                        crate::client::engine_for_endpoint(config, endpoint.to_owned(), true)
                    })?;
                    let probe = Arc::new(ProbeEngine {
                        engine,
                        state: Mutex::new(ProbeLifecycle::Idle),
                        changed: Condvar::new(),
                    });
                    probes.insert(endpoint.to_owned(), Arc::clone(&probe));
                    probe
                }
            }
        };
        probe.acquire(context)
    }
}

#[derive(Debug)]
enum ProbeLifecycle {
    Idle,
    Leased,
    Failed(Error),
}

#[derive(Debug)]
struct ProbeEngine {
    engine: Engine,
    state: Mutex<ProbeLifecycle>,
    changed: Condvar,
}

impl ProbeEngine {
    fn acquire(self: &Arc<Self>, context: &OperationContext) -> Result<ProbeLease> {
        loop {
            context.check_boundary(TimeoutPhase::Queue)?;
            let mut state = self.state.lock().map_err(|_| poisoned())?;
            match &*state {
                ProbeLifecycle::Idle => {
                    *state = ProbeLifecycle::Leased;
                    return Ok(ProbeLease {
                        probe: Arc::clone(self),
                        active: true,
                    });
                }
                ProbeLifecycle::Failed(error) => return Err(error.clone()),
                ProbeLifecycle::Leased => {
                    let _guard = self
                        .changed
                        .wait_timeout(state, eltdx_runtime::engine::SIGNAL_POLL_INTERVAL)
                        .map_err(|_| poisoned())?;
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct ProbeLease {
    probe: Arc<ProbeEngine>,
    active: bool,
}

impl ProbeLease {
    pub(crate) fn engine(&self) -> &Engine {
        &self.probe.engine
    }

    fn release(&mut self, failure: Option<Error>) -> Result<()> {
        let mut state = self.probe.state.lock().map_err(|_| poisoned())?;
        *state = failure.map_or(ProbeLifecycle::Idle, ProbeLifecycle::Failed);
        self.active = false;
        self.probe.changed.notify_all();
        Ok(())
    }
}

impl Drop for ProbeLease {
    fn drop(&mut self) {
        if self.active {
            let _ = self.release(Some(Error::new(
                ErrorKind::CancelUnconfirmed,
                "money-flow probe lease retirement was not confirmed",
            )));
        }
    }
}

fn lazy_engine(
    slot: &Mutex<Option<Engine>>,
    config: &ClientConfig,
    hosts: Vec<String>,
) -> Result<Engine> {
    let mut slot = slot.lock().map_err(|_| poisoned())?;
    if let Some(engine) = slot.as_ref() {
        return Ok(engine.clone());
    }
    // Engine::new constructs memory only; runtime starts after normal owner registration.
    let engine = crate::client::engine_with_hosts(config, hosts)?;
    *slot = Some(engine.clone());
    Ok(engine)
}

pub(crate) fn auction_hosts(config: &ClientConfig) -> Vec<String> {
    config
        .auction_endpoints()
        .map(|values| values.iter().map(ToString::to_string).collect())
        .unwrap_or_else(default_hosts)
}
pub(crate) fn money_flow_hosts(config: &ClientConfig) -> Vec<String> {
    config
        .money_flow_endpoints()
        .map(|values| values.iter().map(ToString::to_string).collect())
        .unwrap_or_else(default_hosts)
}
fn default_hosts() -> Vec<String> {
    crate::hosts::DEDICATED_7709_HOSTS
        .iter()
        .map(|value| (*value).to_owned())
        .collect()
}
fn poisoned() -> Error {
    Error::new(ErrorKind::Internal, "domain pool state is poisoned")
}

pub(crate) fn retire_probe<T>(
    executor: &HqExecutor,
    context: &OperationContext,
    config: &ClientConfig,
    mut probe: ProbeLease,
    result: Result<T>,
) -> Result<T> {
    let mut confirmed = false;
    let result = close_probe(
        executor,
        context,
        config,
        probe.engine(),
        result,
        &mut confirmed,
    );
    let failure = if confirmed {
        None
    } else {
        Some(result.as_ref().err().cloned().unwrap_or_else(|| {
            Error::new(
                ErrorKind::CancelUnconfirmed,
                "money-flow probe retirement was not confirmed",
            )
        }))
    };
    if let Err(cleanup) = probe.release(failure) {
        return Err(retirement_failure(result.as_ref().err().cloned(), cleanup));
    }
    result
}

fn close_probe<Value>(
    executor: &HqExecutor,
    context: &OperationContext,
    config: &ClientConfig,
    engine: &Engine,
    result: Result<Value>,
    confirmed: &mut bool,
) -> Result<Value> {
    // Recoverable source errors retire under the original operation deadline.
    let mut root = context.check_boundary(TimeoutPhase::Close).err();
    let deadline = if root.is_some() {
        context.ensure_cleanup_budget()?;
        Instant::now()
            .checked_add(context.cleanup_remaining()?)
            .ok_or_else(|| Error::new(ErrorKind::Internal, "probe retirement deadline overflows"))?
    } else {
        match context.sponsor().deadline() {
            Some(deadline) => deadline,
            None => Instant::now()
                .checked_add(config.close_timeout())
                .ok_or_else(|| {
                    Error::new(ErrorKind::Internal, "probe retirement deadline overflows")
                })?,
        }
    };
    let deadline = executor
        .owner()
        .shutdown_deadline()?
        .map_or(deadline, |owner| owner.min(deadline));
    let mut pending = match engine.begin_close_until(deadline) {
        Ok(pending) => pending,
        Err(error) => {
            return Err(retirement_failure(
                root.or_else(|| result.as_ref().err().cloned()),
                Error::from_runtime(error),
            ))
        }
    };
    loop {
        if root.is_none() {
            root = context.check_boundary(TimeoutPhase::Close).err();
        }
        if root.is_some() {
            context.ensure_cleanup_budget()?;
        }
        let wait = if root.is_some() {
            context
                .cleanup_remaining()?
                .min(eltdx_runtime::engine::SIGNAL_POLL_INTERVAL)
        } else {
            eltdx_runtime::engine::SIGNAL_POLL_INTERVAL
        };
        match pending.wait_timeout(wait) {
            Ok(eltdx_runtime::engine::PendingPoll::Ready(())) => {
                *confirmed = true;
                return match root {
                    Some(error) => Err(error),
                    None => result,
                };
            }
            Err(error) => {
                let cleanup = Error::from_runtime(error);
                return Err(retirement_failure(
                    root.or_else(|| result.as_ref().err().cloned()),
                    cleanup,
                ));
            }
            Ok(eltdx_runtime::engine::PendingPoll::Pending)
                if root.is_some() && context.cleanup_remaining()?.is_zero() =>
            {
                return Err(Error::new(
                    ErrorKind::CancelUnconfirmed,
                    "money-flow probe retirement was not confirmed",
                )
                .with_source(
                    root.take().ok_or_else(|| {
                        Error::new(ErrorKind::Internal, "probe stop cause missing")
                    })?,
                )
                .with_cleanup_failure(Error::new(
                    ErrorKind::Timeout,
                    "probe cleanup deadline elapsed",
                )));
            }
            Ok(eltdx_runtime::engine::PendingPoll::Pending) => {}
        }
    }
}

fn retirement_failure(root: Option<Error>, cleanup: Error) -> Error {
    match root {
        Some(error) => Error::new(
            ErrorKind::CancelUnconfirmed,
            "money-flow probe retirement failed",
        )
        .with_source(error)
        .with_cleanup_failure(cleanup),
        None => cleanup,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::operation::{CancellationToken, OperationOptions};
    use crate::session::SessionOwner;
    use std::net::SocketAddr;
    use std::sync::mpsc;
    use std::time::Duration;

    fn setup() -> Result<(HqExecutor, ClientConfig)> {
        let config = crate::config::ConfigDraft {
            money_flow_endpoints: Some(vec![
                SocketAddr::from(([127, 0, 0, 1], 1)),
                SocketAddr::from(([127, 0, 0, 1], 2)),
            ]),
            heartbeat_interval: None,
            ..Default::default()
        }
        .validate()?;
        let owner = Arc::new(SessionOwner::new(
            config.close_timeout(),
            config.cleanup_timeout(),
        ));
        Ok((HqExecutor::new(owner), config))
    }

    #[test]
    fn probe_leases_are_endpoint_scoped_and_reuse_requires_retirement() -> Result<()> {
        let (executor, config) = setup()?;
        let context = Arc::new(executor.begin_context(
            "probe_lease_test",
            &config,
            &OperationOptions::default(),
        )?);
        let pools = Arc::new(DomainPools::default());
        let base = pools.money_flow(&config)?;
        let endpoints = money_flow_hosts(&config);
        let first = pools.money_probe(&executor, &context, &base, &config, &endpoints[0])?;
        let engine = first.engine().clone();
        let other = pools.money_probe(&executor, &context, &base, &config, &endpoints[1])?;
        retire_probe(&executor, &context, &config, other, Ok(()))?;
        let (entered, starting) = mpsc::channel();
        let (acquired, received) = mpsc::channel();
        let waiting_pools = Arc::clone(&pools);
        let waiting_context = Arc::clone(&context);
        let waiting_executor = executor.clone();
        let waiting_config = config.clone();
        let worker = std::thread::spawn(move || {
            entered.send(()).unwrap();
            let probe = waiting_pools.money_probe(
                &waiting_executor,
                &waiting_context,
                &base,
                &waiting_config,
                &endpoints[0],
            )?;
            acquired.send(()).unwrap();
            Ok::<_, Error>(probe)
        });
        starting.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(received.recv_timeout(Duration::from_millis(20)).is_err());
        retire_probe(&executor, &context, &config, first, Ok(()))?;
        let next = worker.join().unwrap()?;
        assert!(next.engine().same_owner(&engine));
        retire_probe(&executor, &context, &config, next, Ok(()))?;
        context.finish()?;
        drop(context);
        executor.close()
    }

    #[test]
    fn unretired_probe_lease_rejects_later_reuse() -> Result<()> {
        let (executor, config) = setup()?;
        let context = executor.begin_context(
            "unretired_probe_test",
            &config,
            &OperationOptions::default(),
        )?;
        let pools = DomainPools::default();
        let base = pools.money_flow(&config)?;
        let endpoint = &money_flow_hosts(&config)[0];
        let lease = pools.money_probe(&executor, &context, &base, &config, endpoint)?;
        drop(lease);
        assert_eq!(
            pools
                .money_probe(&executor, &context, &base, &config, endpoint)
                .unwrap_err()
                .kind(),
            ErrorKind::CancelUnconfirmed
        );
        drop(context);
        executor.close()
    }

    #[test]
    fn confirmed_probe_retirement_preserves_cancellation_and_allows_reuse() -> Result<()> {
        let (executor, config) = setup()?;
        let token = CancellationToken::default();
        let context = executor.begin_context(
            "cancelled_probe_test",
            &config,
            &OperationOptions::default().with_cancellation(token.clone()),
        )?;
        let pools = DomainPools::default();
        let base = pools.money_flow(&config)?;
        let endpoint = &money_flow_hosts(&config)[0];
        let lease = pools.money_probe(&executor, &context, &base, &config, endpoint)?;
        token.cancel();
        assert_eq!(
            retire_probe(&executor, &context, &config, lease, Ok(()))
                .unwrap_err()
                .kind(),
            ErrorKind::Cancelled
        );
        let next_context =
            executor.begin_context("next_probe_test", &config, &OperationOptions::default())?;
        let next = pools.money_probe(&executor, &next_context, &base, &config, endpoint)?;
        retire_probe(&executor, &next_context, &config, next, Ok(()))?;
        next_context.finish()?;
        drop(next_context);
        drop(context);
        executor.close()
    }
}
