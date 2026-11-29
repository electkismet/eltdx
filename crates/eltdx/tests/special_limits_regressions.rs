#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/hq_server.rs"]
mod hq_server;
use eltdx::{EndEvidence, OperationOptions, PageOptions, SpecialLimitQuery, TdxClient};

fn one_row(offset: u16) -> Vec<u8> {
    if offset == 796 {
        return vec![0, 0];
    }
    let mut bytes = vec![1, 0, 1];
    bytes.extend_from_slice(&(600000 + u32::from(offset)).to_le_bytes());
    bytes.extend_from_slice(&11_f32.to_le_bytes());
    bytes.extend_from_slice(&9_f32.to_le_bytes());
    bytes
}

#[test]
fn special_scan_reaches_empty_page_with_default_and_explicit_large_budgets() {
    let server = hq_server::Server::start(|request| {
        assert_eq!(request.msg_type, 0x0452);
        one_row(u16::from_le_bytes(request.data[..2].try_into().unwrap()))
    })
    .unwrap();
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()
        .unwrap();
    for query in [
        SpecialLimitQuery::new(),
        SpecialLimitQuery::new()
            .with_pages(PageOptions::new(1, 1000, 1000).unwrap())
            .unwrap(),
    ] {
        let result = client
            .limits()
            .scan_special(
                &query,
                &OperationOptions::default().with_timeout(std::time::Duration::from_secs(60)),
            )
            .unwrap();
        assert_eq!(result.items().len(), 796);
        assert_eq!(result.pages(), 797);
        assert_eq!(result.end(), EndEvidence::EmptyPage);
    }
    client.close().unwrap();
    server.finish().unwrap();
}

#[test]
fn special_scan_repeated_nonempty_pages_stop_at_explicit_budget() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = calls.clone();
    let server = hq_server::Server::start(move |_| {
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        one_row(0)
    })
    .unwrap();
    let client = TdxClient::builder()
        .endpoints(vec![server.address])
        .heartbeat_interval(None)
        .build()
        .unwrap();
    let query = SpecialLimitQuery::new()
        .with_pages(PageOptions::new(800, 3, 10000).unwrap())
        .unwrap();
    let error = client
        .limits()
        .scan_special(&query, &OperationOptions::default())
        .unwrap_err();
    assert_eq!(error.kind(), eltdx::ErrorKind::LimitExceeded);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    client.close().unwrap();
    server.finish().unwrap();
}
