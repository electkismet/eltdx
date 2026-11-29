#![allow(clippy::unwrap_used)]

use eltdx::{price_limits, LimitStatus, Price, TradingDate};

#[test]
fn wire_f32_cent_prices_round_using_their_decimal_value() {
    let date = TradingDate::new(2026, 11, 27).unwrap();
    let decision = price_limits::evaluate(
        &"sh600000".parse().unwrap(),
        date,
        Some(Price::from_f32(10.15)),
    )
    .unwrap();
    assert_eq!(decision.upper().unwrap().as_f64(), 11.17);
    assert_eq!(decision.lower().unwrap().as_f64(), 9.14);
}

#[test]
fn fractional_reference_prices_preserve_their_source_precision() {
    let date = TradingDate::new(2026, 11, 27).unwrap();
    for reference in [
        Price::from_f32(1.2345),
        Price::from_f64(1.2345),
        Price::scaled_integer(12345, 4),
    ] {
        let decision =
            price_limits::evaluate(&"sh600000".parse().unwrap(), date, Some(reference)).unwrap();
        assert_eq!(decision.upper().unwrap().as_f64(), 1.36);
        assert_eq!(decision.lower().unwrap().as_f64(), 1.11);
    }
    let decision = price_limits::evaluate(
        &"sh600000".parse().unwrap(),
        date,
        Some(Price::from_f64(10.1499)),
    )
    .unwrap();
    assert_eq!(decision.upper().unwrap().as_f64(), 11.16);
}

#[test]
fn historical_ipo_name_marker_does_not_grant_unsupported_exemption() {
    for (code, date) in [
        ("sh600000", TradingDate::new(2018, 1, 2).unwrap()),
        ("sz300001", TradingDate::new(2019, 1, 2).unwrap()),
    ] {
        let decision = price_limits::evaluate_with_context(
            &code.parse().unwrap(),
            date,
            Some(Price::from_f64(10.0)),
            Some("N sample"),
            None,
        )
        .unwrap();
        assert_eq!(decision.status(), LimitStatus::UnknownRule);
        assert!(decision.upper().is_none());
        assert!(decision.lower().is_none());
    }
}

#[test]
fn delisting_name_requires_trading_phase_context() {
    for name in ["*ST 退市样本", "退市样本", "样本退"] {
        let decision = price_limits::evaluate_with_context(
            &"sh600000".parse().unwrap(),
            TradingDate::new(2026, 11, 27).unwrap(),
            Some(Price::from_f64(10.0)),
            Some(name),
            Some(100),
        )
        .unwrap();
        assert_eq!(decision.status(), LimitStatus::UnknownRule);
    }
}

#[test]
fn blank_historical_names_keep_risk_warning_status_unknown() {
    for name in ["", "  \t"] {
        let decision = price_limits::evaluate_with_context(
            &"sh600000".parse().unwrap(),
            TradingDate::new(2026, 7, 3).unwrap(),
            Some(Price::from_f64(10.0)),
            Some(name),
            Some(100),
        )
        .unwrap();
        assert_eq!(decision.status(), LimitStatus::UnknownRule);
    }
}

#[test]
fn zero_listed_days_is_rejected() {
    let error = price_limits::evaluate_with_context(
        &"sh600000".parse().unwrap(),
        TradingDate::new(2026, 11, 27).unwrap(),
        Some(Price::from_f64(10.0)),
        None,
        Some(0),
    )
    .unwrap_err();
    assert_eq!(error.kind(), eltdx::ErrorKind::InvalidArgument);
}
