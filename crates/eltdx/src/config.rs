use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::time::Duration;

use crate::error::{Error, ErrorKind, Result};
use eltdx_runtime::engine::{EngineConfig, EngineConfigOptions};

#[derive(Clone, Debug)]
pub struct ClientConfig {
    pub(crate) clock: crate::types::time::ClockHandle,
    pool: EngineConfig,
    pool_options: PoolOptions,
    pub(crate) request_timeout: Duration,
    pub(crate) close_timeout: Duration,
    pub(crate) cleanup_timeout: Duration,
    pub(crate) heartbeat_interval: Option<Duration>,
    pub(crate) endpoints: Option<Vec<SocketAddr>>,
    pub(crate) auction_endpoints: Option<Vec<SocketAddr>>,
    pub(crate) money_flow_endpoints: Option<Vec<SocketAddr>>,
    pub(crate) connection_limit: eltdx_runtime::engine::ConnectionLimit,
    pub(crate) wire_attempt_limit: NonZeroU32,
    pub(crate) extra_attempt_budget: usize,
}

impl ClientConfig {
    pub fn clock(&self) -> &dyn crate::types::Clock {
        self.clock.0.as_ref()
    }
    pub fn pool_size(&self) -> usize {
        self.pool.pool_size()
    }

    pub fn server_count(&self) -> usize {
        self.pool.server_count()
    }

    pub fn connections_per_server(&self) -> usize {
        self.pool_size().div_ceil(self.server_count())
    }

    pub fn runtime_workers(&self) -> usize {
        self.pool.runtime_workers()
    }

    pub fn max_connections_per_host(&self) -> usize {
        self.pool.max_connections_per_host()
    }

    pub fn connect_concurrency(&self) -> usize {
        self.pool.connect_concurrency()
    }

    pub fn connect_concurrency_per_host(&self) -> usize {
        self.pool.connect_concurrency_per_host()
    }

    pub fn request_timeout(&self) -> Duration {
        self.request_timeout
    }

    pub fn close_timeout(&self) -> Duration {
        self.close_timeout
    }

    pub fn cleanup_timeout(&self) -> Duration {
        self.cleanup_timeout
    }

    pub fn heartbeat_interval(&self) -> Option<Duration> {
        self.heartbeat_interval
    }

    pub fn endpoints(&self) -> Option<&[SocketAddr]> {
        self.endpoints.as_deref()
    }

    pub fn auction_endpoints(&self) -> Option<&[SocketAddr]> {
        self.auction_endpoints.as_deref()
    }
    pub fn money_flow_endpoints(&self) -> Option<&[SocketAddr]> {
        self.money_flow_endpoints.as_deref()
    }
    pub fn max_connections(&self) -> usize {
        self.connection_limit.maximum()
    }

    pub fn wire_attempt_limit(&self) -> NonZeroU32 {
        self.wire_attempt_limit
    }

    pub fn extra_attempt_budget(&self) -> usize {
        self.extra_attempt_budget
    }

    pub(crate) fn engine_config(&self, hosts: Vec<String>) -> Result<EngineConfig> {
        self.pool_options.engine_config(
            hosts,
            self.pool_size(),
            self.request_timeout,
            self.heartbeat_interval,
        )
    }

    pub(crate) fn endpoint_config(&self, endpoint: String, probe: bool) -> Result<EngineConfig> {
        let capacity = if probe {
            1
        } else {
            self.pool_size().min(self.max_connections_per_host())
        };
        PoolOptions {
            server_count: 1,
            runtime_workers: Some(self.runtime_workers().min(capacity)),
            max_connections_per_host: Some(self.max_connections_per_host()),
            connect_concurrency: Some(self.connect_concurrency().min(capacity)),
            connect_concurrency_per_host: Some(self.connect_concurrency_per_host().min(capacity)),
        }
        .engine_config(
            vec![endpoint],
            capacity,
            self.request_timeout,
            self.heartbeat_interval,
        )
    }
}

#[derive(Clone, Debug)]
struct PoolOptions {
    server_count: usize,
    runtime_workers: Option<usize>,
    max_connections_per_host: Option<usize>,
    connect_concurrency: Option<usize>,
    connect_concurrency_per_host: Option<usize>,
}

