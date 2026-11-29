//! Eleven EX request/response codecs. No I/O, retries or implicit pagination.
//! Layout authority: src/eltdx/ex/commands at the T24 review baseline.
use super::{models::*, protocol, query::*, time};
use crate::types::{Diagnostic, EnrichmentStatus};
use crate::{RawPolicy, Result};
use bytes::Bytes;
use encoding_rs::GBK;

#[derive(Clone, Debug)]
pub struct Request {
    command: u16,
    wire: Bytes,
}
impl Request {
    pub const fn command(&self) -> u16 {
        self.command
    }
    pub fn wire(&self) -> &Bytes {
        &self.wire
    }
}
fn request(header: [u8; 12], data: &[u8]) -> Request {
    let command = u16::from_le_bytes([header[10], header[11]]);
    let mut wire = Vec::with_capacity(12 + data.len());
    wire.extend_from_slice(&header);
    wire.extend_from_slice(data);
    Request {
        command,
        wire: wire.into(),
    }
}
fn identity(id: &ExInstrumentId) -> Vec<u8> {
    let mut body = Vec::with_capacity(10);
    body.push(id.market().get());
    body.extend_from_slice(&id.code().wire_bytes());
    body
}
pub fn markets_request() -> Request {
    request(super::layout::MARKETS, &[])
}
pub fn instrument_count_request() -> Request {
    request(super::layout::COUNT, &[])
}
pub fn instruments_request(query: &InstrumentsQuery) -> Request {
    let mut body = query.start().to_le_bytes().to_vec();
    body.extend_from_slice(&query.count().get().to_le_bytes());
    request(super::layout::INFO, &body)
}
pub fn quote_request(query: &QuoteQuery) -> Request {
    request(super::layout::QUOTE, &identity(query.id()))
}
pub fn quote_list_request(query: &QuoteListQuery) -> Request {
    // Category affects response interpretation, not the source request layout.
    let mut body = vec![query.market().get(), 0, 0];
    body.extend_from_slice(&query.start().to_le_bytes());
    body.extend_from_slice(&query.count().get().to_le_bytes());
    body.extend_from_slice(&1_u16.to_le_bytes());
    request(super::layout::QUOTES, &body)
}
pub fn bars_request(query: &BarsQuery) -> Request {
    let mut body = identity(query.id());
    body.extend_from_slice(&query.period().wire().to_le_bytes());
    body.extend_from_slice(&1_u16.to_le_bytes());
    body.extend_from_slice(&query.start().to_le_bytes());
    body.extend_from_slice(&query.count().get().to_le_bytes());
    request(super::layout::BARS, &body)
}
pub fn bars_range_request(
    query: &BarsRangeQuery,
    sequence: &super::frame::SequenceLease<'_>,
) -> Request {
    let mut body = identity(query.id());
    body.extend_from_slice(&7_u16.to_le_bytes());
    body.extend_from_slice(&encode_date(query.start_date()).to_le_bytes());
    body.extend_from_slice(&encode_date(query.end_date()).to_le_bytes());
    let mut header = super::layout::RANGE;
    header[1] = sequence.sequence();
    request(header, &body)
}
pub fn minutes_request(query: &MinutesQuery) -> Request {
    request(super::layout::MINUTE, &identity(query.id()))
}
pub fn history_minutes_request(query: &HistoryMinutesQuery) -> Request {
    let mut body = encode_date(query.date()).to_le_bytes().to_vec();
    body.extend_from_slice(&identity(query.id()));
    request(super::layout::HISTORY_MINUTE, &body)
}
pub fn transactions_request(query: &TransactionsQuery) -> Request {
    let mut body = identity(query.id());
    body.extend_from_slice(&query.start().to_le_bytes());
    body.extend_from_slice(&query.count().get().to_le_bytes());
    request(super::layout::TRANSACTIONS, &body)
}
pub fn history_transactions_request(query: &HistoryTransactionsQuery) -> Request {
    let mut body = encode_date(query.date()).to_le_bytes().to_vec();
    body.extend_from_slice(&identity(query.id()));
    body.extend_from_slice(&query.start().to_le_bytes());
    body.extend_from_slice(&query.count().get().to_le_bytes());
    request(super::layout::HISTORY_TRANSACTIONS, &body)
}

