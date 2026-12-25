#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/hq_server.rs"]
mod hq_server;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use eltdx::{
    BatchItemState, CapitalQuery, CodeScanQuery, ErrorKind, FinanceField, FinanceQuery,
    FinanceValue, HqMarket, MissingPolicy, OperationOptions, PageOptions, RawPolicy, SecurityId,
    TdxClient,
};
use eltdx_protocol::frame::RequestFrame;
use hq_server::{directory, directory_offset, Server};

struct OverlapGate {
    expected: usize,
    arrivals: Mutex<usize>,
    changed: Condvar,
}

impl OverlapGate {
    fn new(expected: usize) -> Self {
        Self {
            expected,
            arrivals: Mutex::new(0),
            changed: Condvar::new(),
        }
    }

    fn arrive(&self) {
        let mut arrivals = self.arrivals.lock().unwrap();
        *arrivals += 1;
        self.changed.notify_all();
        let (arrivals, _) = self
            .changed
            .wait_timeout_while(arrivals, Duration::from_secs(1), |arrivals| {
                *arrivals < self.expected
            })
            .unwrap();
        assert!(
            *arrivals >= self.expected,
            "expected {} overlapping requests, observed {}",
            self.expected,
            *arrivals,
        );
    }
}

fn client(server: &Server, pool_size: usize, extra_budget: usize) -> TdxClient {
    TdxClient::builder()
        .endpoints(vec![server.address])
        .pool_size(pool_size)
        .extra_attempt_budget(extra_budget)
        .heartbeat_interval(None)
        .request_timeout(Duration::from_secs(3))
        .build()
        .unwrap()
}

fn quote_codes(request: &RequestFrame) -> Vec<String> {
    request.data[10..]
        .chunks_exact(7)
        .map(|record| std::str::from_utf8(&record[1..]).unwrap().to_owned())
        .collect()
}

fn quote_catalog(request: &RequestFrame) -> Vec<u8> {
    if directory_offset(request) == 0 {
        directory(&[("600000", 2), ("600001", 2)])
    } else {
        directory(&[])
    }
}

fn capital_payload(numbers: &[String], declaration: u16) -> Vec<u8> {
    let mut payload = declaration.to_le_bytes().to_vec();
    for number in numbers {
        payload.push(1);
        payload.extend_from_slice(number.as_bytes());
        payload.extend_from_slice(&0_u16.to_le_bytes());
    }
    payload
}

#[test]
fn snapshot_and_legacy_chunks_overlap_and_preserve_occurrences_and_raw_order() {
    for command in [0x054c, 0x053e] {
        let gate = OverlapGate::new(2);
        let server = Server::start(move |request| {
            if request.msg_type == 0x044d {
                return quote_catalog(request);
            }
            assert_eq!(request.msg_type, command);
            let numbers = quote_codes(request);
            gate.arrive();
            if numbers.len() == 300 {
                std::thread::sleep(Duration::from_millis(20));
            }
            let rows = numbers
                .iter()
                .enumerate()
                .map(|(index, number)| {
                    let price = if numbers.len() == 300 {
                        1_000 + index as i64
                    } else {
                        2_000
                    };
                    (number.as_str(), price)
                })
                .collect::<Vec<_>>();
            if command == 0x054c {
                hq_server::snapshots(&rows)
            } else {
                hq_server::legacy_prices(
                    &rows
                        .iter()
                        .map(|&(number, price)| (number, price, price, price, price))
                        .collect::<Vec<_>>(),
                )
            }
        })
        .unwrap();
        let client = client(&server, 2, 0);
        let input = vec!["sh600000".parse::<SecurityId>().unwrap(); 301];
        let options = OperationOptions::default().with_raw(RawPolicy::RetainWire);
        let (prices, meta) = if command == 0x054c {
            let batch = client.quotes().snapshots(&input, &options).unwrap();
            let prices = batch
                .items()
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    assert_eq!(item.input_index(), index);
                    assert_eq!(item.security(), &input[index]);
                    let BatchItemState::Present(row) = item.state() else {
                        panic!("snapshot is missing")
                    };
                    row.last().as_f64()
                })
                .collect::<Vec<_>>();
            (prices, batch.meta().clone())
        } else {
            let batch = client.quotes().legacy(&input, &options).unwrap();
            let prices = batch
                .items()
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    assert_eq!(item.input_index(), index);
                    assert_eq!(item.security(), &input[index]);
                    let BatchItemState::Present(row) = item.state() else {
                        panic!("legacy quote is missing")
                    };
                    row.snapshot().last().as_f64()
                })
                .collect::<Vec<_>>();
            (prices, batch.meta().clone())
        };
        let mut expected = (0..300)
            .map(|index| f64::from(1_000 + index) / 100.0)
            .collect::<Vec<_>>();
        expected.push(20.0);
        assert_eq!(prices, expected);
        let raw = meta.raw().unwrap();
        assert_eq!(raw.payloads().len(), 2);
        assert_eq!(raw.wire_frames().unwrap().len(), 2);
        assert_eq!(&raw.payloads()[0][2..4], &300_u16.to_le_bytes());
        assert_eq!(&raw.payloads()[1][2..4], &1_u16.to_le_bytes());
        assert!(raw.row_ranges()[..300].iter().all(|range| range.0 == 0));
        assert_eq!(raw.row_ranges()[300].0, 1);
        client.close().unwrap();
        server.finish().unwrap();
    }
}

