#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/hq_server.rs"]
mod hq_server;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use eltdx::types::{AuxKind, AuxValues, MarketDateChoice, MinuteQuery, SparklineQuery};
use eltdx::{
    Clock, ErrorKind, EventTimeSource, OperationOptions, QuantityUnit, SecurityId, TdxClient,
    TradingDate,
};
use eltdx_protocol::frame::RequestFrame;
use hq_server::{directory, directory_offset, Server};

struct ProbeClock(Arc<AtomicUsize>);

impl Clock for ProbeClock {
    fn unix_seconds(&self) -> eltdx::Result<i64> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(0)
    }
}

fn id(value: &str) -> SecurityId {
    value.parse().expect("valid security id")
}

fn catalog(request: &RequestFrame) -> Vec<u8> {
    assert_eq!(request.msg_type, 0x044d);
    if directory_offset(request) == 0 {
        directory(&[("600000", 2)])
    } else {
        directory(&[])
    }
}

#[test]
fn minute_wire_values_survive_domain_projection_without_payload_retention(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d => catalog(request),
        0x0537 => vec![1, 0, 0, 0, 10, 12, 3],
        0x0fb4 => {
            let mut body = vec![1, 0];
            body.extend_from_slice(&10.0_f32.to_le_bytes());
            body.extend_from_slice(&[10, 12, 3]);
            body
        }
        0x0feb => {
            let mut body = vec![1, 0];
            body.extend_from_slice(&10.0_f32.to_le_bytes());
            body.extend_from_slice(&11.0_f32.to_le_bytes());
            body.extend_from_slice(&[10, 12, 3]);
            body
        }
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let options = OperationOptions::default();
    let date = TradingDate::new(2026, 11, 26)?;
    let today = client.minutes().today(&id("sh600000"), &options)?;
    let recent = client.minutes().recent(
        &id("sh600000"),
        &MinuteQuery::new().with_date(MarketDateChoice::Date(date))?,
        &options,
    )?;
    for series in [&today, &recent] {
        let point = &series.points()[0];
        assert_eq!(point.price_field(), Some(10));
        assert_eq!(point.avg_field(), Some(12));
        assert_eq!(point.price_raw(), Some(10));
        assert_eq!(point.avg_raw(), Some(12));
        assert_eq!(point.price_delta_raw(), None);
        assert_eq!(point.aux_delta_raw(), None);
        assert!(series.meta().raw().is_none());
    }
    let history = client.minutes().history(&id("sh600000"), date, &options)?;
    let point = &history.points()[0];
    assert_eq!(point.price_field(), None);
    assert_eq!(point.avg_field(), None);
    assert_eq!(point.price_raw(), Some(10));
    assert_eq!(point.avg_raw(), None);
    assert_eq!(point.price_delta_raw(), Some(10));
    assert_eq!(point.aux_delta_raw(), Some(12));
    assert!(history.meta().raw().is_none());
    client.close()?;
    server.finish()?;
    Ok(())
}

fn empty_history() -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&10.0_f32.to_le_bytes());
    payload
}

fn empty_recent() -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&10.0_f32.to_le_bytes());
    payload.extend_from_slice(&11.0_f32.to_le_bytes());
    payload
}

fn sparkline_payload(market: u8, code: &str, echo: u8, prices: &[f32]) -> Vec<u8> {
    let mut payload = vec![market, 0];
    payload.extend_from_slice(code.as_bytes());
    payload.extend_from_slice(&[0; 16]);
    payload.extend_from_slice(&[echo, 0]);
    payload.extend_from_slice(&0x1234_u32.to_le_bytes());
    payload.extend_from_slice(&[0; 4]);
    payload.extend_from_slice(&60_u16.to_le_bytes());
    payload.extend_from_slice(&10.0_f32.to_le_bytes());
    payload.extend_from_slice(
        &u16::try_from(prices.len())
            .expect("bounded sparkline")
            .to_le_bytes(),
    );
    for price in prices {
        payload.extend_from_slice(&price.to_le_bytes());
    }
    payload
}

