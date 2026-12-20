#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/hq_server.rs"]
mod hq_server;

use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eltdx::{
    BatchItemState, CancellationToken, CategoryQuery, EndEvidence, ErrorKind, MissingPolicy,
    OperationOptions, RawPolicy, SecurityId, TdxClient,
};
use hq_server::{directory, directory_offset, snapshots, Server};

fn ids(values: &[&str]) -> Vec<SecurityId> {
    values.iter().map(|value| value.parse().unwrap()).collect()
}

fn catalog(request: &eltdx_protocol::frame::RequestFrame) -> Vec<u8> {
    assert_eq!(request.msg_type, 0x044d);
    if directory_offset(request) == 0 {
        directory(&[("600000", 2), ("600001", 2)])
    } else {
        directory(&[])
    }
}

#[test]
fn complete_reordered_duplicate_occurrences_preserve_distinct_values_with_zero_extra_budget(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => snapshots(&[("600001", 500), ("600000", 1_000), ("600000", 1_200)]),
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .extra_attempt_budget(0)
        .build()?;
    let batch = client.quotes().snapshots(
        &ids(&["sh600000", "sh600001", "sh600000"]),
        &OperationOptions::default().with_raw(RawPolicy::RetainPayload),
    )?;
    let prices = batch
        .items()
        .iter()
        .map(|item| match item.state() {
            BatchItemState::Present(snapshot) => snapshot.last().as_f64(),
            _ => panic!("complete input unexpectedly missing"),
        })
        .collect::<Vec<_>>();
    assert_eq!(prices, vec![10.0, 5.0, 12.0]);
    assert_eq!(
        batch
            .items()
            .iter()
            .map(|item| item.input_index())
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(batch.meta().raw().unwrap().payloads().len(), 1);
    assert_eq!(batch.meta().raw().unwrap().row_ranges().len(), 3);
    client.close()?;
    server.finish()?;
    Ok(())
}

// COMP-028: each A occurrence has its own successful diagnostic response.
fn recovery_server() -> std::io::Result<(Server, Arc<AtomicUsize>)> {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => match observed.fetch_add(1, Ordering::SeqCst) {
            0 => snapshots(&[("600000", 900)]), // advertised partial batch.
            1 => snapshots(&[("600000", 1_000)]),
            2 => snapshots(&[("600000", 1_100)]), // partial [B,A].
            3 => snapshots(&[]),
            4 => snapshots(&[("600000", 1_200)]),
            _ => panic!("unexpected extra recovery request"),
        },
        _ => panic!("unexpected request"),
    })?;
    Ok((server, calls))
}

