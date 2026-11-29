from datetime import date
from types import SimpleNamespace

import pytest

from eltdx.helpers import core, shortline
from eltdx.mac.price_rules import compute_price_limits


@pytest.mark.parametrize("day, ratio", [(date(2026, 7, 3), 5.0), (date(2026, 7, 6), 10.0)])
def test_daily_and_shortline_main_st_use_requested_date(day, ratio):
    assert core._price_limit_ratio("sh600000", "ST sample", day) == ratio
    assert shortline._price_limit_ratio("sh600000", "ST sample", day) == ratio
    row = core._build_daily_price_limit(
        "sh600000", day, date(2026, 7, 2), SimpleNamespace(name="ST sample"), 10.0,
    )
    assert row.limit_ratio_pct == ratio
    assert row.limit_rule == f"st_main_{int(ratio)}pct"
    assert row.limit_up_price == 10.0 * (1 + ratio / 100)


@pytest.mark.parametrize("code, ratio", [("sh688001", 20.0), ("sh689001", 20.0),
                                        ("sz300001", 20.0), ("sz302001", 20.0),
                                        ("bj430001", 30.0)])
def test_shortline_board_rule_precedes_risk_warning(code, ratio):
    assert shortline._price_limit_ratio(code, "*ST sample") == ratio


def test_shortline_historical_chinext_uses_its_dated_rule():
    assert shortline._price_limit_ratio("sz300001", "ST sample", date(2020, 8, 21)) == 5.0
    assert shortline._price_limit_ratio("sz300001", "ST sample", date(2020, 8, 24)) == 20.0


def test_daily_beijing_ipo_window_ends_after_first_trading_day():
    days = SimpleNamespace(normalize=lambda value: value, range=lambda start, end: [start, end])
    assert not core._new_stock_phase(date(2026, 7, 2), date(2026, 7, 3), days, "bj920001")
    days.range = lambda start, end: [start]
    assert core._new_stock_phase(date(2026, 7, 2), date(2026, 7, 2), days, "bj920001")
    row = core._build_daily_price_limit(
        "bj920001", date(2026, 7, 2), None, SimpleNamespace(name="N sample"), 10.0, (), True,
    )
    assert row.limit_status == "no_price_limit"
    assert row.limit_rule == "ipo_first_day"


def test_shortline_status_receives_requested_date():
    quote = SimpleNamespace(pre_close_price=10.0, last_price=11.0, high_price=11.0,
                            buy_levels=[SimpleNamespace(price=11.0, volume=100)])
    assert shortline._limit_status("sh600000", quote, "ST sample", date(2026, 7, 6)) == "sealed"
    assert shortline._limit_status("sh600000", quote, "ST sample", date(2026, 7, 3)) == "touched"


def test_shortline_indicator_passes_market_context_date():
    quote = SimpleNamespace(pre_close_price=10.0, last_price=11.0, high_price=11.0,
                            buy_levels=[SimpleNamespace(price=11.0, volume=100)])
    context = SimpleNamespace(target_trade_date=date(2026, 7, 6),
                              previous_trade_date=date(2026, 7, 3))
    row = shortline._build_indicator(
        "sh600000", quote=quote, security=SimpleNamespace(name="ST sample"),
        recent_daily_bars=[], finance=None, opening_rush=None,
        stats=SimpleNamespace(row=lambda *args: (None, None)), context=context,
    )
    assert row.limit_status == "sealed"


def test_daily_beijing_second_day_uses_regular_rule_through_public_helper():
    class Client(SimpleNamespace):
        pass

    client = Client(workdays=SimpleNamespace(
        normalize=lambda value: value, is_workday=lambda value: True,
        previous_workday=lambda value: date(2026, 7, 2),
        range=lambda start, end: [start, end],
    ))
    helper = core.HelperApi(client)
    helper._security_map = lambda codes: {"bj920001": SimpleNamespace(name="sample")}
    helper._kline_previous_close_map = lambda *args: {"bj920001": (date(2026, 7, 2), 10.0)}
    helper._finance_map = lambda codes: {"bj920001": SimpleNamespace(ipo_date=date(2026, 7, 2))}
    helper._today_capital_change_map = lambda *args: {}
    row = helper.daily_price_limits(["bj920001"], trade_date=date(2026, 7, 3)).rows[0]
    assert row.limit_status == "normal"
    assert (row.limit_up_price, row.limit_down_price) == (13.0, 7.0)


def test_mac_explicit_date_selects_dated_rules_and_preserves_undated_call():
    assert compute_price_limits(1, "600000", "ST sample", 10.0) == (10.5, 9.5)
    assert compute_price_limits(1, "600000", "ST sample", 10.0,
                                trade_date=date(2026, 7, 3)) == (10.5, 9.5)
    assert compute_price_limits(1, "600000", "ST sample", 10.0,
                                trade_date=date(2026, 7, 6)) == (11.0, 9.0)
    assert compute_price_limits(0, "300001", "ST sample", 10.0,
                                trade_date=date(2020, 8, 21)) == (10.5, 9.5)
    assert compute_price_limits(2, "920001", "sample", 10.0, listed_days=2,
                                trade_date=date(2026, 7, 6)) == (13.0, 7.0)


def test_mac_dated_historical_ipo_and_delisting_remain_undetermined():
    assert compute_price_limits(1, "600000", "N sample", 10.0,
                                trade_date=date(2018, 1, 2)) == (None, None)
    assert compute_price_limits(1, "600000", "退市sample", 10.0,
                                trade_date=date(2026, 7, 6)) == (None, None)