#[test]
fn capital_chunks_overlap_and_keep_each_prefix_continuation_ordered() {
    let gate = OverlapGate::new(2);
    let requests = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&requests);
    let server = Server::start(move |request| {
        assert_eq!(request.msg_type, 0x000f);
        observed.fetch_add(1, Ordering::SeqCst);
        let numbers = hq_server::finance_codes(request);
        let declaration = if numbers.len() == 2 {
            gate.arrive();
            if numbers[1] == "600001" {
                std::thread::sleep(Duration::from_millis(20));
                11
            } else {
                22
            }
        } else if numbers[0] == "600001" {
            31
        } else {
            32
        };
        capital_payload(&numbers[..1], declaration)
    })
    .unwrap();
    let client = client(&server, 2, 0);
    let input = ["sh600000", "sh600001", "sh600000", "sh600002"]
        .iter()
        .map(|number| number.parse::<SecurityId>().unwrap())
        .collect::<Vec<_>>();
    let batch = client
        .corporate()
        .capital_changes(
            &input,
            &CapitalQuery::new().with_batch_size(2).unwrap(),
            &OperationOptions::default().with_raw(RawPolicy::RetainPayload),
        )
        .unwrap();
    let declarations = batch
        .items()
        .iter()
        .enumerate()
        .map(|(index, item)| {
            assert_eq!(item.input_index(), index);
            assert_eq!(item.security(), &input[index]);
            let BatchItemState::Present(block) = item.state() else {
                panic!("capital block is missing")
            };
            block.declared_blocks()
        })
        .collect::<Vec<_>>();
    assert_eq!(declarations, vec![11, 31, 22, 32]);
    let raw = batch.meta().raw().unwrap();
    assert_eq!(raw.payloads().len(), 4);
    assert_eq!(
        raw.payloads()
            .iter()
            .map(|payload| u16::from_le_bytes(payload[..2].try_into().unwrap()))
            .collect::<Vec<_>>(),
        declarations,
    );
    assert_eq!(requests.load(Ordering::SeqCst), 4);
    client.close().unwrap();
    server.finish().unwrap();
}

