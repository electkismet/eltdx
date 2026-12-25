#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/hq_server.rs"]
mod hq_server;

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eltdx::types::AuctionQuery;
use eltdx::{ClientBuilder, ErrorKind, OperationOptions, SecurityId, TdxClient};
use hq_server::Server;

fn endpoints(count: usize) -> Vec<SocketAddr> {
    (0..count)
        .map(|index| SocketAddr::from((Ipv4Addr::LOCALHOST, 7709 + index as u16)))
        .collect()
}

fn wait_for_connections(client: &TdxClient, count: usize) -> eltdx::Result<Vec<SocketAddr>> {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let connected = client.connected_hosts()?;
        if connected.len() == count || Instant::now() >= deadline {
            assert_eq!(connected.len(), count);
            return Ok(connected);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn custom_layouts_reach_the_expected_servers() -> Result<(), Box<dyn std::error::Error>> {
    for (servers, per_server, total, expected) in [
        (1, Some(3), None, vec![3, 0, 0]),
        (3, Some(1), None, vec![1, 1, 1]),
        (2, Some(3), None, vec![3, 3, 0]),
        (3, None, Some(7), vec![3, 2, 2]),
    ] {
        let peers: Vec<_> = (0..3)
            .map(|_| Server::start(|_| panic!("only session commands expected")))
            .collect::<Result<_, _>>()?;
        let mut builder = TdxClient::builder()
            .endpoints(peers.iter().map(|peer| peer.address).collect())
            .server_count(servers)
            .heartbeat_interval(None)
            .request_timeout(Duration::from_secs(3));
        if let Some(per_server) = per_server {
            builder = builder.connections_per_server(per_server);
        }
        if let Some(total) = total {
            builder = builder.pool_size(total);
        }
        let client = builder.build()?;
        assert!(client.connected_hosts()?.is_empty());
        client.connect(&OperationOptions::default())?;
        let pins = (0..client.config().pool_size())
            .map(|_| client.pin(&OperationOptions::default()))
            .collect::<eltdx::Result<Vec<_>>>()?;
        let connected = wait_for_connections(&client, expected.iter().sum())?;
        for (peer, count) in peers.iter().zip(expected) {
            assert_eq!(peer.connection_count(), count);
            assert_eq!(
                connected
                    .iter()
                    .filter(|host| **host == peer.address)
                    .count(),
                count
            );
        }
        client.close()?;
        assert!(client.connected_hosts()?.is_empty());
        drop(pins);
        for peer in peers {
            peer.finish()?;
        }
    }
    Ok(())
}

#[test]
fn explicit_pool_size_and_per_server_capacity_must_agree() {
    for builder in [
        ClientBuilder::new().server_count(0),
        ClientBuilder::new().connections_per_server(0),
        ClientBuilder::new().runtime_workers(0),
        ClientBuilder::new().max_connections_per_host(0),
        ClientBuilder::new().connect_concurrency(0),
        ClientBuilder::new().connect_concurrency_per_host(0),
        ClientBuilder::new()
            .pool_size(5)
            .server_count(2)
            .connections_per_server(3),
        ClientBuilder::new().pool_size(3).runtime_workers(4),
        ClientBuilder::new().pool_size(3).connect_concurrency(4),
        ClientBuilder::new()
            .pool_size(3)
            .max_connections_per_host(2),
        ClientBuilder::new()
            .pool_size(3)
            .connect_concurrency_per_host(2),
        ClientBuilder::new()
            .server_count(2)
            .connections_per_server(usize::MAX),
    ] {
        assert_eq!(
            builder.endpoints(endpoints(3)).build().unwrap_err().kind(),
            ErrorKind::InvalidArgument
        );
    }
}

#[test]
fn duplicate_candidates_are_normalized_before_layout_resolution() -> eltdx::Result<()> {
    let addresses = endpoints(2);
    let client = TdxClient::builder()
        .endpoints(vec![addresses[0], addresses[0], addresses[1]])
        .server_count(3)
        .connections_per_server(5)
        .build()?;
    assert_eq!(client.config().endpoints(), Some(addresses.as_slice()));
    assert_eq!(client.config().server_count(), 2);
    assert_eq!(client.config().pool_size(), 10);
    assert_eq!(client.config().connections_per_server(), 5);
    assert_eq!(client.config().max_connections(), 40);
    client.close()?;
    Ok(())
}

#[test]
fn connection_counts_accept_custom_positive_values() -> eltdx::Result<()> {
    for connections in [1, 3, 5, 7, 13, 31] {
        let client = TdxClient::builder()
            .endpoints(endpoints(1))
            .connections_per_server(connections)
            .build()?;
        assert_eq!(client.config().pool_size(), connections);
        client.close()?;
    }
    Ok(())
}

#[test]
fn resolved_capacity_controls_limits_without_starting_connections(
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let client = TdxClient::builder()
        .endpoints(vec![listener.local_addr()?])
        .server_count(4)
        .connections_per_server(5)
        .runtime_workers(2)
        .max_connections_per_host(10)
        .connect_concurrency(3)
        .connect_concurrency_per_host(2)
        .build()?;
    let config = client.config();
    assert_eq!(config.pool_size(), 5);
    assert_eq!(config.server_count(), 1);
    assert_eq!(config.runtime_workers(), 2);
    assert_eq!(config.max_connections_per_host(), 10);
    assert_eq!(config.connect_concurrency(), 3);
    assert_eq!(config.connect_concurrency_per_host(), 2);
    assert!(client.connected_hosts()?.is_empty());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    client.close()?;
    Ok(())
}

#[test]
fn a_surviving_server_can_take_over_only_with_sufficient_capacity(
) -> Result<(), Box<dyn std::error::Error>> {
    let unreachable = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let failed = unreachable.local_addr()?;
    drop(unreachable);
    for limit in [3, 6] {
        let peer = Server::start(|_| panic!("only session commands expected"))?;
        let client = TdxClient::builder()
            .endpoints(vec![failed, peer.address])
            .server_count(2)
            .connections_per_server(3)
            .max_connections_per_host(limit)
            .heartbeat_interval(None)
            .request_timeout(Duration::from_secs(2))
            .build()?;
        let mut pins = Vec::new();
        let result = (0..6).try_for_each(|_| {
            client
                .pin(&OperationOptions::default())
                .map(|pin| pins.push(pin))
        });
        if limit == 6 {
            result?;
            assert_eq!(wait_for_connections(&client, 6)?, vec![peer.address; 6]);
        } else {
            assert!(result.is_err());
            assert_eq!(pins.len(), 3);
            assert!(peer.connection_count() <= 3);
        }
        client.close()?;
        drop(pins);
        peer.finish()?;
    }
    Ok(())
}

#[test]
fn dedicated_pools_use_their_own_server_layout_and_keep_the_total_capacity(
) -> Result<(), Box<dyn std::error::Error>> {
    let ordinary = Server::start(|_| panic!("ordinary business request unexpected"))?;
    let second_ordinary = Server::start(|_| panic!("ordinary business request unexpected"))?;
    let auction_gate = Arc::new((Mutex::new(0), Condvar::new()));
    let money_gate = Arc::new((Mutex::new(0), Condvar::new()));
    let auctions = (0..2)
        .map(|_| {
            let gate = Arc::clone(&auction_gate);
            Server::start(move |request| {
                assert_eq!(request.msg_type, 0x056a);
                overlap(&gate, 6);
                vec![0; 2]
            })
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    let money = Server::start({
        let gate = Arc::clone(&money_gate);
        move |request| {
            assert_eq!(request.msg_type, 0x0ffc);
            overlap(&gate, 6);
            let mut payload = vec![0; 128];
            payload[..8].copy_from_slice(&request.data[..8]);
            payload[38..40].copy_from_slice(&1_u16.to_le_bytes());
            payload[40..44].copy_from_slice(&2026_0813_u32.to_le_bytes());
            payload
        }
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![ordinary.address, second_ordinary.address])
        .auction_endpoints(auctions.iter().map(|peer| peer.address).collect())
        .money_flow_endpoints(vec![money.address])
        .server_count(2)
        .connections_per_server(3)
        .runtime_workers(3)
        .connect_concurrency(3)
        .connect_concurrency_per_host(2)
        .max_connections(18)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(5))
        .build()?;
    let pins = (0..6)
        .map(|_| client.pin(&OperationOptions::default()))
        .collect::<eltdx::Result<Vec<_>>>()?;
    for auction in [true, false] {
        let results = thread::scope(|scope| {
            (0..6)
                .map(|_| {
                    let client = &client;
                    scope.spawn(move || {
                        let security: SecurityId = "sh600000".parse()?;
                        if auction {
                            client
                                .auctions()
                                .series(
                                    &security,
                                    &AuctionQuery::new(),
                                    &OperationOptions::default(),
                                )
                                .map(|_| ())
                        } else {
                            client
                                .money_flow()
                                .daily(&security, &OperationOptions::default())
                                .map(|_| ())
                        }
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|worker| worker.join().expect("domain worker exits"))
                .collect::<eltdx::Result<Vec<_>>>()
        });
        results?;
    }
    assert_eq!(ordinary.connection_count(), 3);
    assert_eq!(second_ordinary.connection_count(), 3);
    assert!(auctions.iter().all(|peer| peer.connection_count() == 3));
    assert_eq!(money.connection_count(), 6);
    assert_eq!(*auction_gate.0.lock().unwrap(), 6);
    assert_eq!(*money_gate.0.lock().unwrap(), 6);
    client.close()?;
    drop(pins);
    ordinary.finish()?;
    second_ordinary.finish()?;
    for peer in auctions {
        peer.finish()?;
    }
    money.finish()?;
    Ok(())
}

fn overlap(gate: &(Mutex<usize>, Condvar), expected: usize) {
    let mut arrived = gate.0.lock().unwrap();
    *arrived += 1;
    gate.1.notify_all();
    let (arrived, _) = gate
        .1
        .wait_timeout_while(arrived, Duration::from_secs(2), |arrived| {
            *arrived < expected
        })
        .unwrap();
    assert!(*arrived >= expected, "domain requests did not overlap");
}