impl PoolOptions {
    fn engine_config(
        &self,
        mut hosts: Vec<String>,
        pool_size: usize,
        timeout: Duration,
        heartbeat: Option<Duration>,
    ) -> Result<EngineConfig> {
        let mut seen = BTreeSet::new();
        hosts.retain(|host| seen.insert(host.clone()));
        let server_count = self.server_count.min(hosts.len()).min(pool_size);
        EngineConfig::new(
            hosts,
            timeout.as_secs_f64(),
            EngineConfigOptions {
                pool_size,
                server_count,
                runtime_workers: self.runtime_workers,
                max_connections_per_host: self.max_connections_per_host,
                connect_concurrency: self.connect_concurrency,
                connect_concurrency_per_host: self.connect_concurrency_per_host,
                global_raw_bytes: None,
                global_decoded_bytes: None,
                heartbeat_interval: heartbeat.map(|value| value.as_secs_f64()),
                max_pending_requests: 256,
                push_queue_size: 1_024,
                push_queue_bytes: 64 * 1024 * 1024,
            },
        )
        .map_err(Error::from_runtime)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConfigDraft {
    pub(crate) clock: crate::types::time::ClockHandle,
    pub(crate) pool_size: Option<usize>,
    pub(crate) server_count: usize,
    pub(crate) connections_per_server: Option<usize>,
    pub(crate) runtime_workers: Option<usize>,
    pub(crate) max_connections_per_host: Option<usize>,
    pub(crate) connect_concurrency: Option<usize>,
    pub(crate) connect_concurrency_per_host: Option<usize>,
    pub(crate) request_timeout: Duration,
    pub(crate) close_timeout: Duration,
    pub(crate) cleanup_timeout: Duration,
    pub(crate) heartbeat_interval: Option<Duration>,
    pub(crate) endpoints: Option<Vec<SocketAddr>>,
    pub(crate) auction_endpoints: Option<Vec<SocketAddr>>,
    pub(crate) money_flow_endpoints: Option<Vec<SocketAddr>>,
    pub(crate) max_connections: Option<usize>,
    pub(crate) wire_attempt_limit: NonZeroU32,
    pub(crate) extra_attempt_budget: usize,
}

impl Default for ConfigDraft {
    fn default() -> Self {
        Self {
            clock: crate::types::time::ClockHandle::default(),
            pool_size: None,
            server_count: 1,
            connections_per_server: None,
            runtime_workers: None,
            max_connections_per_host: None,
            connect_concurrency: None,
            connect_concurrency_per_host: None,
            request_timeout: Duration::from_secs(8),
            close_timeout: Duration::from_secs(1),
            cleanup_timeout: Duration::from_secs(1),
            heartbeat_interval: Some(Duration::from_secs(30)),
            endpoints: None,
            auction_endpoints: None,
            money_flow_endpoints: None,
            max_connections: None,
            wire_attempt_limit: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
            extra_attempt_budget: 32,
        }
    }
}

impl ConfigDraft {
    pub(crate) fn validate(mut self) -> Result<ClientConfig> {
        if self.server_count == 0 {
            return Err(invalid("server_count", "must be greater than zero"));
        }
        for (name, value) in [
            ("pool_size", self.pool_size),
            ("connections_per_server", self.connections_per_server),
        ] {
            if value == Some(0) {
                return Err(invalid(name, "must be greater than zero"));
            }
        }
        for (name, duration) in [
            ("request_timeout", self.request_timeout),
            ("close_timeout", self.close_timeout),
            ("cleanup_timeout", self.cleanup_timeout),
        ] {
            if duration.is_zero() {
                return Err(invalid(name, "must be greater than zero"));
            }
        }
        if self
            .heartbeat_interval
            .is_some_and(|interval| interval.is_zero())
        {
            return Err(invalid(
                "heartbeat_interval",
                "must be greater than zero when enabled",
            ));
        }
        for (name, endpoints) in [
            ("endpoints", &mut self.endpoints),
            ("auction_endpoints", &mut self.auction_endpoints),
            ("money_flow_endpoints", &mut self.money_flow_endpoints),
        ] {
            if let Some(endpoints) = endpoints {
                if endpoints.is_empty() {
                    return Err(invalid(name, "must contain at least one socket address"));
                }
                if endpoints.iter().any(|endpoint| endpoint.port() == 0) {
                    return Err(invalid(name, "socket ports must be greater than zero"));
                }
                let mut seen = BTreeSet::new();
                endpoints.retain(|endpoint| seen.insert(*endpoint));
            }
        }
        let hosts = self
            .endpoints
            .as_ref()
            .map(|endpoints| {
                endpoints
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| {
                crate::hosts::DEFAULT_7709_HOSTS
                    .iter()
                    .map(|host| (*host).to_owned())
                    .collect()
            });
        let active_servers = self
            .server_count
            .min(hosts.len())
            .min(self.pool_size.unwrap_or(usize::MAX));
        let pool_size = match self.pool_size {
            Some(total) => {
                if let Some(per_server) = self.connections_per_server {
                    let expected = active_servers.checked_mul(per_server).ok_or_else(|| {
                        invalid("connections_per_server", "total connection count overflows")
                    })?;
                    if total != expected {
                        return Err(invalid(
                            "pool_size",
                            "must equal the selected server count times connections_per_server",
                        ));
                    }
                }
                total
            }
            None => active_servers
                .checked_mul(self.connections_per_server.unwrap_or(1))
                .ok_or_else(|| {
                    invalid("connections_per_server", "total connection count overflows")
                })?,
        };
        let pool_options = PoolOptions {
            server_count: self.server_count,
            runtime_workers: self.runtime_workers,
            max_connections_per_host: self.max_connections_per_host,
            connect_concurrency: self.connect_concurrency,
            connect_concurrency_per_host: self.connect_concurrency_per_host,
        };
        let pool = pool_options.engine_config(
            hosts,
            pool_size,
            self.request_timeout,
            self.heartbeat_interval,
        )?;
        let maximum = match self.max_connections {
            Some(maximum) => maximum,
            None => pool_size
                .checked_mul(4)
                .ok_or_else(|| invalid("pool_size", "default total connection bound overflows"))?,
        };
        if maximum < pool_size {
            return Err(invalid(
                "max_connections",
                "must hold at least one configured pool",
            ));
        }
        let connection_limit =
            eltdx_runtime::engine::ConnectionLimit::new(maximum).map_err(Error::from_runtime)?;

        let config = ClientConfig {
            clock: self.clock,
            pool,
            pool_options,
            request_timeout: self.request_timeout,
            close_timeout: self.close_timeout,
            cleanup_timeout: self.cleanup_timeout,
            heartbeat_interval: self.heartbeat_interval,
            endpoints: self.endpoints,
            auction_endpoints: self.auction_endpoints,
            money_flow_endpoints: self.money_flow_endpoints,
            connection_limit,
            wire_attempt_limit: self.wire_attempt_limit,
            extra_attempt_budget: self.extra_attempt_budget,
        };
        for hosts in [
            crate::hq::domains::auction_hosts(&config),
            crate::hq::domains::money_flow_hosts(&config),
        ] {
            config.engine_config(hosts)?;
        }
        Ok(config)
    }
}

fn invalid(field: &str, message: &str) -> Error {
    Error::new(ErrorKind::InvalidArgument, message).with_context("field", field)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoints(count: usize) -> Vec<SocketAddr> {
        (0..count)
            .map(|index| SocketAddr::from(([127, 0, 0, 1], 7709 + index as u16)))
            .collect()
    }

    #[test]
    fn domain_pools_keep_capacity_and_resolve_their_own_candidates() -> Result<()> {
        let config = ConfigDraft {
            server_count: 3,
            connections_per_server: Some(3),
            endpoints: Some(endpoints(3)),
            ..ConfigDraft::default()
        }
        .validate()?;
        for (candidates, servers, per_host) in [(1, 1, 9), (2, 2, 5), (3, 3, 3)] {
            let pool = config.engine_config(
                endpoints(candidates)
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            )?;
            assert_eq!(pool.pool_size(), 9);
            assert_eq!(pool.server_count(), servers);
            assert_eq!(pool.max_connections_per_host(), per_host);
        }
        Ok(())
    }

    #[test]
    fn fixed_source_and_probe_pools_clamp_workers_and_connections() -> Result<()> {
        let config = ConfigDraft {
            server_count: 3,
            connections_per_server: Some(3),
            endpoints: Some(endpoints(3)),
            runtime_workers: Some(6),
            connect_concurrency: Some(6),
            connect_concurrency_per_host: Some(3),
            ..ConfigDraft::default()
        }
        .validate()?;
        for (probe, expected) in [(false, 3), (true, 1)] {
            let pool = config.endpoint_config(endpoints(1)[0].to_string(), probe)?;
            assert_eq!(pool.endpoints().len(), 1);
            assert_eq!(pool.server_count(), 1);
            assert_eq!(pool.pool_size(), expected);
            assert_eq!(pool.runtime_workers(), expected);
            assert_eq!(pool.connect_concurrency(), expected);
            assert_eq!(pool.connect_concurrency_per_host(), expected);
            assert_eq!(pool.max_connections_per_host(), 3);
        }
        Ok(())
    }

    #[test]
    fn explicit_host_limits_are_validated_for_dedicated_catalogs() {
        for auction in [false, true] {
            let mut draft = ConfigDraft {
                server_count: 3,
                connections_per_server: Some(3),
                endpoints: Some(endpoints(3)),
                max_connections_per_host: Some(3),
                ..ConfigDraft::default()
            };
            if auction {
                draft.auction_endpoints = Some(endpoints(1));
            } else {
                draft.money_flow_endpoints = Some(endpoints(1));
            }
            assert!(
                matches!(draft.validate(), Err(error) if error.kind() == ErrorKind::InvalidArgument)
            );
        }
    }
}
