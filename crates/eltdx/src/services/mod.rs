mod auctions;
mod bar_collection;
pub(crate) mod code_selection;
mod codes;
mod klines;
mod minutes;
mod money_flow;
#[cfg(feature = "f10")]
mod money_flow_history;
#[cfg(feature = "f10")]
pub use money_flow_history::{
    FundFlowHistoryRow, FundFlowRangeSeries, HistoryDays, MoneyFlowHistoryQuery,
    MoneyFlowHistoryService,
};
mod corporate;
pub(crate) mod corporate_legacy;
pub(crate) mod money_flow_probe;
mod quotes;
mod recovery;
pub(crate) mod resource_legacy;
mod resources;
pub(crate) use resources::legacy_resource_reply;
mod company_info;
mod health;
mod session;
mod stats_projection;
pub(crate) use company_info::legacy_company_reply;
pub use company_info::CompanyInfoService;
pub use health::HealthService;
pub use resources::ResourceService;
pub(crate) use session::legacy_session_reply;
pub use session::SessionService;
pub(crate) mod limits;
pub(crate) use corporate::legacy_corporate_reply;
pub use corporate::CorporateService;
pub(crate) use limits::legacy_limit_reply;
pub use limits::LimitService;
pub(crate) mod pagination;
mod trades;

pub(crate) use auctions::legacy_auction_reply;
pub use auctions::AuctionService;
pub(crate) use codes::legacy_directory_reply;
pub use codes::CodeService;
pub(crate) use codes::{is_a_share, is_st_name};
pub(crate) use codes::{legacy_directory_pages, publish_legacy_directory_metadata};
pub(crate) use klines::legacy_bar_series;
pub use klines::KlineService;
pub use minutes::MinuteService;
pub(crate) use minutes::{legacy_minute_reply, minute_command};
pub(crate) use money_flow::legacy_money_flow_reply;
pub use money_flow::MoneyFlowService;
pub(crate) use quotes::legacy_snapshot_rows;
pub(crate) use quotes::{legacy_quote_reply, suspended_status};
pub(crate) use quotes::{
    pinned_snapshot_batch, project_refresh_updates, refresh_command, PushDecodeContext,
    SNAPSHOT_RECOVERY_REQUESTS,
};
pub use quotes::{PinnedQuoteService, QuotePushFrame, QuoteService};
pub use trades::TradeService;
pub(crate) use trades::{legacy_trade_read, legacy_trade_reply};

use std::hash::{Hash, Hasher};
use std::net::SocketAddr;

use bytes::Bytes;
use eltdx_protocol::{CommandRequest, RecordRange};
use eltdx_runtime::engine::Engine;

use crate::config::ClientConfig;
use crate::error::{Error, ErrorKind, Result, TimeoutPhase};
use crate::hq::decode::DecodedReply;
use crate::metadata::MetadataSnapshot;
use crate::operation::{OperationContext, WorkLimits};
use crate::types::{
    Diagnostic, EnrichmentStatus, HqMarket, PageCursor, RawData, RawPolicy, ResultMeta, SecurityId,
    SourceStamp,
};

