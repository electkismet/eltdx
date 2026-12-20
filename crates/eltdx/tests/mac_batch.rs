#![cfg(feature = "mac")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/extension_peer.rs"]
mod wire;
use bytes::Bytes;
use eltdx::ex::{ExCode, ExInstrumentId, ExMarketId};
use eltdx::mac::{ex_query::BarsQuery, handshake::LoginReplyRules, MacExClient};
use eltdx::{ErrorKind, OperationOptions};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::{mpsc, Arc, Barrier};
use std::time::Duration;
use wire::{bars, bars_request, eof, frame, join, peer, request, Case};

fn rules() -> eltdx::Result<LoginReplyRules> {
    LoginReplyRules::new(
        vec![Bytes::from_static(b"accepted")],
        vec![Bytes::from_static(b"denied")],
        "synthetic batch fixture",
    )
}
fn query(code: &str) -> eltdx::Result<BarsQuery> {
    BarsQuery::new(ExInstrumentId::new(
        ExMarketId::from_wire(47),
        ExCode::new(code)?,
    ))?
    .with_count(1)
}
fn login(stream: &mut std::net::TcpStream) -> Case {
    request(stream, 1, 0x2454)?;
    frame(stream, b"accepted")
}

#[test]
fn batch_rotates_hosts_reuses_connections_and_preserves_input_order() -> Case {
    let barrier = Arc::new(Barrier::new(2));
    let mut endpoints = Vec::new();
    let mut tasks = Vec::new();
    for price in [10.0, 20.0] {
        let barrier = Arc::clone(&barrier);
        let (endpoint, task) = peer(move |mut stream| {
            login(&mut stream)?;
            bars_request(&mut stream, 1, 0, 0, 1)?;
            barrier.wait();
            frame(&mut stream, &bars(&[(20261117, price)])?)?;
            bars_request(&mut stream, 1, 0, 0, 1)?;
            frame(&mut stream, &bars(&[(20261117, price + 1.0)])?)?;
            eof(&mut stream)
        })?;
        endpoints.push(endpoint);
        tasks.push(task);
    }
    let client = MacExClient::builder()
        .with_endpoints(endpoints)
        .with_login_reply_rules(rules()?)
        .build()?;
    let rows = client.bars_batch(
        &[
            query("IFL0")?,
            query("ICL0")?,
            query("IFL0")?,
            query("IHL0")?,
        ],
        NonZeroUsize::new(2).unwrap(),
        &OperationOptions::default(),
    )?;
    let prices = rows
        .into_iter()
        .map(|row| row.map(|bars| bars[0].close().value().as_f64()))
        .collect::<eltdx::Result<Vec<_>>>()?;
    assert_eq!(prices, [10.0, 20.0, 11.0, 21.0]);
    for task in tasks {
        join(task)?;
    }
    // A finished batch retires its own sessions and leaves its parent open.
    assert!(client
        .bars_batch(&[], NonZeroUsize::MIN, &OperationOptions::default())
        .is_ok());
    client.close()?;
    Ok(())
}

#[test]
fn batch_keeps_good_rows_when_another_host_rejects_login() -> Case {
    let (good, good_task) = peer(|mut stream| {
        login(&mut stream)?;
        bars_request(&mut stream, 1, 0, 0, 1)?;
        frame(&mut stream, &bars(&[(20261117, 10.0)])?)?;
        eof(&mut stream)
    })?;
    let (bad, bad_task) = peer(|mut stream| {
        request(&mut stream, 1, 0x2454)?;
        frame(&mut stream, b"denied")?;
        eof(&mut stream)
    })?;
    let client = MacExClient::builder()
        .with_endpoints(vec![good, bad])
        .with_login_reply_rules(rules()?)
        .with_auto_failover(false)
        .with_wire_attempt_limit(NonZeroU32::MIN)
        .build()?;
    let rows = client.bars_batch(
        &[query("IFL0")?, query("ICL0")?],
        NonZeroUsize::new(2).unwrap(),
        &OperationOptions::default(),
    )?;
    assert_eq!(rows[0].as_ref().unwrap().len(), 1);
    assert_eq!(rows[1].as_ref().unwrap_err().kind(), ErrorKind::Protocol);
    client.close()?;
    join(good_task)?;
    join(bad_task)
}

#[test]
fn batch_uses_one_deadline_and_confirms_socket_retirement() -> Case {
    let (endpoint, task) = peer(|mut stream| {
        login(&mut stream)?;
        bars_request(&mut stream, 1, 0, 0, 1)?;
        eof(&mut stream)
    })?;
    let client = MacExClient::builder()
        .with_endpoints(vec![endpoint])
        .with_login_reply_rules(rules()?)
        .build()?;
    let result = client.bars_batch(
        &[query("IFL0")?, query("ICL0")?],
        NonZeroUsize::MIN,
        &OperationOptions::default().with_timeout(Duration::from_millis(200)),
    );
    assert_eq!(result.unwrap_err().kind(), ErrorKind::Timeout);
    join(task)?;
    client.close()?;
    Ok(())
}

#[test]
fn parent_close_interrupts_batch_connection() -> Case {
    let (sent, received) = mpsc::channel();
    let (endpoint, task) = peer(move |mut stream| {
        login(&mut stream)?;
        bars_request(&mut stream, 1, 0, 0, 1)?;
        sent.send(())?;
        eof(&mut stream)
    })?;
    let client = MacExClient::builder()
        .with_endpoints(vec![endpoint])
        .with_login_reply_rules(rules()?)
        .build()?;
    let clone = client.clone();
    let batch = std::thread::spawn(move || {
        clone.bars_batch(
            &[query("IFL0").unwrap()],
            NonZeroUsize::MIN,
            &OperationOptions::default(),
        )
    });
    received.recv_timeout(Duration::from_secs(2))?;
    client.close()?;
    assert!(batch.join().unwrap().is_err());
    join(task)
}

#[test]
fn empty_batch_checks_owner_and_cancellation_without_connecting() -> Case {
    let client = MacExClient::builder().build()?;
    assert!(client
        .bars_batch(&[], NonZeroUsize::MIN, &OperationOptions::default())?
        .is_empty());
    let token = eltdx::CancellationToken::default();
    token.cancel();
    assert_eq!(
        client
            .bars_batch(
                &[],
                NonZeroUsize::MIN,
                &OperationOptions::default().with_cancellation(token)
            )
            .unwrap_err()
            .kind(),
        ErrorKind::Cancelled
    );
    client.close()?;
    assert_eq!(
        client
            .bars_batch(&[], NonZeroUsize::MIN, &OperationOptions::default())
            .unwrap_err()
            .kind(),
        ErrorKind::Closed
    );
    Ok(())
}