#[test]
fn finance_chunks_overlap_and_preserve_duplicate_values_and_raw_order() {
    let gate = OverlapGate::new(2);
    let server = Server::start(move |request| {
        assert_eq!(request.msg_type, 0x0010);
        let numbers = hq_server::finance_codes(request);
        gate.arrive();
        if numbers.len() == 300 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let rows = numbers
            .iter()
            .enumerate()
            .map(|(index, number)| {
                let shares = if numbers.len() == 300 {
                    index as f32 + 1.0
                } else {
                    999.0
                };
                (number.as_str(), shares, shares, 0.0)
            })
            .collect::<Vec<_>>();
        hq_server::finance(&rows)
    })
    .unwrap();
    let client = client(&server, 2, 0);
    let input = vec!["sh600000".parse::<SecurityId>().unwrap(); 301];
    let batch = client
        .corporate()
        .finance(
            &input,
            &FinanceQuery::new(),
            &OperationOptions::default().with_raw(RawPolicy::RetainWire),
        )
        .unwrap();
    for (index, item) in batch.items().iter().enumerate() {
        assert_eq!(item.input_index(), index);
        assert_eq!(item.security(), &input[index]);
        let BatchItemState::Present(row) = item.state() else {
            panic!("finance row is missing")
        };
        let FinanceValue::Shares(shares) = row.value(FinanceField::CirculatingShares).unwrap()
        else {
            panic!("circulating shares has the wrong value type")
        };
        let expected = if index < 300 { index + 1 } else { 999 };
        assert_eq!(shares.value().as_f64(), expected as f64 * 10_000.0);
    }
    let raw = batch.meta().raw().unwrap();
    assert_eq!(raw.payloads().len(), 2);
    assert_eq!(raw.wire_frames().unwrap().len(), 2);
    assert_eq!(&raw.payloads()[0][..2], &300_u16.to_le_bytes());
    assert_eq!(&raw.payloads()[1][..2], &1_u16.to_le_bytes());
    assert!(raw.row_ranges()[..300].iter().all(|range| range.0 == 0));
    assert_eq!(raw.row_ranges()[300].0, 1);
    client.close().unwrap();
    server.finish().unwrap();
}

#[test]
fn snapshot_and_finance_recovery_budgets_are_shared_across_chunks() {
    for command in [0x054c, 0x0010] {
        for (extra_budget, recovery_sends) in [(1, 1), (64, 32)] {
            let gate = OverlapGate::new(2);
            let requests = Arc::new(AtomicUsize::new(0));
            let observed = Arc::clone(&requests);
            let server = Server::start(move |request| {
                if request.msg_type == 0x044d {
                    return quote_catalog(request);
                }
                assert_eq!(request.msg_type, command);
                let numbers = if command == 0x054c {
                    quote_codes(request)
                } else {
                    hq_server::finance_codes(request)
                };
                observed.fetch_add(1, Ordering::SeqCst);
                if numbers.len() == 300 {
                    gate.arrive();
                }
                if command == 0x054c {
                    hq_server::snapshots(&[])
                } else {
                    hq_server::finance(&[])
                }
            })
            .unwrap();
            let client = client(&server, 2, extra_budget);
            let input = vec!["sh600000".parse::<SecurityId>().unwrap(); 600];
            let error = if command == 0x054c {
                client
                    .quotes()
                    .snapshots_with_policy(
                        &input,
                        MissingPolicy::AllowPartial,
                        &OperationOptions::default(),
                    )
                    .unwrap_err()
            } else {
                client
                    .corporate()
                    .finance(
                        &input,
                        &FinanceQuery::new()
                            .with_missing(MissingPolicy::AllowPartial)
                            .unwrap(),
                        &OperationOptions::default(),
                    )
                    .unwrap_err()
            };
            assert_eq!(error.kind(), ErrorKind::LimitExceeded);
            assert_eq!(requests.load(Ordering::SeqCst), 2 + recovery_sends);
            client.close().unwrap();
            server.finish().unwrap();
        }
    }
}

