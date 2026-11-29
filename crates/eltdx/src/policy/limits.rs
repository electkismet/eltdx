//! Dated A-share price limits with explicit listing and security-name context.
use crate::types::{
    LimitDecision, LimitRule, LimitStatus, NumericValue, Ratio, RatioUnit, ValueProvenance,
};
use crate::{Error, ErrorKind, HqMarket, Price, Result, SecurityId, TradingDate};

/// Evaluate the ordinary, established-stock rule for a supported identity.
/// Use `evaluate_with_context` for listing-day exemptions and historical ST
/// names. Code-only calls cannot determine a stock's listing age.
pub fn evaluate(
    id: &SecurityId,
    date: TradingDate,
    reference: Option<Price>,
) -> Result<LimitDecision> {
    evaluate_with_context(id, date, reference, None, None)
}

/// `name` must describe the requested trading date. `listed_days` counts
/// exchange trading days inclusively from the IPO date, with one on debut.
pub fn evaluate_with_context(
    id: &SecurityId,
    date: TradingDate,
    reference: Option<Price>,
    name: Option<&str>,
    listed_days: Option<usize>,
) -> Result<LimitDecision> {
    if listed_days == Some(0) {
        return Err(Error::new(
            ErrorKind::InvalidArgument,
            "listed_days must be at least one",
        ));
    }
    let name = name.map(str::trim).filter(|value| !value.is_empty());
    let day = |year, month, day| TradingDate::new(year, month, day);
    let main = match id.market() {
        HqMarket::Shanghai => ["600", "601", "603", "605"]
            .iter()
            .any(|prefix| id.number().starts_with(prefix)),
        HqMarket::Shenzhen => ["000", "001", "002", "003", "004"]
            .iter()
            .any(|prefix| id.number().starts_with(prefix)),
        HqMarket::Beijing => false,
    };
    let star = id.market() == HqMarket::Shanghai
        && ["688", "689"]
            .iter()
            .any(|prefix| id.number().starts_with(prefix));
    let chinext = id.market() == HqMarket::Shenzhen
        && ["300", "301", "302"]
            .iter()
            .any(|prefix| id.number().starts_with(prefix));
    let beijing = id.market() == HqMarket::Beijing
        && ["43", "83", "87", "88", "92"]
            .iter()
            .any(|prefix| id.number().starts_with(prefix));
    let normalized_name = name.map(str::to_ascii_uppercase);
    if normalized_name.as_deref().is_some_and(|value| {
        value.contains("退市") || value.starts_with('退') || value.ends_with('退')
    }) {
        return Ok(unknown(
            "delisting arrangement requires its dated trading-phase context",
        ));
    }
    let st = normalized_name.as_deref().is_some_and(|value| {
        ["ST", "*ST", "SST", "S*ST"]
            .iter()
            .any(|prefix| value.starts_with(prefix))
    });
    let (rule_id, from, to, ratio, debut_window, evidence) = if star && date >= day(2019, 7, 22)? {
        (
            "star_20pct",
            day(2019, 7, 22)?,
            None,
            0.2,
            5,
            "SSE STAR Market trading rules, 20%; first five trading days exempt",
        )
    } else if chinext && date >= day(2020, 8, 24)? {
        ("chinext_20pct", day(2020, 8, 24)?, None, 0.2, 5, "SZSE ChiNext special trading rules effective 2020-08-24, 20%; IPO first five days exempt")
    } else if beijing && date >= day(2021, 11, 15)? {
        (
            "bse_30pct",
            day(2021, 11, 15)?,
            None,
            0.3,
            1,
            "BSE trading rules, 30%; listing first day exempt",
        )
    } else if main && date >= day(2026, 7, 6)? {
        ("main_10pct", day(2026, 7, 6)?, None, 0.1, 5, "Main-board rules effective 2026-07-06, including risk-warning stocks, 10%; registration IPO first five days exempt")
    } else if main && date >= day(1996, 12, 16)? {
        if name.is_none() {
            return Ok(unknown(
                "historical main-board risk-warning status requires a dated security name",
            ));
        }
        (if st { "st_main_5pct" } else { "main_10pct" }, day(1996, 12, 16)?, Some(day(2026, 7, 5)?), if st { 0.05 } else { 0.1 }, if date >= day(2023, 4, 10)? { 5 } else { 0 }, "Historical SSE/SZSE main board: ordinary 10%, risk-warning 5%; registration IPO exemption from 2023-04-10")
    } else if chinext && date >= day(2009, 10, 30)? {
        if name.is_none() {
            return Ok(unknown(
                "historical ChiNext risk-warning status requires a dated security name",
            ));
        }
        (
            if st {
                "st_chinext_5pct"
            } else {
                "chinext_10pct"
            },
            day(2009, 10, 30)?,
            Some(day(2020, 8, 23)?),
            if st { 0.05 } else { 0.1 },
            0,
            "SZSE ChiNext trading rules before 2020-08-24",
        )
    } else {
        return Ok(unknown(
            "no supported dated A-share board rule for this identity",
        ));
    };
    let named_debut = normalized_name
        .as_deref()
        .is_some_and(|value| value.starts_with('N'));
    if debut_window == 0 && (listed_days == Some(1) || (listed_days.is_none() && named_debut)) {
        return Ok(unknown(
            "pre-registration IPO first-day rule is not supported",
        ));
    }
    let inferred_debut = listed_days.is_none()
        && debut_window > 0
        && normalized_name.as_deref().is_some_and(|value| {
            value.starts_with('N') || (debut_window == 5 && value.starts_with('C'))
        });
    let exempt = listed_days.is_some_and(|days| days > 0 && days <= debut_window) || inferred_debut;
    let rule = LimitRule::Approved {
        id: rule_id.to_owned(),
        effective_from: from,
        effective_to: to,
        ratio: (!exempt).then(|| {
            Ratio::with_provenance(
                NumericValue::F64(ratio),
                RatioUnit::Fraction,
                ValueProvenance::WireRule,
            )
        }),
    };
    let mut sources = vec![
        evidence.to_owned(),
        "A-share price tick 0.01 CNY; round half up, minimum one tick movement".to_owned(),
    ];
    sources.push(match listed_days {
        Some(days) => format!("listing trading day={days}"),
        None if inferred_debut => {
            "listing exemption inferred from exchange N/C name marker".to_owned()
        }
        None => "listing age unavailable; ordinary established-stock rule".to_owned(),
    });
    if exempt {
        return Ok(LimitDecision::new(
            rule,
            LimitStatus::NoPriceLimit,
            None,
            None,
            sources,
        ));
    }
    let Some(reference) =
        reference.filter(|price| price.as_f64().is_finite() && price.as_f64() > 0.0)
    else {
        return Ok(LimitDecision::new(
            rule,
            LimitStatus::MissingReference,
            None,
            None,
            sources,
        ));
    };
    let cents = |value: f64| -> Result<i64> {
        let value = (value * 100.0 + 0.5 + 1e-9).floor();
        if !value.is_finite() || value >= i64::MAX as f64 {
            return Err(Error::new(
                ErrorKind::InvalidArgument,
                "price-limit calculation exceeds supported price range",
            ));
        }
        Ok(value as i64)
    };
    // Restore the decimal carried by an f32 quote without rounding legitimate
    // fractional-cent references (including calculated ex-rights values).
    let reference_value = match reference.value() {
        NumericValue::F32(value) => value.to_string().parse::<f64>().map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                "finite wire price could not be converted to decimal",
            )
            .with_source(error)
        })?,
        _ => reference.as_f64(),
    };
    let reference_cents = cents(reference_value)?;
    let upper = cents(reference_value * (1.0 + ratio))?.max(
        reference_cents
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorKind::InvalidArgument, "price-limit tick overflow"))?,
    );
    let lower = cents(reference_value * (1.0 - ratio))?
        .min(reference_cents.saturating_sub(1))
        .max(1);
    let price = |value| {
        Price::with_value_and_provenance(
            NumericValue::ScaledInteger { value, scale: 2 },
            ValueProvenance::WireRule,
        )
    };
    Ok(LimitDecision::new(
        rule,
        LimitStatus::Normal,
        Some(price(upper)),
        Some(price(lower)),
        sources,
    ))
}

fn unknown(reason: &str) -> LimitDecision {
    LimitDecision::new(
        LimitRule::Unknown {
            reason: reason.to_owned(),
        },
        LimitStatus::UnknownRule,
        None,
        None,
        vec![reason.to_owned()],
    )
}

pub(crate) fn listed_trading_days(
    ipo: Option<TradingDate>,
    date: TradingDate,
    calendar: &[TradingDate],
) -> Option<usize> {
    let ipo = ipo?;
    if date < ipo
        || calendar.first().is_none_or(|first| *first > ipo)
        || calendar.last().is_none_or(|last| *last < date)
    {
        return None;
    }
    Some(calendar.partition_point(|day| *day <= date) - calendar.partition_point(|day| *day < ipo))
}
