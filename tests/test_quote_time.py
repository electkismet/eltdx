"""Clock decoding on all public HQ quote models."""

from dataclasses import fields
from datetime import date, datetime, time

import pytest

from eltdx.models.quote import (
    CategoryQuoteRecord,
    LegacyQuote,
    QuoteRefreshRecord,
    QuoteSnapshot,
)
from eltdx.serialization import to_jsonable


@pytest.mark.parametrize(
    "model,field",
    [
        (QuoteSnapshot, "time_raw"),
        (LegacyQuote, "server_time_raw"),
        (CategoryQuoteRecord, "server_time_raw"),
        (QuoteRefreshRecord, "update_time_raw"),
    ],
)
@pytest.mark.parametrize(
    "raw,expected",
    [
        (15329131, time(15, 32, 54, 786000)),
        (9599999, time(9, 59, 59, 994000)),
        (15999999, time(15, 59, 59, 996400)),
        (9300000, time(9, 30)),
        (0, time(0)),
        (-1, None),
        (24000000, None),
    ],
)
def test_quote_clock(model, field, raw, expected):
    if model is QuoteRefreshRecord:
        raw = {
            15329131: 153254,
            9599999: 95959,
            15999999: 155959,
            9300000: 93000,
            24000000: 240000,
        }.get(raw, raw)
        if expected is not None:
            expected = expected.replace(microsecond=0)
    row = model(**{item.name: 0 for item in fields(model)} | {field: raw})
    assert row.quote_time == expected
    assert getattr(row, field) == raw
    printed_clock = repr(expected.isoformat()) if expected is not None else "None"
    printed_field = f"quote_time={printed_clock}"
    assert printed_field in str(row)
    assert printed_field in repr([row])
    assert f"{field}={raw}, {printed_field}" in repr(row)
    actual = row.quote_datetime(date(2026, 12, 10))
    assert actual == (
        datetime.combine(date(2026, 12, 10), expected) if expected is not None else None
    )
    assert to_jsonable(row)["quote_time"] == (
        expected.isoformat() if expected is not None else None
    )


def test_refresh_clock_rejects_invalid_minute_and_second():
    for raw in (96000, 93060, 15329131):
        row = QuoteRefreshRecord(
            **{item.name: 0 for item in fields(QuoteRefreshRecord)}
            | {"update_time_raw": raw}
        )
        assert row.quote_time is None


@pytest.mark.parametrize(
    "model_name,raw_field",
    [("FinancialRecord", "report_date"), ("GbbqRecord", "datetime")],
)
@pytest.mark.parametrize(
    "raw,expected",
    [(20240229, date(2024, 2, 29)), (20260230, None), (0, None), (-1, None)],
)
def test_integer_report_and_capital_dates(model_name, raw_field, raw, expected):
    from eltdx.offline import FinancialRecord, GbbqRecord

    model = {"FinancialRecord": FinancialRecord, "GbbqRecord": GbbqRecord}[model_name]
    row = model(**{item.name: 0 for item in fields(model)} | {raw_field: raw})
    assert row.date == expected
    assert getattr(row, raw_field) == raw
    assert to_jsonable(row)["date"] == (
        expected.isoformat() if expected is not None else None
    )