fn slice(data: &[u8], offset: usize, len: usize) -> Result<&[u8]> {
    if data.len() > super::frame::WIRE_BODY_LIMIT {
        return Err(crate::Error::new(
            crate::ErrorKind::LimitExceeded,
            "EX payload exceeds u16 wire limit",
        )
        .with_context("domain", "ex"));
    }
    data.get(
        offset
            ..offset
                .checked_add(len)
                .ok_or_else(|| protocol("EX offset overflow"))?,
    )
    .ok_or_else(|| protocol("truncated EX payload").with_context("offset", format!("{offset}")))
}
fn u16_at(data: &[u8], offset: usize) -> Result<u16> {
    let b = slice(data, offset, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}
fn u32_at(data: &[u8], offset: usize) -> Result<u32> {
    let b = slice(data, offset, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn float_at(data: &[u8], offset: usize) -> Result<WireFloat> {
    Ok(WireFloat::from_bits(u32_at(data, offset)?))
}
fn array<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    slice(data, offset, N)?
        .try_into()
        .map_err(|_| protocol("EX fixed record length mismatch"))
}
fn counted(data: &[u8], header: usize, count_offset: usize, width: usize) -> Result<u16> {
    slice(data, 0, header)?;
    let count = u16_at(data, count_offset)?;
    let end = header
        .checked_add(
            usize::from(count)
                .checked_mul(width)
                .ok_or_else(|| protocol("EX row count overflow"))?,
        )
        .ok_or_else(|| protocol("EX row count overflow"))?;
    slice(data, header, end - header)?;
    exact_payload(data, end)?;
    Ok(count)
}
// No independent source documents a trailer for these fixed-width commands.
// Unknown bytes inside a declared record remain preserved by its model; bytes
// beyond that complete layout must not become a successful prefix response.
fn exact_payload(data: &[u8], expected: usize) -> Result<()> {
    if data.len() != expected {
        return Err(
            protocol("EX payload does not match complete command layout")
                .with_context("expected_bytes", format!("{expected}"))
                .with_context("actual_bytes", format!("{}", data.len())),
        );
    }
    Ok(())
}
fn diagnostic(message: &str) -> Diagnostic {
    Diagnostic::new(
        "ex",
        "decode",
        EnrichmentStatus::Unavailable,
        None,
        Some(message.to_owned()),
    )
}
fn text(raw: &[u8], gbk: bool, trim_leading: bool, diagnostics: &mut Vec<Diagnostic>) -> String {
    let mut bytes = raw;
    while bytes.last() == Some(&0) {
        bytes = &bytes[..bytes.len() - 1];
    }
    if trim_leading {
        while bytes.first() == Some(&0) {
            bytes = &bytes[1..];
        }
    }
    let (value, replaced) = if gbk {
        let (value, _, replaced) = GBK.decode(bytes);
        (value.into_owned(), replaced)
    } else {
        let value = String::from_utf8_lossy(bytes);
        let replaced = matches!(&value, std::borrow::Cow::Owned(_));
        (value.into_owned(), replaced)
    };
    if replaced {
        diagnostics.push(diagnostic(if gbk {
            "GBK replacement decoding"
        } else {
            "UTF-8 replacement decoding"
        }));
    }
    value
}
fn response_id(
    raw: [u8; 10],
    gbk: bool,
    trim_leading: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResponseIdentity {
    ResponseIdentity {
        market: ExMarketId::from_wire(raw[0]),
        code: text(&raw[1..], gbk, trim_leading, diagnostics),
        raw,
    }
}
fn finish<T>(value: T, diagnostics: Vec<Diagnostic>, ranges: Vec<(usize, usize)>) -> Decoded<T> {
    Decoded {
        value,
        diagnostics,
        ranges,
        wire_row_count: None,
        response_offset: None,
    }
}
pub fn decode_markets(body: Bytes) -> Result<Decoded<Vec<MarketInfo>>> {
    let count = counted(&body, 2, 0, 64)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut diagnostics = Vec::new();
    let mut ranges = Vec::new();
    for index in 0..usize::from(count) {
        let offset = 2 + index * 64;
        let raw: [u8; 64] = array(&body, offset)?;
        // Source explicitly treats zero category + zero market as padding.
        if raw[0] == 0 && raw[33] == 0 {
            continue;
        }
        rows.push(MarketInfo {
            category: raw[0],
            market: ExMarketId::from_wire(raw[33]),
            name: text(&raw[1..33], true, false, &mut diagnostics),
            short_name: text(&raw[34..36], true, false, &mut diagnostics),
            record_raw: raw,
        });
        ranges.push((offset, offset + 64));
    }
    Ok(finish(rows, diagnostics, ranges).with_wire_page(count, None))
}
pub fn decode_instrument_count(body: Bytes) -> Result<Decoded<u32>> {
    let value = u32_at(&body, 19)?;
    // The data-server variant observed on EX and MAC-EX has an opaque trailer.
    if !(body.len() == 31 && body.starts_with(b"TDX_DS\0")) {
        exact_payload(&body, 23)?;
    }
    Ok(finish(value, Vec::new(), Vec::new()))
}
pub fn decode_instruments(body: Bytes) -> Result<Decoded<Vec<InstrumentInfo>>> {
    let count = counted(&body, 6, 4, 64)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut diagnostics = Vec::new();
    let mut ranges = Vec::new();
    for index in 0..usize::from(count) {
        let offset = 6 + index * 64;
        let raw: [u8; 64] = array(&body, offset)?;
        let mut id = [0; 10];
        id[0] = raw[1];
        id[1..].copy_from_slice(&raw[5..14]);
        rows.push(InstrumentInfo {
            category: raw[0],
            id: response_id(id, true, false, &mut diagnostics),
            name: text(&raw[14..31], true, false, &mut diagnostics),
            desc: text(&raw[31..40], true, false, &mut diagnostics),
            record_raw: raw,
        });
        ranges.push((offset, offset + 64));
    }
    Ok(finish(rows, diagnostics, ranges).with_wire_page(count, Some(u32_at(&body, 0)?)))
}
pub fn decode_quote(body: Bytes, policy: RawPolicy) -> Result<Decoded<Option<Quote>>> {
    // No captured absence marker exists. Even an empty body is not evidence of
    // a missing instrument; keep it a strict protocol error until established.
    slice(&body, 0, 150)?;
    if body.len() != 150 && body.len() != 300 {
        return Err(protocol(
            "EX quote must contain a 150-byte record or a 300-byte extended record",
        )
        .with_context("actual_bytes", body.len().to_string()));
    }
    let mut diagnostics = Vec::new();
    let id = response_id(array(&body, 0)?, false, false, &mut diagnostics);
    let slot = |name: &str, is_float: bool| -> Result<usize> {
        super::layout::QUOTE_FIELDS
            .iter()
            .find(|&&(field, _, kind)| field == name && kind == is_float)
            .map(|&(_, index, _)| usize::from(index))
            .ok_or_else(|| protocol("invalid internal EX quote schema"))
    };
    let float = |name: &str| -> Result<NativeNumber<WireFloat>> {
        Ok(NativeNumber::unknown(float_at(
            &body,
            14 + slot(name, true)? * 4,
        )?))
    };
    let integer = |name: &str| -> Result<NativeNumber<u32>> {
        Ok(NativeNumber::unknown(u32_at(
            &body,
            14 + slot(name, false)? * 4,
        )?))
    };
    let level = |p: &str, v: &str| -> Result<BookLevel> {
        Ok(BookLevel {
            price: float(p)?,
            volume: integer(v)?,
        })
    };
    let mut opaque = vec![Bytes::copy_from_slice(&body[10..14])];
    for slot in [6, 9, 12] {
        opaque.push(Bytes::copy_from_slice(&body[14 + slot * 4..18 + slot * 4]));
    }
    if body.len() > 150 {
        opaque.push(body.slice(150..));
        diagnostics.push(diagnostic(
            "extended quote suffix is retained without interpretation",
        ));
    }
    let quote = Quote {
        id,
        pre_close: float("pre_close")?,
        open: float("open")?,
        high: float("high")?,
        low: float("low")?,
        price: float("price")?,
        kaicang: integer("kaicang")?,
        zongliang: integer("zongliang")?,
        xianliang: integer("xianliang")?,
        neipan: integer("neipan")?,
        waipan: integer("waipan")?,
        chicang: integer("chicang")?,
        bid: [
            level("bid1", "bid_vol1")?,
            level("bid2", "bid_vol2")?,
            level("bid3", "bid_vol3")?,
            level("bid4", "bid_vol4")?,
            level("bid5", "bid_vol5")?,
        ],
        ask: [
            level("ask1", "ask_vol1")?,
            level("ask2", "ask_vol2")?,
            level("ask3", "ask_vol3")?,
            level("ask4", "ask_vol4")?,
            level("ask5", "ask_vol5")?,
        ],
        opaque,
        record_raw: optional_raw(&body, 0, body.len(), policy),
    };
    Ok(finish(Some(quote), diagnostics, vec![(0, body.len())]))
}
pub fn decode_quote_list(
    body: Bytes,
    category: QuoteCategory,
) -> Result<Decoded<Vec<QuoteListRow>>> {
    let count = counted(&body, 2, 0, 300)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut diagnostics = Vec::new();
    let mut ranges = Vec::new();
    let schema = match category {
        QuoteCategory::HongKong => super::layout::HONG_KONG_FIELDS,
        QuoteCategory::Futures => super::layout::FUTURES_FIELDS,
    };
    for index in 0..usize::from(count) {
        let offset = 2 + index * 300;
        let raw: [u8; 300] = array(&body, offset)?;
        let id = response_id(array(&raw, 0)?, true, true, &mut diagnostics);
        let mut fields = Vec::with_capacity(schema.len());
        for &(name, slot, is_float) in schema {
            let bits = u32_at(&raw, 10 + usize::from(slot) * 4)?;
            fields.push(NamedNativeField {
                name,
                slot,
                value: if is_float {
                    NativeValue::Float(WireFloat::from_bits(bits))
                } else {
                    NativeValue::Unsigned(bits)
                },
                meaning: FieldMeaning::unknown(),
            });
        }
        rows.push(QuoteListRow {
            id,
            category,
            fields,
            slot_raw: raw,
        });
        ranges.push((offset, offset + 300));
    }
    Ok(finish(rows, diagnostics, ranges).with_wire_page(count, None))
}
pub fn decode_bars(body: Bytes, query: &BarsQuery, policy: RawPolicy) -> Result<Decoded<Vec<Bar>>> {
    decode_bar_records(
        body,
        20,
        18,
        query.period(),
        query.bar_time(),
        false,
        policy,
    )
}
pub fn decode_bars_range(body: Bytes, policy: RawPolicy) -> Result<Decoded<Vec<Bar>>> {
    decode_bar_records(
        body,
        14,
        12,
        ExPeriod::Minute1,
        BarTime::Start,
        true,
        policy,
    )
}
fn decode_bar_records(
    body: Bytes,
    header: usize,
    count_offset: usize,
    period: ExPeriod,
    alignment: BarTime,
    range: bool,
    policy: RawPolicy,
) -> Result<Decoded<Vec<Bar>>> {
    let count = counted(&body, header, count_offset, 32)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut ranges = Vec::new();
    for index in 0..usize::from(count) {
        let offset = header + index * 32;
        let (clock, source_time, time_source) =
            time::bar_time(array(&body, offset)?, period, alignment)?;
        rows.push(Bar {
            time: clock,
            source_time,
            time_source,
            open: NativeNumber::unknown(float_at(&body, offset + 4)?),
            high: NativeNumber::unknown(float_at(&body, offset + 8)?),
            low: NativeNumber::unknown(float_at(&body, offset + 12)?),
            close: NativeNumber::unknown(float_at(&body, offset + 16)?),
            position_bits: u32_at(&body, offset + 20)?,
            trade: NativeNumber::unknown(u32_at(&body, offset + 24)?),
            last_slot: float_at(&body, offset + 28)?,
            last_slot_source: if range {
                BarLastSlotSource::RangeSettlement
            } else {
                BarLastSlotSource::OrdinaryUninterpreted
            },
            record_raw: optional_raw(&body, offset, offset + 32, policy),
        });
        ranges.push((offset, offset + 32));
    }
    let diagnostics = if period.has_known_calendar_semantics() {
        Vec::new()
    } else {
        vec![diagnostic("unknown explicit wire period: date layout follows the source decoder; time semantics remain unverified")]
    };
    Ok(finish(rows, diagnostics, ranges).with_wire_page(count, None))
}
pub fn decode_minutes(body: Bytes, policy: RawPolicy) -> Result<Decoded<Vec<Minute>>> {
    decode_minute_records(body, 12, 10, policy)
}
pub fn decode_history_minutes(body: Bytes, policy: RawPolicy) -> Result<Decoded<Vec<Minute>>> {
    decode_minute_records(body, 20, 18, policy)
}
fn decode_minute_records(
    body: Bytes,
    header: usize,
    count_offset: usize,
    policy: RawPolicy,
) -> Result<Decoded<Vec<Minute>>> {
    let count = counted(&body, header, count_offset, 18)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut ranges = Vec::new();
    for index in 0..usize::from(count) {
        let offset = header + index * 18;
        let raw_time = u16_at(&body, offset)?;
        rows.push(Minute {
            time: time::time_of_day(raw_time, 0)?,
            raw_time,
            price: NativeNumber::unknown(float_at(&body, offset + 2)?),
            avg_price: NativeNumber::unknown(float_at(&body, offset + 6)?),
            volume: NativeNumber::unknown(u32_at(&body, offset + 10)?),
            open_interest: NativeNumber::unknown(u32_at(&body, offset + 14)?),
            record_raw: optional_raw(&body, offset, offset + 18, policy),
        });
        ranges.push((offset, offset + 18));
    }
    Ok(finish(rows, Vec::new(), ranges).with_wire_page(count, None))
}
pub fn decode_transactions(body: Bytes, policy: RawPolicy) -> Result<Decoded<Vec<Transaction>>> {
    decode_transaction_records(body, policy)
}
pub fn decode_history_transactions(
    body: Bytes,
    policy: RawPolicy,
) -> Result<Decoded<Vec<Transaction>>> {
    decode_transaction_records(body, policy)
}
fn decode_transaction_records(body: Bytes, policy: RawPolicy) -> Result<Decoded<Vec<Transaction>>> {
    let count = counted(&body, 16, 14, 16)?;
    let mut rows = Vec::with_capacity(usize::from(count));
    let mut ranges = Vec::new();
    let mut diagnostics = Vec::new();
    for index in 0..usize::from(count) {
        let offset = 16 + index * 16;
        let raw_time = u16_at(&body, offset)?;
        let direction = u16_at(&body, offset + 14)?;
        let raw_second = direction % 10000;
        let clock = match time::time_of_day(raw_time, raw_second) {
            Ok(clock) => clock,
            Err(_) if raw_time < 24 * 60 && raw_second > 59 => {
                diagnostics.push(diagnostic(&format!(
                    "transaction at offset {offset} has unknown subminute precision: direction_raw={direction}, raw_seconds={raw_second}; clock is minute-aligned"
                )));
                time::time_of_day(raw_time, 0)?
            }
            Err(error) => {
                return Err(error
                    .with_context("direction_raw", format!("{direction}"))
                    .with_context("offset", format!("{offset}")))
            }
        };
        rows.push(Transaction {
            time: clock,
            raw_time,
            direction_raw: direction,
            price_raw: NativeNumber::unknown(u32_at(&body, offset + 2)?),
            volume: NativeNumber::unknown(u32_at(&body, offset + 6)?),
            zengcang: NativeNumber::unknown(i32::from_le_bytes(array(&body, offset + 10)?)),
            nature: direction / 10000,
            record_raw: optional_raw(&body, offset, offset + 16, policy),
        });
        ranges.push((offset, offset + 16));
    }
    Ok(finish(rows, diagnostics, ranges).with_wire_page(count, None))
}