pub(crate) fn retry_collection<T>(
    context: &OperationContext,
    maximum_restarts: Option<usize>,
    mut attempt: impl FnMut(&OperationContext) -> Result<T>,
) -> Result<T> {
    let mut last_connection_failure = None;
    let mut restarts = 0;
    let mut attempt_context = context.clone();
    loop {
        match attempt(&attempt_context) {
            Ok(value) => return Ok(value),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::Connection | ErrorKind::PinLost | ErrorKind::Timeout
                ) =>
            {
                context.check_boundary(TimeoutPhase::Admission)?;
                if maximum_restarts.is_some_and(|maximum| restarts >= maximum) {
                    return Err(error);
                }
                last_connection_failure = Some(error);
                if let Err(limit) = context.charge_extra_attempt() {
                    return Err(last_connection_failure
                        .take()
                        .map_or(limit.clone(), |root| limit.with_source(root)));
                }
                restarts += 1;
                attempt_context = context.for_recovery_attempt();
            }
            Err(error) if error.kind() == ErrorKind::LimitExceeded => {
                return Err(
                    last_connection_failure.map_or(error.clone(), |root| error.with_source(root))
                );
            }
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn collection_work_limits(
    item_count: usize,
    max_pages: usize,
    max_records: usize,
    extra_attempt_budget: usize,
) -> WorkLimits {
    let maximum_runs = item_count.saturating_add(extra_attempt_budget);
    WorkLimits {
        pages: std::num::NonZeroUsize::new(
            maximum_runs.saturating_mul(max_pages.saturating_sub(1)),
        ),
        records: Some(maximum_runs.saturating_mul(max_records)),
        bytes: None,
    }
}

#[derive(Clone, Debug)]
struct ServiceSource {
    command: Option<u16>,
    endpoint: Option<SocketAddr>,
    host: String,
}

impl ServiceSource {
    fn from_reply(reply: &DecodedReply) -> Self {
        Self {
            command: Some(reply.request.command_code()),
            endpoint: reply.source.host.parse().ok(),
            host: reply.source.host.clone(),
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Keep the checked operation context, query and source provenance explicit."
)]
fn result_meta(
    context: &OperationContext,
    _config: &ClientConfig,
    snapshot: Option<&MetadataSnapshot>,
    source: &ServiceSource,
    payload: Option<Bytes>,
    wire: Option<Bytes>,
    ranges: &[RecordRange],
    diagnostic_source: &str,
) -> ResultMeta {
    let diagnostics = vec![Diagnostic::new(
        diagnostic_source,
        "response",
        EnrichmentStatus::Succeeded,
        None,
        Some(format!("endpoint={}", source.host)),
    )];
    let retained = if context.raw() == RawPolicy::Omit {
        None
    } else {
        payload.map(|payload| {
            RawData::new(
                vec![payload],
                (context.raw() == RawPolicy::RetainWire).then(|| wire.into_iter().collect()),
                ranges
                    .iter()
                    .map(|range| (0, range.offset, range.len))
                    .collect(),
            )
            .with_encodings(
                ranges
                    .iter()
                    .map(|range| {
                        range.encoding == eltdx_protocol::context::RecordEncoding::RefreshXor93
                    })
                    .collect(),
            )
        })
    };
    ResultMeta::new(
        SourceStamp::new(
            source.command,
            source.endpoint,
            format!("owner-{:x}", context.session_id),
            snapshot.map(MetadataSnapshot::version),
            None,
        ),
        diagnostics,
        retained,
    )
}

/// Preserve request and physical source identities for unpriced HQ domains.
fn reply_meta(
    context: &OperationContext,
    config: &ClientConfig,
    reply: &DecodedReply,
    ranges: &[RecordRange],
    source: &str,
) -> ResultMeta {
    result_meta(
        context,
        config,
        None,
        &ServiceSource::from_reply(reply),
        Some(reply.payload.clone()),
        reply.wire.as_ref().map(|wire| wire.raw.clone()),
        ranges,
        source,
    )
    .with_diagnostic(Diagnostic::new(
        source,
        "identity",
        EnrichmentStatus::Succeeded,
        None,
        Some(format!(
            "request={:?}; epoch={:?}; slot={:?}; generation={:?}; receive_sequence={}",
            reply.source.request_id,
            reply.source.engine_epoch,
            reply.source.slot_id,
            reply.source.generation,
            reply.source.receive_sequence
        )),
    ))
}

/// Preserve each response's origin and one shared backing payload per page.
pub(crate) fn aggregate_meta(
    context: &OperationContext,
    pages: &[ResultMeta],
    version: Option<u64>,
) -> Result<ResultMeta> {
    let mut sources = Vec::new();
    let mut diagnostics = Vec::new();
    let mut payloads = Vec::new();
    let mut wires = Vec::new();
    let mut ranges = Vec::new();
    let mut encodings = Vec::new();
    for page in pages {
        sources
            .try_reserve(page.sources().len())
            .map_err(allocation_error)?;
        sources.extend_from_slice(page.sources());
        diagnostics
            .try_reserve(page.diagnostics().len())
            .map_err(allocation_error)?;
        diagnostics.extend_from_slice(page.diagnostics());
        if let Some(raw) = page.raw() {
            let base = payloads.len();
            payloads
                .try_reserve(raw.payloads().len())
                .map_err(allocation_error)?;
            payloads.extend_from_slice(raw.payloads());
            if let Some(frames) = raw.wire_frames() {
                wires.try_reserve(frames.len()).map_err(allocation_error)?;
                wires.extend_from_slice(frames);
            }
            ranges
                .try_reserve(raw.row_ranges().len())
                .map_err(allocation_error)?;
            encodings
                .try_reserve(raw.row_ranges().len())
                .map_err(allocation_error)?;
            for (index, &(page_index, offset, len)) in raw.row_ranges().iter().enumerate() {
                ranges.push((
                    base.checked_add(page_index).ok_or_else(|| {
                        Error::new(ErrorKind::LimitExceeded, "retained payload index overflows")
                    })?,
                    offset,
                    len,
                ));
                encodings.push(raw.row_requires_xor93(index).unwrap_or(false));
            }
        }
    }
    let raw = (context.raw() != RawPolicy::Omit).then(|| {
        RawData::new(
            payloads,
            (context.raw() == RawPolicy::RetainWire).then_some(wires),
            ranges,
        )
        .with_encodings(encodings)
    });
    Ok(ResultMeta::new(
        SourceStamp::new(
            None,
            None,
            format!("owner-{:x}", context.session_id),
            version,
            None,
        ),
        diagnostics,
        raw,
    )
    .with_sources(sources))
}

pub(crate) fn allocation_error(error: std::collections::TryReserveError) -> Error {
    Error::new(
        ErrorKind::LimitExceeded,
        "unable to reserve bounded service result storage",
    )
    .with_source(error)
}

pub(crate) fn checked_ids(ids: &[SecurityId]) -> Result<Vec<eltdx_protocol::unit::NormalizedCode>> {
    validate_batch_len(ids.len())?;
    normalize_ids(ids)
}

fn validate_batch_len(count: usize) -> Result<()> {
    if count > 65_535 {
        return Err(Error::new(
            ErrorKind::LimitExceeded,
            "HQ batch exceeds 65535 input occurrences",
        )
        .with_context("resource", "batch occurrences")
        .with_context("limit", "65535"));
    }
    let bytes = count.checked_mul(7).ok_or_else(|| {
        Error::new(
            ErrorKind::LimitExceeded,
            "normalized identity size overflows",
        )
    })?;
    if bytes > 2_097_152 {
        return Err(Error::new(
            ErrorKind::LimitExceeded,
            "normalized identities exceed 2 MiB",
        ));
    }
    Ok(())
}

fn normalize_ids(ids: &[SecurityId]) -> Result<Vec<eltdx_protocol::unit::NormalizedCode>> {
    let mut values = Vec::new();
    values.try_reserve(ids.len()).map_err(allocation_error)?;
    for id in ids {
        values.push(
            eltdx_protocol::unit::NormalizedCode::parse(&id.to_string()).map_err(|error| {
                Error::new(ErrorKind::InvalidArgument, "invalid HQ identity").with_source(error)
            })?,
        );
    }
    Ok(values)
}

fn code_fingerprint(
    market: HqMarket,
    page_size: usize,
    category: Option<&crate::types::SecurityCategory>,
) -> u64 {
    let mut state = std::collections::hash_map::DefaultHasher::new();
    "hq:044d".hash(&mut state);
    market.hash(&mut state);
    page_size.hash(&mut state);
    category.hash(&mut state);
    state.finish()
}

fn verify_cursor(
    cursor: Option<&PageCursor>,
    fingerprint: u64,
    page_size: usize,
    context: &OperationContext,
    metadata_version: Option<u64>,
) -> Result<()> {
    if let Some(cursor) = cursor {
        if cursor.version() != 1
            || cursor.owner_id() != context.session_id
            || cursor.page_size() != page_size
            || cursor.query_fingerprint() != fingerprint
            || cursor.metadata_version() != metadata_version
            || cursor.endpoint().is_none()
        {
            return Err(Error::new(
                ErrorKind::InvalidArgument,
                "continuation does not match this owner, query or metadata version",
            ));
        }
    }
    Ok(())
}

fn endpoint_engine(
    executor: &crate::hq::executor::HqExecutor,
    config: &ClientConfig,
    base: &Engine,
    endpoint: Option<&str>,
) -> Result<Engine> {
    let Some(endpoint) = endpoint else {
        return Ok(base.clone());
    };
    let hosts = crate::client::configured_hosts(config);
    if !hosts.iter().any(|host| host == endpoint) {
        return Err(Error::new(
            ErrorKind::InvalidArgument,
            "continuation endpoint is outside this client's source catalog",
        ));
    }
    // The ordinary pool is already source-bound when it has one endpoint.
    // Reuse it so pagination and later continuations do not consume another
    // physical-connection permit merely to enforce the same source catalog.
    if hosts.len() == 1 {
        return Ok(base.clone());
    }
    // An endpoint-bound Engine cannot silently fail over to a different source.
    let engine = executor.owner().endpoint_engine(base, endpoint, || {
        crate::client::engine_for_endpoint(config, endpoint.to_owned(), false)
    })?;
    executor.register_engine(engine.clone())?;
    Ok(engine)
}

fn identity_from_market(market: eltdx_protocol::unit::Market, number: &str) -> Result<SecurityId> {
    SecurityId::new(crate::metadata::hq_market(market), number).map_err(|error| {
        Error::new(
            ErrorKind::Protocol,
            "response contains an invalid security identity",
        )
        .with_source(error)
    })
}

fn request_metadata(
    executor: &crate::hq::executor::HqExecutor,
    engine: &Engine,
    context: &OperationContext,
    config: &ClientConfig,
    namespace: &str,
    requests: &[CommandRequest],
) -> Result<std::sync::Arc<MetadataSnapshot>> {
    executor.prepare_metadata(engine, context, config, namespace, requests)
}

/// Domains with intrinsic wire precision can freeze only already-published
/// catalogs. Reuse an outer operation's capture instead of replacing it after
/// another child has decoded or starting an unnecessary metadata request.
pub(crate) fn capture_existing_metadata(
    context: &OperationContext,
    namespace: &str,
    ids: &[SecurityId],
) -> Result<std::sync::Arc<MetadataSnapshot>> {
    if let Some(snapshot) = context.metadata()? {
        return Ok(snapshot);
    }
    let mut markets = Vec::new();
    let mut snapshots = Vec::new();
    for id in ids {
        if markets.contains(&id.market()) {
            continue;
        }
        markets.push(id.market());
        if let Some(snapshot) = context
            .owner()
            .metadata()
            .current(&crate::metadata::SnapshotKey::hq(namespace, id.market()))?
        {
            snapshots.push(snapshot);
        }
    }
    let snapshot = context.owner().metadata().capture(namespace, &snapshots)?;
    context.install_metadata(snapshot.clone())?;
    Ok(snapshot)
}
