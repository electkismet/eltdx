#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/hq_server.rs"]
mod hq_server;

use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eltdx::{
    CodeQuery, CodeScanQuery, EndEvidence, ErrorKind, HqMarket, OperationOptions, PageOptions,
    SecurityCategory, TdxClient,
};
use hq_server::{directory, directory_offset, Server};

#[test]
fn directory_preserves_original_four_byte_fields() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x044d);
        let mut payload = directory(&[("600000", 2)]);
        payload[26..30].copy_from_slice(&1.25_f32.to_le_bytes());
        payload[31..35].copy_from_slice(&10.125_f32.to_le_bytes());
        payload[35..39].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        payload
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let page = client.codes().list(
        HqMarket::Shanghai,
        &CodeQuery::new().with_limit(1)?,
        &OperationOptions::default(),
    )?;
    let row = &page.items()[0];
    assert_eq!(row.unknown0_raw(), &1.25_f32.to_le_bytes());
    assert_eq!(row.previous_close_raw(), &10.125_f32.to_le_bytes());
    assert_eq!(row.unknown3_raw(), &[0xde, 0xad, 0xbe, 0xef]);
    assert_eq!(row.volume_ratio_base(), 1.25);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn single_endpoint_pagination_reuses_the_only_allowed_connection(
) -> Result<(), Box<dyn std::error::Error>> {
    let observed = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&observed);
    let server = Server::start_controlled(move |request, connection| {
        assert_eq!(request.msg_type, 0x044d);
        let offset = directory_offset(request);
        calls.lock().unwrap().push((offset, connection.identity()));
        match offset {
            0 => directory(&[("600000", 2)]),
            1 => directory(&[("600001", 2)]),
            2 => directory(&[]),
            _ => panic!("unexpected offset"),
        }
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .pool_size(1)
        .max_connections(1)
        .heartbeat_interval(None)
        .build()?;
    let options = OperationOptions::default();
    let operation = (|| -> eltdx::Result<()> {
        let query = CodeScanQuery::new().with_pages(PageOptions::new(1, 8, 8)?)?;
        let result = client.codes().all(HqMarket::Shanghai, &query, &options)?;
        assert_eq!(result.pages(), 3);
        assert_eq!(result.items().len(), 2);
        assert_eq!(result.end(), EndEvidence::EmptyPage);

        // A later explicit continuation must use the same bounded pool too.
        let first = client.codes().list(
            HqMarket::Shanghai,
            &CodeQuery::default().with_limit(1)?,
            &options,
        )?;
        let next = CodeQuery::default()
            .with_limit(1)?
            .with_cursor(first.next_cursor().unwrap())?;
        let second = client.codes().list(HqMarket::Shanghai, &next, &options)?;
        assert_eq!(second.items().len(), 1);
        assert_eq!(second.items()[0].id().number(), "600001");
        Ok(())
    })();
    let cleanup = client.close();
    let fixture_cleanup = server.finish();
    operation?;
    cleanup?;
    fixture_cleanup?;
    assert_eq!(
        *observed.lock().unwrap(),
        vec![(0, 1), (1, 1), (2, 1), (0, 1), (1, 1)]
    );
    Ok(())
}

#[test]
fn short_short_empty_scan_does_not_query_count_and_retains_page_origins(
) -> Result<(), Box<dyn std::error::Error>> {
    let observed = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&observed);
    let server = Server::start(move |request| {
        assert_eq!(request.msg_type, 0x044d);
        let offset = directory_offset(request);
        calls.lock().unwrap().push(offset);
        match offset {
            0 => directory(&[("600000", 2)]),
            1 => directory(&[("600001", 3)]),
            2 => directory(&[]),
            _ => panic!("unexpected offset"),
        }
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let options = OperationOptions::default().with_raw(eltdx::RawPolicy::RetainPayload);
    let result = client
        .codes()
        .all(HqMarket::Shanghai, &CodeScanQuery::default(), &options)?;
    assert_eq!(*observed.lock().unwrap(), vec![0, 1, 2]);
    assert_eq!(result.items().len(), 2);
    assert_eq!(result.pages(), 3);
    assert_eq!(result.end(), EndEvidence::EmptyPage);
    assert_eq!(result.meta().sources().len(), 3);
    assert_eq!(result.meta().raw().unwrap().payloads().len(), 3);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn repeated_directory_identity_is_protocol_and_cap_before_eof_is_limit(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x044d);
        directory(&[("600000", 2)])
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let error = client
        .codes()
        .all(
            HqMarket::Shanghai,
            &CodeScanQuery::default(),
            &OperationOptions::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Protocol);
    let query = CodeScanQuery::default().with_pages(PageOptions::new(1_600, 1, 320_000)?)?;
    let error = client
        .codes()
        .all(HqMarket::Shanghai, &query, &OperationOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn unknown_security_prefix_remains_unknown_in_public_directory_result(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x044d);
        match directory_offset(request) {
            0 => directory(&[("555555", 2)]),
            1 => directory(&[]),
            _ => panic!("unexpected offset"),
        }
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let result = client.codes().all(
        HqMarket::Shanghai,
        &CodeScanQuery::default(),
        &OperationOptions::default(),
    )?;
    assert_eq!(result.items().len(), 1);
    assert_eq!(result.items()[0].category(), &SecurityCategory::Unknown);
    assert!(!result.items()[0].category_reason().is_empty());
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn empty_window_and_empty_batches_do_not_connect() -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let client = TdxClient::builder()
        .endpoints(vec![listener.local_addr()?])
        .build()?;
    let page = client.codes().list(
        HqMarket::Shanghai,
        &CodeQuery::default().with_limit(0)?,
        &OperationOptions::default(),
    )?;
    assert_eq!(page.end(), EndEvidence::RequestedWindow);
    assert!(client
        .quotes()
        .snapshots(&[], &OperationOptions::default())?
        .is_empty());
    assert!(client
        .quotes()
        .depth(&[], &OperationOptions::default())?
        .updates()
        .is_empty());
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
    client.close()?;
    Ok(())
}

#[test]
fn continuation_checks_owner_size_and_metadata_before_send_and_collects_remaining_rows(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| {
        assert_eq!(request.msg_type, 0x044d);
        match directory_offset(request) {
            0 => directory(&[("600000", 2)]),
            1 => directory(&[("600001", 2)]),
            2 => directory(&[]),
            _ => panic!("offset"),
        }
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let other = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(3));
    let first = client
        .codes()
        .list(HqMarket::Shanghai, &CodeQuery::default(), &options)?;
    let token = first.next_cursor().unwrap();
    let query = CodeQuery::default().with_cursor(token)?;
    assert_eq!(
        other
            .codes()
            .list(HqMarket::Shanghai, &query, &options)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidArgument
    );
    assert_eq!(
        client
            .codes()
            .list(HqMarket::Shanghai, &query.clone().with_limit(80)?, &options)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidArgument
    );
    let remaining = client.codes().all(
        HqMarket::Shanghai,
        &CodeScanQuery::default().with_cursor(token)?,
        &options,
    )?;
    assert_eq!(remaining.items().len(), 1);
    assert_eq!(remaining.items()[0].id().number(), "600001");
    client
        .codes()
        .all(HqMarket::Shanghai, &CodeScanQuery::default(), &options)?;
    assert_eq!(
        client
            .codes()
            .list(HqMarket::Shanghai, &query, &options)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidArgument
    );
    client.close()?;
    other.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn suspended_scan_covers_more_than_one_server_quote_batch() -> Result<(), Box<dyn std::error::Error>>
{
    let server = Server::start(|request| match request.msg_type {
        0x044d => {
            if directory_offset(request) != 0 {
                return directory(&[]);
            }
            let numbers = (0..161).map(|n| format!("600{n:03}")).collect::<Vec<_>>();
            directory(
                &numbers
                    .iter()
                    .map(|number| (number.as_str(), 2))
                    .collect::<Vec<_>>(),
            )
        }
        0x053e => {
            // Model the live endpoint's 80-record response capacity.
            let records = request.data[10..]
                .chunks_exact(7)
                .take(80)
                .collect::<Vec<_>>();
            let mut response = vec![0, 0];
            response.extend_from_slice(&(records.len() as u16).to_le_bytes());
            for record in records {
                let number = std::str::from_utf8(&record[1..]).unwrap();
                let mut row = hq_server::legacy_prices(&[(number, 1000, 1000, 1000, 1000)]);
                if number == "600160" {
                    let status = row.len() - 10;
                    row[status..status + 2].copy_from_slice(&0x20_u16.to_le_bytes());
                }
                response.extend_from_slice(&row[4..]);
            }
            response
        }
        _ => panic!("unexpected command {:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let rows = client
        .codes()
        .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default())?;
    assert_eq!(
        rows.items()
            .iter()
            .map(|id| id.number())
            .collect::<Vec<_>>(),
        vec!["600160"]
    );
    let rows = client
        .helpers()
        .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default())?;
    assert_eq!(
        rows.items()
            .iter()
            .map(|security| security.id().number())
            .collect::<Vec<_>>(),
        vec!["600160"]
    );
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn suspended_scan_reports_missing_quotes_without_classifying_them_as_suspended(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d => match directory_offset(request) {
            0 => directory(&[("600000", 2), ("600001", 2), ("600002", 2)]),
            _ => directory(&[]),
        },
        0x053e => {
            let mut reply = hq_server::legacy_prices(&[
                ("600002", 1000, 1000, 1000, 1000),
                ("600000", 1000, 1000, 1000, 1000),
            ]);
            let status = reply.len() - 10;
            reply[status..status + 2].copy_from_slice(&0x20_u16.to_le_bytes());
            reply
        }
        _ => panic!("unexpected command {:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let rows = client
        .codes()
        .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default())?;
    assert_eq!(
        rows.items()
            .iter()
            .map(|id| id.number())
            .collect::<Vec<_>>(),
        vec!["600000"]
    );
    let missing = rows
        .meta()
        .diagnostics()
        .iter()
        .find(|item| item.stage() == "codes.suspended.missing_quotes")
        .expect("missing quotes remain visible");
    assert_eq!(
        missing.status(),
        eltdx::types::EnrichmentStatus::Unavailable
    );
    assert_eq!(missing.error_kind(), Some(ErrorKind::MissingData));
    assert_eq!(
        missing.message(),
        Some("received 2 of 3 requested quote records, missing=sh600001")
    );
    let rows = client
        .helpers()
        .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default())?;
    assert_eq!(
        rows.items()
            .iter()
            .map(|security| security.id().number())
            .collect::<Vec<_>>(),
        vec!["600000"]
    );
    assert!(rows.meta().diagnostics().iter().any(|item| item.stage()
        == "helpers.suspended.missing_quotes"
        && item.status() == eltdx::types::EnrichmentStatus::Unavailable
        && item.message() == Some("received 2 of 3 requested quote records, missing=sh600001")));
    client.close()?;
    server.finish()?;
    Ok(())
}

#[test]
fn suspended_scan_handles_empty_quotes_and_rejects_foreign_or_excess_identities(
) -> Result<(), Box<dyn std::error::Error>> {
    for returned in [vec![], vec!["510300"], vec!["600000", "600000"]] {
        let expected_missing = returned.is_empty();
        let server = Server::start(move |request| match request.msg_type {
            0x044d => match directory_offset(request) {
                0 => directory(&[("600000", 2), ("510300", 2)]),
                _ => directory(&[]),
            },
            0x053e => hq_server::legacy_prices(
                &returned
                    .iter()
                    .map(|code| (*code, 1000, 1000, 1000, 1000))
                    .collect::<Vec<_>>(),
            ),
            _ => panic!("unexpected command {:04x}", request.msg_type),
        })?;
        let client = TdxClient::builder()
            .endpoints(vec![server.address])
            .heartbeat_interval(None)
            .build()?;
        let result = client
            .codes()
            .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default());
        if expected_missing {
            let rows = result?;
            assert!(rows.items().is_empty());
            assert!(rows
                .meta()
                .diagnostics()
                .iter()
                .any(|item| item.stage() == "codes.suspended.missing_quotes"
                    && item.message()
                        == Some("received 0 of 1 requested quote records, missing=sh600000")));
        } else {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::Protocol);
        }
        let helper = client
            .helpers()
            .latest_suspended(Some(HqMarket::Shanghai), &OperationOptions::default());
        if expected_missing {
            let rows = helper?;
            assert!(rows.items().is_empty());
            assert!(rows
                .meta()
                .diagnostics()
                .iter()
                .any(|item| item.stage() == "helpers.suspended.missing_quotes"
                    && item.error_kind() == Some(ErrorKind::MissingData)));
        } else {
            assert_eq!(helper.unwrap_err().kind(), ErrorKind::Protocol);
        }
        client.close()?;
        server.finish()?;
    }
    Ok(())
}

#[test]
fn suspended_helper_captures_all_market_metadata_before_quote_batches(
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::start(|request| match request.msg_type {
        0x044d => {
            if directory_offset(request) != 0 {
                return directory(&[]);
            }
            match u16::from_le_bytes(request.data[..2].try_into().unwrap()) {
                1 => {
                    let numbers = (0..80).map(|n| format!("600{n:03}")).collect::<Vec<_>>();
                    directory(
                        &numbers
                            .iter()
                            .map(|code| (code.as_str(), 2))
                            .collect::<Vec<_>>(),
                    )
                }
                0 => directory(&[("000001", 2)]),
                _ => directory(&[]),
            }
        }
        0x053e => {
            let records = request.data[10..]
                .chunks_exact(7)
                .take(80)
                .collect::<Vec<_>>();
            let mut reply = vec![0, 0];
            reply.extend_from_slice(&(records.len() as u16).to_le_bytes());
            for record in records {
                let number = std::str::from_utf8(&record[1..]).unwrap();
                let mut row = hq_server::legacy_prices(&[(number, 1000, 1000, 1000, 1000)]);
                row[4] = record[0];
                if record[0] == 0 {
                    let status = row.len() - 10;
                    row[status..status + 2].copy_from_slice(&0x20_u16.to_le_bytes());
                }
                reply.extend_from_slice(&row[4..]);
            }
            reply
        }
        _ => panic!("unexpected command {:04x}", request.msg_type),
    })?;
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()?;
    let rows = client
        .helpers()
        .latest_suspended(None, &OperationOptions::default())?;
    assert_eq!(rows.items().len(), 1);
    assert_eq!(rows.items()[0].id().market(), HqMarket::Shenzhen);
    assert_eq!(rows.items()[0].id().number(), "000001");
    client.close()?;
    server.finish()?;
    Ok(())
}