#[test]
fn snapshot_and_finance_recovery_preserve_chunk_slots_and_raw_order() {
    for command in [0x054c, 0x0010] {
        let gate = OverlapGate::new(2);
        let requests = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&requests);
        let server = Server::start(move |request| {
            if request.msg_type == 0x044d {
                return quote_catalog(request);
            }
            assert_eq!(request.msg_type, command);
            let numbers = if command == 0x054c {
                quote_codes(request)
            } else {
                hq_server::finance_codes(request)
            };
            observed.fetch_add(1, Ordering::SeqCst);
            if numbers.len() > 1 {
                gate.arrive();
            }
            if numbers.len() == 300 {
                std::thread::sleep(Duration::from_millis(20));
            }
            let returned = if numbers.len() == 300 {
                numbers.as_slice()
            } else if numbers[0] == "600001" {
                &[]
            } else {
                &numbers[..1]
            };
            if command == 0x054c {
                hq_server::snapshots(
                    &returned
                        .iter()
                        .map(|number| (number.as_str(), 1_000))
                        .collect::<Vec<_>>(),
                )
            } else {
                hq_server::finance(
                    &returned
                        .iter()
                        .map(|number| (number.as_str(), 1.0, 1.0, 0.0))
                        .collect::<Vec<_>>(),
                )
            }
        })
        .unwrap();
        let client = client(&server, 2, 2);
        let mut input = vec!["sh600000".parse::<SecurityId>().unwrap(); 301];
        input.push("sh600001".parse().unwrap());
        let options = OperationOptions::default().with_raw(RawPolicy::RetainPayload);
        let (present, meta) = if command == 0x054c {
            let batch = client
                .quotes()
                .snapshots_with_policy(&input, MissingPolicy::AllowPartial, &options)
                .unwrap();
            (
                batch
                    .items()
                    .iter()
                    .map(|item| matches!(item.state(), BatchItemState::Present(_)))
                    .collect::<Vec<_>>(),
                batch.meta().clone(),
            )
        } else {
            let batch = client
                .corporate()
                .finance(
                    &input,
                    &FinanceQuery::new()
                        .with_missing(MissingPolicy::AllowPartial)
                        .unwrap(),
                    &options,
                )
                .unwrap();
            (
                batch
                    .items()
                    .iter()
                    .map(|item| matches!(item.state(), BatchItemState::Present(_)))
                    .collect::<Vec<_>>(),
                batch.meta().clone(),
            )
        };
        assert_eq!(present.len(), 302);
        assert!(present[..301].iter().all(|&present| present));
        assert!(!present[301]);
        assert_eq!(requests.load(Ordering::SeqCst), 4);
        let raw = meta.raw().unwrap();
        assert_eq!(raw.payloads().len(), 3);
        let count_offset = if command == 0x054c { 2 } else { 0 };
        for (payload, count) in raw.payloads().iter().zip([300_u16, 1, 0]) {
            assert_eq!(
                &payload[count_offset..count_offset + 2],
                &count.to_le_bytes()
            );
        }
        assert!(raw.row_ranges()[..300].iter().all(|range| range.0 == 0));
        assert_eq!(raw.row_ranges()[300].0, 1);
        client.close().unwrap();
        server.finish().unwrap();
    }
}

#[test]
fn directory_markets_overlap_and_preserve_market_and_page_order() {
    let gate = OverlapGate::new(3);
    let server = Server::start(move |request| {
        assert_eq!(request.msg_type, 0x044d);
        if directory_offset(request) != 0 {
            return directory(&[]);
        }
        gate.arrive();
        let market = u16::from_le_bytes(request.data[..2].try_into().unwrap());
        let number = match market {
            1 => {
                std::thread::sleep(Duration::from_millis(20));
                "600000"
            }
            0 => "000001",
            2 => "430001",
            _ => panic!("unexpected market"),
        };
        directory(&[(number, 2)])
    })
    .unwrap();
    let client = client(&server, 3, 0);
    let collected = client
        .codes()
        .all_markets(
            &CodeScanQuery::default(),
            &OperationOptions::default().with_raw(RawPolicy::RetainWire),
        )
        .unwrap();
    assert_eq!(collected.pages(), 6);
    assert_eq!(
        collected
            .items()
            .iter()
            .map(|security| security.id().market())
            .collect::<Vec<_>>(),
        vec![HqMarket::Shanghai, HqMarket::Shenzhen, HqMarket::Beijing],
    );
    let raw = collected.meta().raw().unwrap();
    assert_eq!(raw.payloads().len(), 6);
    assert_eq!(raw.wire_frames().unwrap().len(), 6);
    for (index, number) in ["600000", "000001", "430001"].iter().enumerate() {
        assert_eq!(&raw.payloads()[index * 2][2..8], number.as_bytes());
        assert_eq!(raw.payloads()[index * 2 + 1].as_ref(), &[0, 0]);
    }
    assert_eq!(
        raw.row_ranges()
            .iter()
            .map(|range| range.0)
            .collect::<Vec<_>>(),
        vec![0, 2, 4],
    );
    client.close().unwrap();
    server.finish().unwrap();
}