#[test]
fn today_uses_the_servers_trading_day_on_a_weekend() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start_all(|request| match request.msg_type {
        0x000d => {
            let mut body = vec![0; 189];
            body[42..46].copy_from_slice(&20261127_u32.to_le_bytes());
            body[50..54].copy_from_slice(&20261127_u32.to_le_bytes());
            body
        }
        0x044d => catalog(request),
        0x0537 => vec![1, 0, 0, 0, 10, 12, 3],
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let today = client
        .minutes()
        .today(&id("sh600000"), &OperationOptions::default())?;
    assert_eq!(today.trading_date(), Some(TradingDate::new(2026, 11, 27)?));
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn explicit_dates_do_not_resolve_current_date() -> Result<(), Box<dyn std::error::Error>> {
    let reads = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(ProbeClock(Arc::clone(&reads)));
    let server = Server::start(|request| match request.msg_type {
        0x044d => catalog(request),
        0x0fb4 => empty_history(),
        0x0feb => empty_recent(),
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .clock(clock)
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let date = TradingDate::new(2026, 11, 15)?;
    client
        .minutes()
        .history(&id("sh600000"), date, &OperationOptions::default())?;
    reads.store(0, Ordering::SeqCst);
    client
        .minutes()
        .history(&id("sh600000"), date, &OperationOptions::default())?;
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "only the metadata freshness check reads the clock"
    );

    reads.store(0, Ordering::SeqCst);
    let query = MinuteQuery::new().with_date(MarketDateChoice::Date(date))?;
    client
        .minutes()
        .recent(&id("sh600000"), &query, &OperationOptions::default())?;
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "explicit recent date does not add a current-date clock read"
    );
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn current_date_is_resolved_once_for_duplicate_batch_occurrences(
) -> Result<(), Box<dyn std::error::Error>> {
    let reads = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(ProbeClock(Arc::clone(&reads)));
    let today_calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&today_calls);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => catalog(request),
        0x0fb4 => empty_history(),
        0x0537 => {
            observed.fetch_add(1, Ordering::SeqCst);
            vec![0, 0, 0, 0]
        }
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .clock(clock)
        .endpoints(vec![server.address])
        .pool_size(2)
        .heartbeat_interval(None)
        .build()?;
    client.minutes().history(
        &id("sh600000"),
        TradingDate::new(2026, 11, 15)?,
        &OperationOptions::default(),
    )?;
    reads.store(0, Ordering::SeqCst);
    let duplicate = id("sh600000");
    let result = client.minutes().today_many(
        &[duplicate.clone(), duplicate],
        &OperationOptions::default(),
    )?;

    assert_eq!(result.len(), 2);
    assert_eq!(
        result
            .items()
            .iter()
            .map(|item| item.input_index())
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert!(result.items().iter().all(
        |item| matches!(item.state(), eltdx::BatchItemState::Present(series)
        if series.trading_date() == Some(TradingDate::new(1970, 1, 1).expect("valid epoch date")))
    ));
    assert_eq!(today_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        2,
        "one metadata freshness read and one shared operation date read"
    );
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn many_methods_prepare_all_markets_before_overlapping_reads(
) -> Result<(), Box<dyn std::error::Error>> {
    for method in 0..3 {
        let prepared_markets = Arc::new(AtomicUsize::new(0));
        let arrivals = Arc::new((Mutex::new(0_usize), Condvar::new()));
        let observed_markets = Arc::clone(&prepared_markets);
        let observed_arrivals = Arc::clone(&arrivals);
        let server = Server::start(move |request| match request.msg_type {
            0x044d => {
                let market = usize::from(request.data[0]);
                if directory_offset(request) == 0 {
                    if market == 1 {
                        directory(&[("600000", 2)])
                    } else {
                        directory(&[("000002", 3)])
                    }
                } else {
                    observed_markets.fetch_or(1 << market, Ordering::SeqCst);
                    directory(&[])
                }
            }
            0x0537 | 0x0fb4 | 0x0feb => {
                assert_eq!(observed_markets.load(Ordering::SeqCst), 3);
                let (entered, ready) = &*observed_arrivals;
                let mut entered = entered.lock().unwrap();
                *entered += 1;
                ready.notify_all();
                let (entered, _) = ready
                    .wait_timeout_while(entered, Duration::from_secs(1), |entered| *entered < 2)
                    .unwrap();
                assert!(*entered >= 2, "stock reads must overlap");
                let mut payload = match request.msg_type {
                    0x0537 => vec![0, 0, 0, 0],
                    0x0fb4 => empty_history(),
                    _ => empty_recent(),
                };
                payload[0] = 1;
                payload.extend_from_slice(&[10, 12, 3]);
                payload
            }
            other => panic!("unexpected command {other:#x}"),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .pool_size(2)
            .max_connections(2)
            .heartbeat_interval(None)
            .build()?;
        let ids = [id("sh600000"), id("sz000002"), id("sh600000")];
        let date = TradingDate::new(2026, 11, 15)?;
        let options = OperationOptions::default().with_raw(eltdx::RawPolicy::RetainWire);
        let service = client.minutes();
        let batch = match method {
            0 => service.today_many(&ids, &options)?,
            1 => service.history_many(&ids, date, &options)?,
            2 => service.recent_many(
                &ids,
                &MinuteQuery::new().with_date(MarketDateChoice::Date(date))?,
                &options,
            )?,
            _ => unreachable!(),
        };
        assert_eq!(batch.len(), ids.len());
        for (index, item) in batch.items().iter().enumerate() {
            assert_eq!(item.input_index(), index);
            assert_eq!(item.security(), &ids[index]);
            let eltdx::BatchItemState::Present(series) = item.state() else {
                panic!("each stock occurrence must be present");
            };
            assert_eq!(series.id(), &ids[index]);
            assert_eq!(series.points().len(), 1);
            assert_eq!(
                series.points()[0].price().value(),
                eltdx::NumericValue::ScaledInteger {
                    value: 10,
                    scale: if index == 1 { 3 } else { 2 },
                }
            );
            if method != 0 {
                assert_eq!(series.trading_date(), Some(date));
            }
            assert_eq!(
                series.meta().source().metadata_version(),
                batch.meta().source().metadata_version()
            );
        }
        let raw = batch.meta().raw().unwrap();
        assert_eq!(raw.payloads().len(), ids.len());
        assert_eq!(raw.wire_frames().unwrap().len(), ids.len());
        assert_eq!(raw.row_ranges().len(), ids.len());
        assert_eq!(*arrivals.0.lock().unwrap(), ids.len());
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn minute_wire_families_keep_their_time_and_average_semantics(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d => catalog(request),
        0x0537 => vec![1, 0, 0, 0, 10, 12, 3],
        0x0fb4 => {
            let mut payload = vec![1, 0];
            payload.extend_from_slice(&10.0_f32.to_le_bytes());
            payload.extend_from_slice(&[10, 20, 5]);
            payload
        }
        0x0feb => {
            let mut payload = vec![1, 0];
            payload.extend_from_slice(&10.0_f32.to_le_bytes());
            payload.extend_from_slice(&11.0_f32.to_le_bytes());
            payload.extend_from_slice(&[10, 12, 5]);
            payload
        }
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let id = id("sh600000");
    let date = TradingDate::new(2026, 11, 15)?;
    let today = client.minutes().today(&id, &OperationOptions::default())?;
    assert_eq!(today.points().len(), 1);
    assert_eq!(
        today.points()[0].time().source_kind(),
        EventTimeSource::TimeOfDay
    );
    assert_eq!(
        today.points()[0].average().expect("today average").as_f64(),
        0.0012
    );
    assert_eq!(today.points()[0].volume().unit(), QuantityUnit::Lots);
    assert_eq!(today.volume_sum().value().as_f64(), 3.0);

    let history = client
        .minutes()
        .history(&id, date, &OperationOptions::default())?;
    assert_eq!(history.points().len(), 1);
    assert_eq!(history.points()[0].average(), None);
    assert_eq!(history.points()[0].time().date(), Some(date));

    let recent = client.minutes().recent(
        &id,
        &MinuteQuery::new().with_date(MarketDateChoice::Date(date))?,
        &OperationOptions::default(),
    )?;
    assert_eq!(recent.points().len(), 1);
    assert_eq!(
        recent.points()[0]
            .average()
            .expect("recent average")
            .as_f64(),
        0.0012
    );
    assert_eq!(recent.previous_close().unwrap().as_f64(), 10.0);
    assert_eq!(recent.open().unwrap().as_f64(), 11.0);
    assert_eq!(recent.points()[0].volume().value().as_f64(), 5.0);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn auxiliary_float_bits_and_sparkline_identity_selector_are_preserved(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x051b => {
            let mut payload = vec![1, 0];
            payload.extend_from_slice(&100.5_f32.to_le_bytes());
            payload.extend_from_slice(&120.5_f32.to_le_bytes());
            payload
        }
        0x0fd1 => sparkline_payload(1, "600000", 1, &[10.1, 10.2]),
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let id = id("sh600000");
    let aux = client.minutes().aux(
        &id,
        AuxKind::VolumeComparison,
        &OperationOptions::default().with_raw(eltdx::RawPolicy::RetainPayload),
    )?;
    assert!(
        matches!(aux.points()[0].values(), AuxValues::Volumes { previous, current, cumulative }
        if previous.to_bits() == 100.5_f32.to_bits()
            && current.to_bits() == 120.5_f32.to_bits()
            && cumulative.to_bits() == 221.0_f32.to_bits())
    );
    assert_eq!(aux.meta().raw().unwrap().payloads().len(), 1);

    let sparkline = client.minutes().sparkline(
        &id,
        &SparklineQuery::new().with_window(2)?,
        &OperationOptions::default(),
    )?;
    assert_eq!(sparkline.selector_echo(), 1);
    assert_eq!(sparkline.reserved(), 0x1234);
    assert_eq!(
        sparkline
            .prices()
            .iter()
            .map(|price| price.value().wire_f32_bits().unwrap())
            .collect::<Vec<_>>(),
        vec![10.1_f32.to_bits(), 10.2_f32.to_bits()]
    );
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn sparkline_rejects_unsupported_selector_identity_and_echo(
) -> Result<(), Box<dyn std::error::Error>> {
    for (market, code, echo, prices, selector, expected) in [
        (1, "600000", 1, vec![10.0], 2, ErrorKind::Unsupported),
        (1, "600001", 1, vec![10.0], 1, ErrorKind::Protocol),
        (1, "600000", 2, vec![10.0], 1, ErrorKind::Protocol),
    ] {
        let server = Server::start(move |request| match request.msg_type {
            0x0fd1 => sparkline_payload(market, code, echo, &prices),
            _ => panic!("unexpected command 0x{:04x}", request.msg_type),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let query = SparklineQuery::new()
            .with_selector(selector)?
            .with_window(2)?;
        let error = client
            .minutes()
            .sparkline(&id("sh600000"), &query, &OperationOptions::default())
            .unwrap_err();
        assert_eq!(error.kind(), expected);
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn empty_history_is_present_and_empty_batches_do_not_fetch_metadata(
) -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        MinuteQuery::new()
            .with_date(MarketDateChoice::Date(TradingDate::new(10_000, 1, 1)?))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidArgument
    );
    let server = Server::start(|request| match request.msg_type {
        0x044d => catalog(request),
        0x0fb4 => empty_history(),
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let date = TradingDate::new(2026, 8, 13)?;
    let result = client.minutes().history_many(
        &[id("sh600000"), id("sh600000")],
        date,
        &OperationOptions::default(),
    )?;
    assert_eq!(result.len(), 2);
    for item in result.items() {
        assert!(
            matches!(item.state(), eltdx::BatchItemState::Present(series)
            if series.points().is_empty() && series.trading_date() == Some(date))
        );
    }
    client.close()?;
    server.finish()?;

    let server =
        Server::start(|request| panic!("empty minute batch submitted 0x{:04x}", request.msg_type))?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    assert!(client
        .minutes()
        .today_many(&[], &OperationOptions::default())?
        .is_empty());
    assert!(client
        .minutes()
        .history_many(&[], date, &OperationOptions::default())?
        .is_empty());
    assert!(client
        .minutes()
        .recent_many(&[], &MinuteQuery::new(), &OperationOptions::default())?
        .is_empty());
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn minute_truncation_and_unknown_trailing_data_are_rejected(
) -> Result<(), Box<dyn std::error::Error>> {
    for truncated in [true, false] {
        let server = Server::start(move |request| match request.msg_type {
            0x044d => catalog(request),
            0x0fb4 => {
                let mut payload = empty_history();
                if truncated {
                    payload[0] = 1;
                } else {
                    payload.push(0xff);
                }
                payload
            }
            _ => panic!("unexpected command 0x{:04x}", request.msg_type),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let error = client
            .minutes()
            .history(
                &id("sh600000"),
                TradingDate::new(2026, 8, 13)?,
                &OperationOptions::default(),
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Protocol);
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn sparkline_window_does_not_limit_server_sample_count() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x0fd1);
        sparkline_payload(1, "600000", 1, &vec![10.5; 61])
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    for window in [1, 20, 80] {
        let series = client.minutes().sparkline(
            &id("sh600000"),
            &SparklineQuery::new().with_window(window)?,
            &OperationOptions::default(),
        )?;
        assert_eq!(series.requested_window(), window);
        assert_eq!(series.max_count(), 60);
        assert_eq!(series.prices().len(), 61);
    }
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn sparkline_rejects_sample_count_that_exceeds_payload() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x0fd1);
        let mut payload = sparkline_payload(1, "600000", 1, &[10.5]);
        payload[40..42].copy_from_slice(&61_u16.to_le_bytes());
        payload
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .minutes()
        .sparkline(
            &id("sh600000"),
            &SparklineQuery::new(),
            &OperationOptions::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Protocol);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn index_minute_amount_fields_have_no_lots_quantity() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d if directory_offset(request) == 0 => directory(&[("000001", 2)]),
        0x044d => directory(&[]),
        0x0537 => vec![1, 0, 0, 0, 10, 12, 3],
        0x0fb4 => {
            let mut payload = vec![1, 0];
            payload.extend_from_slice(&10.0_f32.to_le_bytes());
            payload.extend_from_slice(&[10, 20, 5]);
            payload
        }
        0x0feb => {
            let mut payload = vec![1, 0];
            payload.extend_from_slice(&10.0_f32.to_le_bytes());
            payload.extend_from_slice(&11.0_f32.to_le_bytes());
            payload.extend_from_slice(&[10, 12, 5]);
            payload
        }
        _ => panic!("unexpected command 0x{:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let id = id("sh000001");
    let date = TradingDate::new(2026, 11, 15)?;
    let options = OperationOptions::default();
    for series in [
        client.minutes().today(&id, &options)?,
        client.minutes().history(&id, date, &options)?,
        client.minutes().recent(
            &id,
            &MinuteQuery::new().with_date(MarketDateChoice::Date(date))?,
            &options,
        )?,
    ] {
        assert_eq!(series.points()[0].volume_lots(), None);
        assert_eq!(series.points()[0].volume().unit(), QuantityUnit::Unknown);
        assert_eq!(series.volume_sum().unit(), QuantityUnit::Unknown);
    }
    client.close()?;
    server.finish()?;
    Ok(())
}