#[test]
fn confirmed_missing_preserves_all_slots_and_strict_policy_reports_index_and_identity(
) -> Result<(), Box<dyn std::error::Error>> {
    let input = ids(&["sh600000", "sh600001", "sh600000"]);
    let (server, calls) = recovery_server()?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let result = client.quotes().snapshots_with_policy(
        &input,
        MissingPolicy::AllowPartial,
        &OperationOptions::default(),
    )?;
    assert_eq!(result.len(), 3);
    assert!(
        matches!(result.items()[0].state(), BatchItemState::Present(value) if value.last().as_f64() == 10.0)
    );
    assert!(matches!(
        result.items()[1].state(),
        BatchItemState::ConfirmedMissing(_)
    ));
    assert!(
        matches!(result.items()[2].state(), BatchItemState::Present(value) if value.last().as_f64() == 12.0)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    client.close()?;
    server.finish()?;
    let (server, _) = recovery_server()?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .quotes()
        .snapshots(&input, &OperationOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::MissingData);
    assert!(error
        .context()
        .iter()
        .any(|(key, value)| key == "missing.1.security" && value == "sh600001"));
    assert!(error
        .context()
        .iter()
        .any(|(key, value)| key == "missing.1.input_index" && value == "1"));
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn foreign_singleton_and_corrupted_scalar_are_protocol_without_recovery(
) -> Result<(), Box<dyn std::error::Error>> {
    for corrupt in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        let server = Server::start(move |request| match request.msg_type {
            0x044d => catalog(request),
            0x054c => {
                observed.fetch_add(1, Ordering::SeqCst);
                if corrupt {
                    let mut payload = vec![0, 0, 1, 0, 1];
                    payload.extend_from_slice(b"600000");
                    payload.extend_from_slice(&[0, 0]);
                    payload.extend_from_slice(&[0x80; 11]);
                    payload
                } else {
                    snapshots(&[("600001", 1_000)])
                }
            }
            _ => panic!("unexpected request"),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let error = client
            .quotes()
            .snapshots_with_policy(
                &ids(&["sh600000"]),
                MissingPolicy::AllowPartial,
                &OperationOptions::default(),
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Protocol);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn primary_snapshot_connection_failure_is_not_reported_as_missing(
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let endpoint = listener.local_addr()?;
    drop(listener);
    let client = TdxClient::builder()
        .endpoints(vec![endpoint])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .quotes()
        .snapshots_with_policy(
            &ids(&["sh600000"]),
            MissingPolicy::AllowPartial,
            &OperationOptions::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Connection);
    client.close()?;
    Ok(())
}

#[test]
fn excess_duplicate_identity_cannot_be_converted_to_missing_data(
) -> Result<(), Box<dyn std::error::Error>> {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => {
            observed.fetch_add(1, Ordering::SeqCst);
            snapshots(&[("600000", 1_000), ("600000", 1_200)])
        }
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    assert_eq!(
        client
            .quotes()
            .snapshots_with_policy(
                &ids(&["sh600000", "sh600001"]),
                MissingPolicy::AllowPartial,
                &OperationOptions::default()
            )
            .unwrap_err()
            .kind(),
        ErrorKind::Protocol
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn recovery_stops_before_send_at_shared_or_local_extra_budget(
) -> Result<(), Box<dyn std::error::Error>> {
    for (input_count, shared, expected_calls) in [(2, 1, 2), (64, 100, 33)] {
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        let server = Server::start(move |request| match request.msg_type {
            0x044d => catalog(request),
            0x054c => {
                observed.fetch_add(1, Ordering::SeqCst);
                snapshots(&[])
            }
            _ => panic!("unexpected request"),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .extra_attempt_budget(shared)
            .build()?;
        let input = vec!["sh600000".parse()?; input_count];
        let error = client
            .quotes()
            .snapshots_with_policy(
                &input,
                MissingPolicy::AllowPartial,
                &OperationOptions::default(),
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
        assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn cancellation_during_diagnostic_remains_cancelled() -> Result<(), Box<dyn std::error::Error>> {
    let token = CancellationToken::default();
    let cancel = token.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => {
            let index = observed.fetch_add(1, Ordering::SeqCst);
            if index == 1 {
                cancel.cancel();
            }
            snapshots(&[])
        }
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .quotes()
        .snapshots_with_policy(
            &ids(&["sh600000", "sh600001"]),
            MissingPolicy::AllowPartial,
            &OperationOptions::default()
                .with_cancellation(token)
                .with_timeout(Duration::from_secs(3)),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn cancellation_on_second_snapshot_chunk_remains_cancelled(
) -> Result<(), Box<dyn std::error::Error>> {
    let token = CancellationToken::default();
    let cancel = token.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let first_chunk = vec![("600000", 1_000); 300];
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => match observed.fetch_add(1, Ordering::SeqCst) {
            0 => snapshots(&first_chunk),
            1 => {
                cancel.cancel();
                snapshots(&[("600000", 1_100)])
            }
            _ => panic!("unexpected snapshot request after cancellation"),
        },
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let input = vec!["sh600000".parse()?; 301];
    let error = client
        .quotes()
        .snapshots_with_policy(
            &input,
            MissingPolicy::AllowPartial,
            &OperationOptions::default()
                .with_cancellation(token)
                .with_timeout(Duration::from_secs(3)),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn operation_timeout_during_second_snapshot_recovery_remains_timeout(
) -> Result<(), Box<dyn std::error::Error>> {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => {
            if observed.fetch_add(1, Ordering::SeqCst) == 2 {
                std::thread::sleep(Duration::from_millis(1_200));
            }
            snapshots(&[])
        }
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .quotes()
        .snapshots_with_policy(
            &ids(&["sh600000", "sh600001"]),
            MissingPolicy::AllowPartial,
            &OperationOptions::default().with_timeout(Duration::from_secs(1)),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Timeout);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    server.finish()?;
    client.close()?;
    Ok(())
}

fn category_payload(min2_amount: f32, depth: f32, count: usize) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&u16::try_from(count).unwrap().to_le_bytes());
    let mut record = Vec::with_capacity(86);
    record.push(1);
    record.extend_from_slice(b"600000");
    record.extend_from_slice(&1_u16.to_le_bytes());
    record.extend_from_slice(&[0; 9]);
    record.extend_from_slice(&0_u32.to_le_bytes());
    record.extend_from_slice(&[0; 4]);
    record.extend_from_slice(&[0; 4]);
    let mut tail = [0; 56];
    tail[6..10].copy_from_slice(&min2_amount.to_le_bytes());
    tail[26..30].copy_from_slice(&depth.to_le_bytes());
    record.extend_from_slice(&tail);
    for _ in 0..count {
        payload.extend_from_slice(&record);
    }
    payload
}

#[test]
fn category_preserves_trailing_wire_fields() -> Result<(), Box<dyn std::error::Error>> {
    let mut payload = category_payload(12.5, 2.0, 1);
    let tail_start = payload.len() - 56;
    payload[tail_start + 2..tail_start + 4].copy_from_slice(&(-123_i16).to_le_bytes());
    payload[tail_start + 4..tail_start + 6].copy_from_slice(&456_i16.to_le_bytes());
    payload[tail_start + 10..tail_start + 12].copy_from_slice(&(-78_i16).to_le_bytes());
    payload[tail_start + 12..tail_start + 22].fill(0xa5);
    payload[tail_start + 30..tail_start + 54].fill(0x5a);
    let expected_tail = payload[tail_start..].to_vec();
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054b => payload.clone(),
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let page = client
        .quotes()
        .category(&CategoryQuery::new(), &OperationOptions::default())?;
    assert_eq!(page.items()[0].snapshot().tail_raw(), expected_tail);
    let row = &page.items()[0];
    assert_eq!(row.neg_price_raw(), 0);
    assert_eq!(row.rise_speed_raw(), -123);
    assert_eq!(row.short_turnover_raw(), 456);
    assert_eq!(row.opening_rush_raw(), -78);
    assert_eq!(row.extra_pair_raw(), &[0xa5; 10]);
    assert_eq!(row.extra_meta_raw(), &[0x5a; 24]);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn category_rejects_nonfinite_required_numeric_values() -> Result<(), Box<dyn std::error::Error>> {
    for (min2_amount, depth) in [(f32::NAN, 0.0), (0.0, f32::INFINITY)] {
        let payload = category_payload(min2_amount, depth, 1);
        let server = Server::start(move |request| match request.msg_type {
            0x044d => catalog(request),
            0x054b => payload.clone(),
            _ => panic!("unexpected request"),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let error = client
            .quotes()
            .category(&CategoryQuery::new(), &OperationOptions::default())
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Protocol);
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn category_offset_exhaustion_returns_requested_window_without_invalid_cursor(
) -> Result<(), Box<dyn std::error::Error>> {
    for (start, count) in [(u16::MAX, 1), (u16::MAX - 80, 80)] {
        let payload = category_payload(0.0, 0.0, count);
        let server = Server::start(move |request| match request.msg_type {
            0x044d => catalog(request),
            0x054b => payload.clone(),
            _ => panic!("unexpected request"),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let query = CategoryQuery::new().with_start(start)?.with_count(count)?;
        let page = client
            .quotes()
            .category(&query, &OperationOptions::default())?;
        assert_eq!(page.items().len(), count);
        assert_eq!(page.end(), EndEvidence::RequestedWindow);
        assert!(page.next_cursor().is_none());
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn snapshot_clock_is_decoded_through_public_service() -> Result<(), Box<dyn std::error::Error>> {
    let mut payload = snapshots(&[("600000", 1000)]);
    let mut offset = 13;
    for _ in 0..5 {
        (_, offset) = eltdx_protocol::unit::consume_varint(&payload, offset)?;
    }
    let (_, end) = eltdx_protocol::unit::consume_varint(&payload, offset)?;
    let mut encoded = Vec::new();
    hq_server::append_varint(&mut encoded, 15_329_131);
    payload.splice(offset..end, encoded);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x054c => payload.clone(),
        _ => panic!("unexpected request"),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let result = client
        .quotes()
        .snapshots(&ids(&["sh600000"]), &OperationOptions::default())?;
    let BatchItemState::Present(row) = result.items()[0].state() else {
        panic!("snapshot missing");
    };
    assert_eq!(row.server_time_raw(), 15_329_131);
    assert_eq!(row.event_time().clock(), Some((15, 32, 54)));
    assert_eq!(row.event_time().microsecond(), Some(786_000));
    assert_eq!(row.event_time().date(), None);
    client.close()?;
    server.finish()?;
    Ok(())
}
