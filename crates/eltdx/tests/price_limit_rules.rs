#![allow(clippy::unwrap_used)]

use eltdx::{price_limits, LimitStatus, Price, TradingDate};

#[test]
fn current_assigned_stock_boards_have_executable_limits() {
    let date = TradingDate::new(2026, 11, 27).unwrap();
    for (code, upper, lower) in [
        ("sh600000", 11.0, 9.0),
        ("sh603960", 11.0, 9.0),
        ("sz300001", 12.0, 8.0),
        ("sz301001", 12.0, 8.0),
        ("sz302001", 12.0, 8.0),
        ("sh688001", 12.0, 8.0),
        ("bj920001", 13.0, 7.0),
    ] {
        let result =
            price_limits::evaluate(&code.parse().unwrap(), date, Some(Price::from_f64(10.0)))
                .unwrap();
        assert_eq!(result.status(), LimitStatus::Normal, "{code}");
        assert_eq!(result.upper().unwrap().as_f64(), upper, "{code}");
        assert_eq!(result.lower().unwrap().as_f64(), lower, "{code}");
        assert!(!result.evidence().is_empty());
    }
}

#[test]
fn limit_prices_round_half_up_to_cents_and_have_at_least_one_tick() {
    let date = TradingDate::new(2026, 11, 27).unwrap();
    for (reference, upper, lower) in [(10.05, 11.06, 9.05), (0.01, 0.02, 0.01)] {
        let result = price_limits::evaluate(
            &"sh600000".parse().unwrap(),
            date,
            Some(Price::from_f64(reference)),
        )
        .unwrap();
        assert_eq!(result.upper().unwrap().as_f64(), upper);
        assert_eq!(result.lower().unwrap().as_f64(), lower);
    }
}

#[test]
fn unsupported_codes_stay_unknown_and_missing_reference_stays_explicit() {
    let date = TradingDate::new(2026, 11, 27).unwrap();
    for code in ["sh000001", "sh880001", concat!("sz", "303001")] {
        let result =
            price_limits::evaluate(&code.parse().unwrap(), date, Some(Price::from_f64(10.0)))
                .unwrap();
        assert_eq!(result.status(), LimitStatus::UnknownRule, "{code}");
        assert!(result.upper().is_none());
    }
    let missing = price_limits::evaluate(&"sh600000".parse().unwrap(), date, None).unwrap();
    assert_eq!(missing.status(), LimitStatus::MissingReference);
}

#[test]
fn historical_st_dates_and_listing_windows_are_explicit() {
    let reference = Some(Price::from_f64(10.0));
    let id = "sh600000".parse().unwrap();
    for (date, upper) in [
        (TradingDate::new(2026, 7, 5).unwrap(), 10.5),
        (TradingDate::new(2026, 7, 6).unwrap(), 11.0),
    ] {
        let result = price_limits::evaluate_with_context(
            &id,
            date,
            reference,
            Some("*ST example"),
            Some(100),
        )
        .unwrap();
        assert_eq!(result.upper().unwrap().as_f64(), upper);
    }
    let date = TradingDate::new(2026, 11, 27).unwrap();
    for (code, days, status) in [
        ("sh600000", 5, LimitStatus::NoPriceLimit),
        ("sh600000", 6, LimitStatus::Normal),
        ("sz300001", 5, LimitStatus::NoPriceLimit),
        ("sh688001", 5, LimitStatus::NoPriceLimit),
        ("bj920001", 1, LimitStatus::NoPriceLimit),
        ("bj920001", 2, LimitStatus::Normal),
    ] {
        let result = price_limits::evaluate_with_context(
            &code.parse().unwrap(),
            date,
            reference,
            None,
            Some(days),
        )
        .unwrap();
        assert_eq!(result.status(), status, "{code}/{days}");
    }
}