#[test]
fn directory_market_page_and_record_limits_remain_shared() {
    for resource in ["pages", "records"] {
        let requests = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&requests);
        let server = Server::start(move |request| {
            assert_eq!(request.msg_type, 0x044d);
            observed.fetch_add(1, Ordering::SeqCst);
            if resource == "pages" || directory_offset(request) != 0 {
                return directory(&[]);
            }
            let number = match u16::from_le_bytes(request.data[..2].try_into().unwrap()) {
                1 => "600000",
                0 => "000001",
                2 => "430001",
                _ => panic!("unexpected market"),
            };
            directory(&[(number, 2)])
        })
        .unwrap();
        let client = client(&server, 3, 0);
        let pages = if resource == "pages" {
            PageOptions::new(1, 1, 3).unwrap()
        } else {
            PageOptions::new(1, 6, 1).unwrap()
        };
        let error = client
            .codes()
            .all_markets(
                &CodeScanQuery::default().with_pages(pages).unwrap(),
                &OperationOptions::default(),
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::LimitExceeded);
        assert!(error
            .context()
            .iter()
            .any(|(key, value)| { key == "resource" && value == resource }));
        if resource == "pages" {
            assert_eq!(requests.load(Ordering::SeqCst), 1);
        }
        client.close().unwrap();
        server.finish().unwrap();
    }
}

#[test]
fn suspended_quote_chunks_overlap_and_preserve_sparse_order_and_diagnostics() {
    let gate = OverlapGate::new(2);
    let directory_requests = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&directory_requests);
    let server = Server::start(move |request| match request.msg_type {
        0x044d => {
            observed.fetch_add(1, Ordering::SeqCst);
            if directory_offset(request) != 0 {
                return directory(&[]);
            }
            let numbers = (0..161)
                .map(|index| format!("600{index:03}"))
                .collect::<Vec<_>>();
            directory(
                &numbers
                    .iter()
                    .map(|number| (number.as_str(), 2))
                    .collect::<Vec<_>>(),
            )
        }
        0x053e => {
            let numbers = quote_codes(request);
            gate.arrive();
            if numbers[0] == "600000" {
                std::thread::sleep(Duration::from_millis(20));
            }
            let returned = numbers
                .iter()
                .rev()
                .filter(|number| number.as_str() != "600080")
                .collect::<Vec<_>>();
            let mut payload = vec![0, 0];
            payload.extend_from_slice(&(returned.len() as u16).to_le_bytes());
            for number in returned {
                let mut row =
                    hq_server::legacy_prices(&[(number.as_str(), 1000, 1000, 1000, 1000)]);
                let status = row.len() - 10;
                row[status..status + 2].copy_from_slice(&0x20_u16.to_le_bytes());
                payload.extend_from_slice(&row[4..]);
            }
            payload
        }
        _ => panic!("unexpected command"),
    })
    .unwrap();
    let client = client(&server, 2, 0);
    let collected = client
        .codes()
        .latest_suspended(
            Some(HqMarket::Shanghai),
            &OperationOptions::default().with_raw(RawPolicy::RetainPayload),
        )
        .unwrap();
    let expected = (0..161)
        .filter(|&index| index != 80)
        .map(|index| format!("600{index:03}"))
        .collect::<Vec<_>>();
    assert_eq!(
        collected
            .items()
            .iter()
            .map(|id| id.number().to_owned())
            .collect::<Vec<_>>(),
        expected,
    );
    assert_eq!(collected.pages(), 5);
    assert_eq!(directory_requests.load(Ordering::SeqCst), 2);
    assert!(collected
        .meta()
        .diagnostics()
        .iter()
        .any(|diagnostic| { diagnostic.stage() == "codes.suspended.missing_quotes" }));
    let raw = collected.meta().raw().unwrap();
    assert_eq!(raw.payloads().len(), 5);
    assert_eq!(&raw.payloads()[2][2..4], &80_u16.to_le_bytes());
    assert_eq!(&raw.payloads()[3][2..4], &79_u16.to_le_bytes());
    assert_eq!(&raw.payloads()[4][2..4], &1_u16.to_le_bytes());
    client.close().unwrap();
    server.finish().unwrap();
}
