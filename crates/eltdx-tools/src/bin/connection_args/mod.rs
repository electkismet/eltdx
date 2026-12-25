use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use eltdx::ClientBuilder;

#[derive(Clone, Debug, clap::Args)]
pub(crate) struct ConnectionArgs {
    #[arg(
        long,
        help = "Total connections per SDK pool, with no fixed preset limit"
    )]
    pub(crate) pool_size: Option<usize>,
    #[arg(
        long,
        default_value_t = 1,
        help = "Number of upstream servers selected from the candidates"
    )]
    pub(crate) server_count: usize,
    #[arg(
        long,
        help = "Connections per selected server, used to derive the total pool size"
    )]
    pub(crate) connections_per_server: Option<usize>,
    #[arg(
        long,
        help = "Network runtime workers, defaults to available CPUs bounded by pool size"
    )]
    pub(crate) runtime_workers: Option<usize>,
    #[arg(
        long,
        help = "Per-server connection cap within each pool, also enforced during failover"
    )]
    pub(crate) max_connections_per_host: Option<usize>,
    #[arg(
        long,
        help = "Maximum simultaneous connection handshakes, defaults to 1"
    )]
    pub(crate) connect_concurrency: Option<usize>,
    #[arg(long, help = "Maximum simultaneous handshakes to one server")]
    pub(crate) connect_concurrency_per_host: Option<usize>,
    #[arg(long, help = "Shared physical connection cap across SDK HQ pools")]
    pub(crate) max_connections: Option<usize>,
}

impl Default for ConnectionArgs {
    fn default() -> Self {
        Self {
            pool_size: None,
            server_count: 1,
            connections_per_server: None,
            runtime_workers: None,
            max_connections_per_host: None,
            connect_concurrency: None,
            connect_concurrency_per_host: None,
            max_connections: None,
        }
    }
}

impl ConnectionArgs {
    pub(crate) fn apply(
        &self,
        builder: ClientBuilder,
        default_pool: Option<usize>,
    ) -> ClientBuilder {
        let mut builder = builder.server_count(self.server_count);
        let pool_size = self.pool_size.or_else(|| {
            if self.connections_per_server.is_none() && self.server_count == 1 {
                default_pool
            } else {
                None
            }
        });
        if let Some(value) = pool_size {
            builder = builder.pool_size(value);
        }
        if let Some(value) = self.connections_per_server {
            builder = builder.connections_per_server(value);
        }
        if let Some(value) = self.runtime_workers {
            builder = builder.runtime_workers(value);
        }
        if let Some(value) = self.max_connections_per_host {
            builder = builder.max_connections_per_host(value);
        }
        if let Some(value) = self.connect_concurrency {
            builder = builder.connect_concurrency(value);
        }
        if let Some(value) = self.connect_concurrency_per_host {
            builder = builder.connect_concurrency_per_host(value);
        }
        if let Some(value) = self.max_connections {
            builder = builder.max_connections(value);
        }
        builder
    }
}

pub(crate) fn endpoints(
    hosts: &str,
) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
    let mut endpoints = Vec::new();
    for host in hosts.split(',').map(str::trim) {
        if host.is_empty() {
            return Err("upstream candidates must contain nonempty host addresses".into());
        }
        if let Ok(endpoint) = host.parse::<SocketAddr>() {
            endpoints.push(endpoint);
        } else if let Ok(address) = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
        {
            endpoints.push(SocketAddr::new(address, 7709));
        } else if host.contains(':') {
            endpoints.extend(host.to_socket_addrs()?);
        } else {
            endpoints.extend((host, 7709).to_socket_addrs()?);
        }
    }
    if endpoints.is_empty() || endpoints.iter().any(|address| address.port() == 0) {
        return Err("upstream candidates must resolve to valid endpoints".into());
    }
    Ok(endpoints)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use eltdx::{ErrorKind, TdxClient};

    #[derive(Parser)]
    struct Arguments {
        #[command(flatten)]
        connections: ConnectionArgs,
    }

    #[test]
    fn cli_layout_and_limits_reach_the_sdk() -> Result<(), Box<dyn std::error::Error>> {
        let arguments = Arguments::try_parse_from([
            "test",
            "--server-count",
            "3",
            "--connections-per-server",
            "5",
            "--runtime-workers",
            "2",
            "--max-connections-per-host",
            "15",
            "--connect-concurrency",
            "6",
            "--connect-concurrency-per-host",
            "3",
            "--max-connections",
            "60",
        ])?;
        let client = arguments
            .connections
            .apply(TdxClient::builder(), None)
            .build()?;
        let config = client.config();
        assert_eq!(config.server_count(), 3);
        assert_eq!(config.pool_size(), 15);
        assert_eq!(config.runtime_workers(), 2);
        assert_eq!(config.max_connections_per_host(), 15);
        assert_eq!(config.connect_concurrency(), 6);
        assert_eq!(config.connect_concurrency_per_host(), 3);
        assert_eq!(config.max_connections(), 60);
        client.close()?;
        Ok(())
    }

    #[test]
    fn inconsistent_cli_totals_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let arguments = Arguments::try_parse_from([
            "test",
            "--server-count",
            "2",
            "--connections-per-server",
            "3",
            "--pool-size",
            "5",
        ])?;
        let result = arguments
            .connections
            .apply(TdxClient::builder(), None)
            .build();
        assert!(matches!(result, Err(error) if error.kind() == ErrorKind::InvalidArgument));
        Ok(())
    }

    #[test]
    fn mcp_default_does_not_override_an_explicit_layout() -> Result<(), Box<dyn std::error::Error>>
    {
        let arguments = Arguments::try_parse_from(["test", "--server-count", "3"])?;
        let client = arguments
            .connections
            .apply(TdxClient::builder(), Some(4))
            .build()?;
        assert_eq!(client.config().pool_size(), 3);
        client.close()?;
        let arguments = Arguments::try_parse_from(["test"])?;
        let client = arguments
            .connections
            .apply(TdxClient::builder(), Some(4))
            .build()?;
        assert_eq!(client.config().pool_size(), 4);
        client.close()?;
        Ok(())
    }

    #[test]
    fn numeric_candidates_support_default_ports_and_reject_empty_entries() {
        assert_eq!(
            endpoints("127.0.0.1,127.0.0.2:7710").unwrap_or_default(),
            [
                SocketAddr::from(([127, 0, 0, 1], 7709)),
                SocketAddr::from(([127, 0, 0, 2], 7710)),
            ]
        );
        for invalid in ["", "127.0.0.1,", "127.0.0.1:0"] {
            assert!(endpoints(invalid).is_err());
        }
    }
}
