"""MCP SDK 2 server entry for eltdx."""

from __future__ import annotations

import argparse
import asyncio
import math
import threading
import time
from collections import OrderedDict
from collections.abc import Callable, Iterator, Mapping, Sequence
from contextlib import asynccontextmanager, contextmanager
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import dataclass
from functools import wraps
from pathlib import Path
from threading import Condition, RLock
from typing import Any, TypeVar

from . import __version__
from .client import TdxClient
from .f10 import F10Client, F10Response
from .f10.fields import describe_field_notes, describe_fields
from .hosts import normalize_host
from .http_server import (
    _BlockingCalls,
    _DEFAULT_MAX_CONCURRENT_REQUESTS,
    _REQUEST_CANCELLATION,
    _wait_for_worker,
)
from .protocol.constants import (
    DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
    MAX_CAPITAL_CHANGE_CODES,
    MAX_KLINE_PAGE_SIZE,
    MAX_TRADE_PAGE_SIZE,
)
from .serialization import to_jsonable

_MAX_CODES = 200
_MAX_DEPTH_CODES = 100
_MAX_KLINE_COUNT = MAX_KLINE_PAGE_SIZE
_MAX_TRADE_COUNT = MAX_TRADE_PAGE_SIZE
_MAX_CLIENTS = 16
_MCP_POOL_SIZE = 4
_MACRO_SLOTS = threading.BoundedSemaphore(_MCP_POOL_SIZE)

_DOC_PATHS = {
    "overview": "index.md",
    "api": "API_REFERENCE.md",
    "methods": "METHOD_REFERENCE.md",
    "fields": "FIELD_REFERENCE.md",
    "commands": "COMMANDS_7709.md",
    "f10": "F10_7615.md",
    "helpers": "helpers/README.md",
    "mcp": "MCP.md",
}

_T = TypeVar("_T")


def quote(
    codes: str | Sequence[str], *, timeout: float = 8.0, host: str | None = None
) -> Any:
    """Query quote snapshots."""

    code_list = _validate_codes(codes)
    return _call_once(
        lambda client: client.quotes.get_snapshots(code_list),
        timeout=timeout,
        host=host,
    )


def quote_depth(
    codes: str | Sequence[str], *, timeout: float = 8.0, host: str | None = None
) -> Any:
    """Query five-level quote depth."""

    code_list = _validate_codes(codes, maximum=_MAX_DEPTH_CODES)
    return _call_once(
        lambda client: client.quotes.get_depth(code_list), timeout=timeout, host=host
    )


def kline(
    code: str | Sequence[str],
    *,
    period: str = "day",
    count: int = 120,
    start: int = 0,
    adjust: str | None = None,
    anchor_date: str | int | None = None,
    include_raw: bool = False,
    batch_size: int | None = None,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query one bounded K-line page for one or more securities."""

    count = _bounded_int("count", count, minimum=1, maximum=_MAX_KLINE_COUNT)
    start = _bounded_int("start", start, minimum=0, maximum=0xFFFF)
    batch_size = _optional_bounded_int(
        "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
    )
    code_value = code if isinstance(code, str) else _validate_codes(code)
    return _call_once(
        lambda client: client.bars.get(
            code_value,
            period=period,
            start=start,
            count=count,
            adjust=adjust,
            anchor_date=anchor_date,
            include_raw=include_raw,
            batch_size=batch_size,
        ),
        timeout=timeout,
        host=host,
    )


def capital_changes(
    codes: str | Sequence[str],
    *,
    include_raw: bool = False,
    batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query broad capital-change and corporate-action records."""

    code_list = _validate_codes(codes)
    batch_size = _bounded_int(
        "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
    )
    return _call_once(
        lambda client: client.corporate.capital_changes(
            code_list,
            include_raw=include_raw,
            batch_size=batch_size,
        ),
        timeout=timeout,
        host=host,
    )


def adjustment_factors(
    codes: str | Sequence[str],
    *,
    anchor_date: str | int | None = None,
    start_date: str | int | None = None,
    batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Calculate local adjustment coefficients from capital-change records."""

    code_list = _validate_codes(codes)
    batch_size = _bounded_int(
        "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
    )
    return _call_once(
        lambda client: client.corporate.adjustment_factors(
            code_list,
            anchor_date=anchor_date,
            start_date=start_date,
            batch_size=batch_size,
        ),
        timeout=timeout,
        host=host,
    )


def money_flow(
    codes: str | Sequence[str],
    *,
    include_raw: bool = False,
    batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query recent daily money-flow records for one or more securities."""

    code_list = _validate_codes(codes)
    batch_size = _bounded_int(
        "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
    )
    return _call_once(
        lambda client: client.money_flow.daily(
            code_list,
            include_raw=include_raw,
            batch_size=batch_size,
        ),
        timeout=timeout,
        host=host,
    )


def daily_price_limits(
    codes: str | Sequence[str] | None = None,
    *,
    trade_date: str | int,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Calculate T-day price limits from bars, corporate actions and rules."""

    code_list = None if codes is None else _validate_codes(codes)
    return _call_once(
        lambda client: client.helpers.daily_price_limits(
            code_list, trade_date=trade_date
        ),
        timeout=timeout,
        host=host,
    )


def minute(
    code: str | Sequence[str],
    *,
    trading_date: str | int | None = None,
    include_raw: bool = False,
    batch_size: int | None = None,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query today's hosted data or one historical day's minute series."""

    code_value = code if isinstance(code, str) else _validate_codes(code)
    batch_size = _optional_bounded_int(
        "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
    )
    return _call_once(
        lambda client: (
            client.minutes.today(
                code_value, include_raw=include_raw, batch_size=batch_size
            )
            if trading_date is None
            else client.minutes.history(
                code_value,
                trading_date,
                include_raw=include_raw,
                batch_size=batch_size,
            )
        ),
        timeout=timeout,
        host=host,
    )


def trades(
    code: str | Sequence[str],
    *,
    trading_date: str | int | None = None,
    start: int = 0,
    count: int = 500,
    include_raw: bool = False,
    batch_size: int | None = None,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query one bounded page of today's hosted data or historical trades."""

    start = _bounded_int("start", start, minimum=0, maximum=0xFFFF)
    count = _bounded_int("count", count, minimum=1, maximum=_MAX_TRADE_COUNT)
    code_value = code if isinstance(code, str) else _validate_codes(code)
    batch_size = _optional_bounded_int(
        "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
    )
    return _call_once(
        lambda client: (
            client.trades.today(
                code_value,
                start=start,
                count=count,
                include_raw=include_raw,
                batch_size=batch_size,
            )
            if trading_date is None
            else client.trades.history(
                code_value,
                trading_date,
                start=start,
                count=count,
                include_raw=include_raw,
                batch_size=batch_size,
            )
        ),
        timeout=timeout,
        host=host,
    )


def call_auction(
    code: str,
    *,
    trading_date: str | int | None = None,
    include_raw: bool = False,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Query current or historical call-auction process snapshots."""

    return _call_once(
        lambda client: client.auctions.series(
            code, trading_date, include_raw=include_raw
        ),
        timeout=timeout,
        host=host,
    )


def opening_match_today(
    code: str, *, timeout: float = 8.0, host: str | None = None
) -> Any:
    return _call_once(
        lambda client: client.trades.opening_match_today(code),
        timeout=timeout,
        host=host,
    )


def opening_match_history(
    code: str, trading_date: str | int, *, timeout: float = 8.0, host: str | None = None
) -> Any:
    return _call_once(
        lambda client: client.trades.opening_match_history(code, trading_date),
        timeout=timeout,
        host=host,
    )


def auction_data(
    code: str,
    *,
    trading_date: str | int | None = None,
    include_series: bool = True,
    include_snapshot: bool = True,
    include_quote: bool = True,
    pre_close_price: float | None = None,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Return a combined today or historical auction view."""

    return _call_once(
        lambda client: client.helpers.auction_data(
            code,
            trading_date,
            include_series=include_series,
            include_snapshot=include_snapshot,
            include_quote=include_quote,
            pre_close_price=pre_close_price,
        ),
        timeout=timeout,
        host=host,
    )


def stock_profile(
    codes: str | Sequence[str],
    *,
    include_security: bool = True,
    include_finance: bool = True,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Return quote, code-table and finance fields in one table."""

    code_list = _validate_codes(codes)
    return _call_once(
        lambda client: client.helpers.stock_profile_table(
            code_list,
            include_security=include_security,
            include_finance=include_finance,
        ),
        timeout=timeout,
        host=host,
    )


def shortline_indicators(
    codes: str | Sequence[str],
    *,
    stats_path: str = "zhb.zip",
    refresh_stats: bool = False,
    timeout: float = 8.0,
    host: str | None = None,
) -> Any:
    """Return the 21 trading-date-safe shortline indicator fields."""

    code_list = _validate_codes(codes)
    return _call_once(
        lambda client: client.helpers.shortline_indicators(
            code_list,
            stats_path=stats_path,
            refresh_stats=refresh_stats,
        ),
        timeout=timeout,
        host=host,
    )


def stock_topics(code: str, *, timeout: float = 8.0) -> Any:
    """Query all known topics for one stock."""

    return _call_once(
        lambda client: client.helpers.stock_topics(code),
        timeout=timeout,
        host=None,
        connect=False,
    )


def topic_stocks(
    seed_code: str,
    *,
    topic_id: str | int | None = None,
    topic_name: str | None = None,
    sort_by: str = "zdf",
    section: str = "gndbzfsj",
    timeout: float = 8.0,
) -> Any:
    """Query stocks inside one topic."""

    return _call_once(
        lambda client: client.helpers.topic_stocks(
            seed_code,
            topic_id=topic_id,
            topic_name=topic_name,
            sort_by=sort_by,
            section=section,
        ),
        timeout=timeout,
        host=None,
        connect=False,
    )


def company_profile(code: str, *, section: str = "8", timeout: float = 8.0) -> Any:
    """Query an F10 company-profile section."""

    return _call_once(
        lambda client: client.f10.company_profile(code, section=section),
        timeout=timeout,
        host=None,
        connect=False,
    )


def f10_digest(code: str, *, section: str = "tips", page: int = 1, page_size: int = 20, timeout: float = 8.0) -> dict[str, Any]:
    """Query the F10 "latest tips" page (8 sections)."""

    return _call_f10(
        lambda client: client.digest(code, section=section, page=page, page_size=page_size),
        timeout=timeout,
    )


def us_stock_f10(code: str, *, section: str = "profile", timeout: float = 8.0) -> dict[str, Any]:
    """Query US-stock (mgf10) F10: profile / finance / business / rating."""

    sections = {
        "profile": lambda c: c.mg_profile(code),
        "finance": lambda c: c.mg_finance(code),
        "business": lambda c: c.mg_business(code),
        "rating": lambda c: c.mg_rating(code),
        "announcements": lambda c: c.mg_announcements(code),
    }
    if section not in sections:
        raise ValueError(f"unknown section: {section!r}; expected one of: {', '.join(sorted(sections))}")
    return _call_f10(sections[section], timeout=timeout)


def hk_stock_f10(code: str, *, section: str = "profile", timeout: float = 8.0) -> dict[str, Any]:
    """Query HK-stock (hkf10) F10: profile / finance / capital / news."""

    sections = {
        "profile": lambda c: c.hk_profile(code),
        "finance": lambda c: c.hk_finance(code),
        "capital": lambda c: c.hk_capital(code),
        "news": lambda c: c.hk_news(code),
        "capital_flow": lambda c: c.hk_capital_flow(code),
    }
    if section not in sections:
        raise ValueError(f"unknown section: {section!r}; expected one of: {', '.join(sorted(sections))}")
    return _call_f10(sections[section], timeout=timeout)


def bond_f10(code: str, *, kind: str = "convertible", section: str = "profile", timeout: float = 8.0) -> dict[str, Any]:
    """Query bond (zqf10) F10 by bond kind.

    ``kind``: ``convertible`` 可转债 / ``treasury`` 国债 / ``corporate`` 企业债、公司债 /
    ``repo`` 国债回购 / ``exchange`` 可交换债 / ``abs`` ABS。
    ``section``: ``profile`` / ``finance`` / ``rating`` / ``interest`` / ``terms`` / ``announcements``。
    """

    profiles = {
        "convertible": lambda c: c.bond_profile(code),
        "treasury": lambda c: c.gz_profile(code),
        "corporate": lambda c: c.qyz_profile(code),
        "repo": lambda c: c.gzhg_info(code),
        "exchange": lambda c: c.kjhz_profile(code),
        "abs": lambda c: c.zczq_profile(code),
    }
    if kind not in profiles:
        raise ValueError(f"unknown kind: {kind!r}; expected one of: {', '.join(sorted(profiles))}")
    call = profiles[kind]
    if section == "profile":
        pass
    elif section == "finance":
        finance = {
            "convertible": lambda c: c.bond_finance(code),
            "treasury": lambda c: c.gz_finance(code),
            "corporate": lambda c: c.qyz_review(code),
            "exchange": lambda c: c.kjhz_finance(code),
            "abs": lambda c: c.zczq_finance(code),
        }
        call = finance[kind]
    elif section == "rating":
        rating = {
            "convertible": lambda c: c.bond_rating(code),
            "treasury": lambda c: c.gz_rating(code),
            "corporate": lambda c: c.qyz_rating(code),
            "exchange": lambda c: c.kjhz_rating(code),
            "abs": lambda c: c.zczq_rating(code),
        }
        call = rating[kind]
    elif section == "interest":
        interest = {
            "treasury": lambda c: c.gz_interest(code),
            "corporate": lambda c: c.qyz_interest(code),
            "exchange": lambda c: c.kjhz_interest(code),
        }
        call = interest[kind]
    elif section == "terms":
        call = lambda c: c.bond_terms(code)  # noqa: E731
    elif section == "announcements":
        call = lambda c: c.bond_bulletin(code)  # noqa: E731
    else:
        raise ValueError(f"unknown section: {section!r}")
    return _call_f10(call, timeout=timeout)


def industry_f10(industry_code: str, *, section: str = "summary", timeout: float = 8.0) -> dict[str, Any]:
    """Query industry (hyf10) F10 by board code (e.g. 881319 半导体)."""

    sections = {
        "summary": lambda c: c.hy_summary(industry_code, "hqtj"),
        "profile": lambda c: c.hy_profile(industry_code),
        "news": lambda c: c.hy_news(industry_code),
        "members": lambda c: c.hy_members_rank(industry_code, "cwzkpm"),
        "capital_flow": lambda c: c.hy_capital_flow(industry_code),
        "index": lambda c: c.hy_index(industry_code),
    }
    if section not in sections:
        raise ValueError(f"unknown section: {section!r}; expected one of: {', '.join(sorted(sections))}")
    return _call_f10(sections[section], timeout=timeout)


def stock_analysis(code: str, *, section: str = "industry_rank", timeout: float = 8.0) -> dict[str, Any]:
    """Query stock-analysis (ggzp/sdfx) data: industry rank / stage gain / valuation."""

    sections = {
        "industry_rank": lambda c: c.stock_industry_rank(code),
        "stage_gain": lambda c: c.stock_stage_gain(code),
        "main_funds": lambda c: c.stock_main_funds(code),
        "pepb_percentile": lambda c: c.stock_pepb_percentile(code),
        "valuation_percentile": lambda c: c.stock_valuation_percentile(code),
        "history_trend": lambda c: c.stock_history_trend(code),
    }
    if section not in sections:
        raise ValueError(f"unknown section: {section!r}; expected one of: {', '.join(sorted(sections))}")
    return _call_f10(sections[section], timeout=timeout)


def _run_macro(operation, *, timeout: float, lifetime: float, name: str):
    from eltdx.ex.mac_client import MAC_EX_HOSTS, MacExClient

    if not _MACRO_SLOTS.acquire(blocking=False):
        raise RuntimeError("maximum concurrent macro requests reached")
    stopped = threading.Event()
    cancellation = _REQUEST_CANCELLATION.get()
    outcome: Future = Future()

    class MacroClient(MacExClient):
        def connect(self):
            if stopped.is_set():
                raise TimeoutError(f"{name} cancelled")
            super().connect()
            if stopped.is_set():
                raise TimeoutError(f"{name} cancelled")

        def _execute(self, command):
            if stopped.is_set():
                raise TimeoutError(f"{name} cancelled")
            value = super()._execute(command)
            if stopped.is_set():
                raise TimeoutError(f"{name} cancelled")
            return value

    try:
        client = MacroClient(MAC_EX_HOSTS[0], 7727, timeout)
    except BaseException:
        _MACRO_SLOTS.release()
        raise
    cleanup_lock = threading.Lock()

    def close():
        with cleanup_lock:
            client.close()

    def work():
        try:
            try:
                client.connect()
                value = operation(client)
            except BaseException as operation_error:
                try:
                    close()
                except BaseException as cleanup_error:
                    raise RuntimeError(
                        f"{name} failed ({operation_error}) and cleanup failed"
                    ) from cleanup_error
                raise
            close()
            outcome.set_result(value)
        except BaseException as error:
            outcome.set_exception(error)
        finally:
            _MACRO_SLOTS.release()

    worker = threading.Thread(target=work, name=f"eltdx-{name}", daemon=False)
    deadline = time.monotonic() + lifetime
    try:
        worker.start()
    except BaseException:
        _MACRO_SLOTS.release()
        close()
        raise
    while worker.is_alive():
        remaining = deadline - time.monotonic()
        if remaining <= 0 or (cancellation is not None and cancellation.is_set()):
            stopped.set()
            cleanup_error = None
            try:
                close()
            except BaseException as error:
                cleanup_error = error
            worker.join(min(timeout, 5.0) + 1.0)
            if worker.is_alive():
                raise RuntimeError(
                    f"{name} cleanup did not confirm worker exit"
                ) from cleanup_error
            if cleanup_error is not None:
                raise RuntimeError(
                    f"{name} cancellation cleanup failed"
                ) from cleanup_error
            raise TimeoutError(
                f"{name} timed out or was cancelled"
            ) from outcome.exception()
        worker.join(min(remaining, 0.05))
    return outcome.result()


def macro_indicators(timeout: float = 10.0) -> dict[str, Any]:
    """List all macro indicators (market 38, 217 items, 9 categories)."""

    timeout = _validate_timeout(timeout)

    def work(client):
        items = client.macro_indicators()
        return {
            "count": len(items),
            "indicators": [
                {"code": item.name, "category": item.name.partition("_")[0]}
                for item in items
            ],
        }

    return _run_macro(
        work, timeout=timeout, lifetime=timeout + 10, name="macro_indicators"
    )


def macro_data(
    codes: str,
    *,
    period: str = "monthly",
    history: bool = False,
    timeout: float = 10.0,
) -> dict[str, Any]:
    """Query macro indicator values (e.g. "GDP,CPI,PMI,M2").

    ``period``: ``daily`` / ``weekly`` / ``monthly`` / ``quarterly`` / ``yearly``
    (only used when ``history=True``).
    """

    from eltdx.mac.enums import Period

    period_map = {
        "daily": Period.DAILY,
        "weekly": Period.WEEKLY,
        "monthly": Period.MONTHLY,
        "quarterly": Period.QUARTERLY,
        "yearly": Period.YEARLY,
    }
    if period not in period_map:
        raise ValueError(f"unknown period: {period!r}; expected one of: {', '.join(sorted(period_map))}")
    timeout = _validate_timeout(timeout)
    code_list = [code.strip() for code in codes.split(",") if code.strip()]
    if not code_list:
        raise ValueError("codes 不能为空")
    _validate_codes(code_list)
    result: dict[str, Any] = {"quotes": []}

    def work(client):
        for quote in client.macro_quotes(code_list):
            result["quotes"].append(
                {
                    "code": quote.code,
                    "name": quote.name,
                    "latest": quote.fields.get("close"),
                    "previous": quote.fields.get("pre_close"),
                }
            )
        if history:
            result["history"] = {}
            for code in code_list:
                bars = client.macro_kline(code, period_map[period])
                result["history"][code] = [
                    {"date": bar.datetime.date().isoformat(), "value": bar.close}
                    for bar in bars
                ]
        if not result["quotes"]:
            raise ValueError(f"未取到任何宏观指标: {codes!r}")
        return result

    return _run_macro(
        work,
        timeout=timeout,
        lifetime=timeout * (len(code_list) + 2),
        name="macro_data",
    )


def limit_up_down_list(
    start_date: str | int | None = None,
    end_date: str | int | None = None,
    *,
    include_summary: bool = False,
    timeout: float = 8.0,
) -> Any:
    """Query 7615 stock-level limit-up, broken-board and limit-down rows."""

    return _call_f10(
        lambda client: client.limit_up_down_list(
            start_date,
            end_date,
            include_summary=include_summary,
        ),
        timeout=timeout,
    )


def limit_board_ladder(
    start_date: str | int | None = None,
    end_date: str | int | None = None,
    *,
    include_summary: bool = False,
    timeout: float = 8.0,
) -> Any:
    """Compatibility alias for :func:`limit_up_down_list`."""

    return limit_up_down_list(
        start_date,
        end_date,
        include_summary=include_summary,
        timeout=timeout,
    )


def hot_topics(code: str, *, section: str = "zttzbkz", timeout: float = 8.0) -> Any:
    """Query F10 hot-topic detail rows."""

    return _call_once(
        lambda client: client.f10.hot_topics(code, section=section),
        timeout=timeout,
        host=None,
        connect=False,
    )


def finance_report(
    code: str, *, report_type: str = "zcfzb", timeout: float = 8.0
) -> Any:
    """Query an F10 finance report."""

    return _call_once(
        lambda client: client.f10.finance_report(code, report_type=report_type),
        timeout=timeout,
        host=None,
        connect=False,
    )


def company_news(
    code: str,
    *,
    section: str = "gsyj",
    keyword: str = "",
    rating: str | int = "0",
    page: int = 1,
    page_size: int = 20,
    timeout: float = 8.0,
) -> Any:
    """Query a bounded page of F10 company news or research."""

    page = _bounded_int("page", page, minimum=1, maximum=10_000)
    page_size = _bounded_int("page_size", page_size, minimum=1, maximum=100)
    return _call_once(
        lambda client: client.f10.company_news(
            code,
            section=section,
            keyword=keyword,
            rating=rating,
            page=page,
            page_size=page_size,
        ),
        timeout=timeout,
        host=None,
        connect=False,
    )


def docs_index() -> dict[str, str]:
    """Return documentation resource URIs available through MCP."""

    return {
        "overview": "eltdx://docs/overview",
        "API": "eltdx://docs/api",
        "methods": "eltdx://docs/methods",
        "fields": "eltdx://docs/fields",
        "7709_commands": "eltdx://docs/commands",
        "F10": "eltdx://docs/f10",
        "helpers": "eltdx://docs/helpers",
        "MCP": "eltdx://docs/mcp",
    }


@dataclass(slots=True)
class _ClientEntry:
    client: TdxClient
    active_calls: int = 0
    connecting: bool = False
    retiring: bool = False
    failed: bool = False


class _ClientRegistry:
    """Own and reuse TdxClient instances for one MCP server lifespan."""

    def __init__(self, pool_size: int = _MCP_POOL_SIZE) -> None:
        if (
            isinstance(pool_size, bool)
            or not isinstance(pool_size, int)
            or pool_size <= 0
        ):
            raise ValueError("pool_size must be a positive integer")
        self._pool_size = pool_size
        self._clients: OrderedDict[tuple[str | None, float], _ClientEntry] = (
            OrderedDict()
        )
        self._pending_keys: set[tuple[str | None, float]] = set()
        self._constructing_keys: set[tuple[str | None, float]] = set()
        self._lock = RLock()
        self._condition = Condition(self._lock)
        self._closing = False
        self._close_in_progress = False
        self._closed = False

    @contextmanager
    def use(self, *, timeout: float, host: str | None) -> Iterator[TdxClient]:
        key, entry = self._acquire(timeout=timeout, host=host)
        try:
            yield entry.client
        finally:
            self._release(key, entry)

    def _acquire(
        self, *, timeout: float, host: str | None
    ) -> tuple[tuple[str | None, float], _ClientEntry]:
        timeout = _validate_timeout(timeout)
        host = _normalize_host(host)
        key = (host, timeout)
        owns_key = False

        while True:
            victim: tuple[tuple[str | None, float], _ClientEntry] | None = None
            constructing = False

            with self._condition:
                if self._closing or self._closed:
                    if owns_key:
                        self._pending_keys.discard(key)
                        self._condition.notify_all()
                    raise RuntimeError("the eltdx MCP client registry is closing")

                entry = self._clients.get(key)
                if entry is not None:
                    if entry.connecting or entry.retiring:
                        self._condition.wait()
                        continue
                    if entry.failed:
                        entry.retiring = True
                        victim = (key, entry)
                    else:
                        entry.active_calls += 1
                        self._clients.move_to_end(key)
                        return key, entry
                elif key in self._pending_keys and not owns_key:
                    self._condition.wait()
                    continue
                else:
                    if not owns_key:
                        self._pending_keys.add(key)
                        owns_key = True

                if entry is None and len(self._clients) + len(self._constructing_keys) < _MAX_CLIENTS:
                    self._constructing_keys.add(key)
                    constructing = True
                elif entry is None:
                    for victim_key, candidate in self._clients.items():
                        if (
                            candidate.active_calls == 0
                            and not candidate.connecting
                            and not candidate.retiring
                        ):
                            candidate.retiring = True
                            victim = (victim_key, candidate)
                            break
                    if victim is None:
                        self._pending_keys.discard(key)
                        owns_key = False
                        self._condition.notify_all()
                        raise RuntimeError(
                            f"all {_MAX_CLIENTS} eltdx MCP market-data clients are currently in use"
                        )

            if victim is not None:
                victim_key, victim_entry = victim
                try:
                    victim_entry.client.close()
                except BaseException:
                    with self._condition:
                        victim_entry.retiring = False
                        if owns_key:
                            self._pending_keys.discard(key)
                            owns_key = False
                        self._condition.notify_all()
                    raise
                with self._condition:
                    if self._clients.get(victim_key) is victim_entry:
                        self._clients.pop(victim_key)
                    self._condition.notify_all()
                continue

            assert constructing
            # Construction probes hosts; keep that I/O outside the registry lock.
            try:
                client = TdxClient(
                    host=host,
                    timeout=timeout,
                    pool_size=self._pool_size,
                    heartbeat_interval=None,
                )
            except BaseException:
                with self._condition:
                    self._constructing_keys.discard(key)
                    self._pending_keys.discard(key)
                    owns_key = False
                    self._condition.notify_all()
                raise
            with self._condition:
                self._constructing_keys.discard(key)
                owner = _ClientEntry(client=client, active_calls=1, connecting=True)
                self._clients[key] = owner

            try:
                owner.client.connect()
            except BaseException as connect_error:
                try:
                    owner.client.close()
                except BaseException as close_error:
                    with self._condition:
                        owner.active_calls = 0
                        owner.connecting = False
                        owner.failed = True
                        self._pending_keys.discard(key)
                        owns_key = False
                        self._condition.notify_all()
                    raise RuntimeError(
                        "eltdx MCP market-data client connection and cleanup both failed"
                    ) from close_error
                with self._condition:
                    if self._clients.get(key) is owner:
                        self._clients.pop(key)
                    owner.active_calls = 0
                    owner.connecting = False
                    self._pending_keys.discard(key)
                    owns_key = False
                    self._condition.notify_all()
                raise connect_error

            with self._condition:
                owner.connecting = False
                self._pending_keys.discard(key)
                owns_key = False
                if self._closing:
                    owner.active_calls = 0
                    self._condition.notify_all()
                    raise RuntimeError("the eltdx MCP client registry is closing")
                self._condition.notify_all()
                return key, owner

    def _release(self, key: tuple[str | None, float], entry: _ClientEntry) -> None:
        with self._condition:
            if self._clients.get(key) is entry:
                entry.active_calls -= 1
                if entry.active_calls < 0:  # pragma: no cover - internal invariant
                    raise RuntimeError("eltdx MCP client lease count became negative")
                self._clients.move_to_end(key)
            self._condition.notify_all()

    def close(self) -> None:
        with self._condition:
            self._closing = True
            while True:
                if self._closed:
                    return
                if self._close_in_progress or self._constructing_keys or any(
                    entry.active_calls or entry.connecting or entry.retiring
                    for entry in self._clients.values()
                ):
                    self._condition.wait()
                    continue
                self._close_in_progress = True
                clients = list(self._clients.items())
                break

        failures: list[BaseException] = []
        closed: list[tuple[tuple[str | None, float], _ClientEntry]] = []
        for item in clients:
            _, entry = item
            try:
                entry.client.close()
            except BaseException as exc:  # pragma: no cover - defensive shutdown path
                failures.append(exc)
            else:
                closed.append(item)

        with self._condition:
            for key, entry in closed:
                if self._clients.get(key) is entry:
                    self._clients.pop(key)
            self._close_in_progress = False
            self._closed = not self._clients
            self._condition.notify_all()

        if failures:
            raise RuntimeError(
                f"failed to close {len(failures)} eltdx MCP client(s)"
            ) from failures[0]


class _McpTools:
    """MCP-facing tools backed by a shared client registry."""

    def __init__(self, clients: _ClientRegistry) -> None:
        self._clients = clients

    def quote(
        self,
        codes: str | list[str],
        timeout: float = 8.0,
        host: str | None = None,
    ) -> list[dict[str, Any]]:
        """Query quote snapshots for up to 200 securities."""

        code_list = _validate_codes(codes)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(client.quotes.get_snapshots(code_list))

    def codes(
        self,
        market: str = "sh",
        operation: str = "list",
        start: int = 0,
        limit: int = 80,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query a code count or one page. Markets are sh, sz and bj."""

        if market not in ("sh", "sz", "bj"):
            raise ValueError("market must be sh, sz, or bj")
        if operation not in ("count", "list"):
            raise ValueError("operation must be count or list")
        start = _bounded_int("start", start, minimum=0, maximum=0xFFFFFFFF)
        limit = _bounded_int("limit", limit, minimum=1, maximum=1600)
        with self._clients.use(timeout=timeout, host=host) as client:
            if operation == "count":
                return {"market": market, "count": client.codes.count(market)}
            return {
                "market": market,
                "start": start,
                "requested": limit,
                "items": _json(client.codes.list(market, start=start, limit=limit)),
            }

    def quote_depth(
        self,
        codes: str | list[str],
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query native five-level quotes for up to 100 securities."""

        code_list = _validate_codes(codes, maximum=_MAX_DEPTH_CODES)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(client.quotes.get_depth(code_list))

    def kline(
        self,
        code: str | Sequence[str],
        period: str = "day",
        count: int = 120,
        start: int = 0,
        adjust: str | None = None,
        anchor_date: str | int | None = None,
        include_raw: bool = False,
        batch_size: int | None = None,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query one K-line page for one or more securities."""

        count = _bounded_int("count", count, minimum=1, maximum=_MAX_KLINE_COUNT)
        start = _bounded_int("start", start, minimum=0, maximum=0xFFFF)
        batch_size = _optional_bounded_int(
            "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
        )
        code_value = code if isinstance(code, str) else _validate_codes(code)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.bars.get(
                    code_value,
                    period=period,
                    start=start,
                    count=count,
                    adjust=adjust,
                    anchor_date=anchor_date,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
            )

    def capital_changes(
        self,
        codes: str | list[str],
        include_raw: bool = False,
        batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query broad capital-change records for up to 200 securities."""

        code_list = _validate_codes(codes)
        batch_size = _bounded_int(
            "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
        )
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.corporate.capital_changes(
                    code_list,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
            )

    def adjustment_factors(
        self,
        codes: str | list[str],
        anchor_date: str | int | None = None,
        start_date: str | int | None = None,
        batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Calculate local adjustment coefficients for up to 200 securities."""

        code_list = _validate_codes(codes)
        batch_size = _bounded_int(
            "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
        )
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.corporate.adjustment_factors(
                    code_list,
                    anchor_date=anchor_date,
                    start_date=start_date,
                    batch_size=batch_size,
                )
            )

    def money_flow(
        self,
        codes: str | list[str],
        include_raw: bool = False,
        batch_size: int = DEFAULT_CAPITAL_CHANGE_BATCH_SIZE,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query recent daily money-flow records for one or more securities."""

        code_list = _validate_codes(codes)
        batch_size = _bounded_int(
            "batch_size", batch_size, minimum=1, maximum=MAX_CAPITAL_CHANGE_CODES
        )
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.money_flow.daily(
                    code_list,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
            )

    def daily_price_limits(
        self,
        codes: str | list[str] | None = None,
        *,
        trade_date: str | int,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Calculate T-day price limits; trade_date is required."""

        code_list = None if codes is None else _validate_codes(codes)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.helpers.daily_price_limits(
                    code_list, trade_date=trade_date
                )
            )

    def minute(
        self,
        code: str | Sequence[str],
        trading_date: str | int | None = None,
        include_raw: bool = False,
        batch_size: int | None = None,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query today's hosted data or one historical day's minute series."""

        code_value = code if isinstance(code, str) else _validate_codes(code)
        batch_size = _optional_bounded_int(
            "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
        )
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.minutes.today(
                    code_value, include_raw=include_raw, batch_size=batch_size
                )
                if trading_date is None
                else client.minutes.history(
                    code_value,
                    trading_date,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
            )

    def trades(
        self,
        code: str | Sequence[str],
        trading_date: str | int | None = None,
        start: int = 0,
        count: int = 500,
        include_raw: bool = False,
        batch_size: int | None = None,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query one trade page; count is limited to 1800 ticks."""

        start = _bounded_int("start", start, minimum=0, maximum=0xFFFF)
        count = _bounded_int("count", count, minimum=1, maximum=_MAX_TRADE_COUNT)
        code_value = code if isinstance(code, str) else _validate_codes(code)
        batch_size = _optional_bounded_int(
            "batch_size", batch_size, minimum=1, maximum=_MAX_CODES
        )
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.trades.today(
                    code_value,
                    start=start,
                    count=count,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
                if trading_date is None
                else client.trades.history(
                    code_value,
                    trading_date,
                    start=start,
                    count=count,
                    include_raw=include_raw,
                    batch_size=batch_size,
                )
            )

    def call_auction(
        self,
        code: str,
        trading_date: str | int | None = None,
        include_raw: bool = False,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Query current or historical call-auction process snapshots."""

        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.auctions.series(code, trading_date, include_raw=include_raw)
            )

    def opening_match_today(
        self, code: str, timeout: float = 8.0, host: str | None = None
    ) -> dict[str, Any]:
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(client.trades.opening_match_today(code))

    def opening_match_history(
        self,
        code: str,
        trading_date: str | int,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(client.trades.opening_match_history(code, trading_date))

    def auction_data(
        self,
        code: str,
        trading_date: str | int | None = None,
        include_series: bool = True,
        include_snapshot: bool = True,
        include_quote: bool = True,
        pre_close_price: float | None = None,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Return a combined today or historical auction view."""

        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.helpers.auction_data(
                    code,
                    trading_date,
                    include_series=include_series,
                    include_snapshot=include_snapshot,
                    include_quote=include_quote,
                    pre_close_price=pre_close_price,
                )
            )

    def stock_profile(
        self,
        codes: str | list[str],
        include_security: bool = True,
        include_finance: bool = True,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Return quote, code-table and finance fields in one table."""

        code_list = _validate_codes(codes)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.helpers.stock_profile_table(
                    code_list,
                    include_security=include_security,
                    include_finance=include_finance,
                )
            )

    def shortline_indicators(
        self,
        codes: str | list[str],
        stats_path: str = "zhb.zip",
        refresh_stats: bool = False,
        timeout: float = 8.0,
        host: str | None = None,
    ) -> dict[str, Any]:
        """Return the 21 trading-date-safe shortline indicator fields."""

        code_list = _validate_codes(codes)
        with self._clients.use(timeout=timeout, host=host) as client:
            return _json(
                client.helpers.shortline_indicators(
                    code_list,
                    stats_path=stats_path,
                    refresh_stats=refresh_stats,
                )
            )

    def stock_topics(self, code: str, timeout: float = 8.0) -> dict[str, Any]:
        """Query all known topics for one stock."""

        return _call_without_market(
            lambda client: client.helpers.stock_topics(code), timeout=timeout
        )

    def topic_stocks(
        self,
        seed_code: str,
        topic_id: str | int | None = None,
        topic_name: str | None = None,
        sort_by: str = "zdf",
        section: str = "gndbzfsj",
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Query stocks inside one topic."""

        return _call_without_market(
            lambda client: client.helpers.topic_stocks(
                seed_code,
                topic_id=topic_id,
                topic_name=topic_name,
                sort_by=sort_by,
                section=section,
            ),
            timeout=timeout,
        )

    def company_profile(
        self, code: str, section: str = "8", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query an F10 company-profile section."""

        return _call_f10(
            lambda client: client.company_profile(code, section=section),
            timeout=timeout,
        )

    def limit_up_down_list(
        self,
        start_date: str | int | None = None,
        end_date: str | int | None = None,
        include_summary: bool = False,
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Query 7615 stock-level limit-up, broken-board and limit-down rows."""

        return _call_f10(
            lambda client: client.limit_up_down_list(
                start_date,
                end_date,
                include_summary=include_summary,
            ),
            timeout=timeout,
        )

    def limit_board_ladder(
        self,
        start_date: str | int | None = None,
        end_date: str | int | None = None,
        include_summary: bool = False,
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Compatibility alias for :meth:`limit_up_down_list`."""

        return self.limit_up_down_list(
            start_date,
            end_date,
            include_summary=include_summary,
            timeout=timeout,
        )

    def hot_topics(
        self, code: str, section: str = "zttzbkz", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query F10 hot-topic detail rows."""

        return _call_f10(
            lambda client: client.hot_topics(code, section=section), timeout=timeout
        )

    def finance_report(
        self, code: str, report_type: str = "zcfzb", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query an F10 finance report."""

        return _call_f10(
            lambda client: client.finance_report(code, report_type=report_type),
            timeout=timeout,
        )

    def company_news(
        self,
        code: str,
        section: str = "gsyj",
        keyword: str = "",
        rating: str | int = "0",
        page: int = 1,
        page_size: int = 20,
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Query a bounded page of F10 company news or research."""

        page = _bounded_int("page", page, minimum=1, maximum=10_000)
        page_size = _bounded_int("page_size", page_size, minimum=1, maximum=100)
        return _call_f10(
            lambda client: client.company_news(
                code,
                section=section,
                keyword=keyword,
                rating=rating,
                page=page,
                page_size=page_size,
            ),
            timeout=timeout,
        )

    def market_news(
        self, tab: int = 3, page: int = 1, page_size: int = 50, timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query 资讯首页要闻流（tdxi_zxxwsy）。

        tab：1 滚动资讯 / 2 今日焦点 / 3 要闻速递 / 4 正面消息 / 5 负面消息 /
        6 精华集锦 / 7 最新提示 / 9 机构调研。
        """
        page = _bounded_int("page", page, minimum=1, maximum=10_000)
        page_size = _bounded_int("page_size", page_size, minimum=1, maximum=100)
        return _call_f10(
            lambda client: client.market_news(tab, page=page, page_size=page_size),
            timeout=timeout,
        )

    def channel_news(
        self, channel: int, page: int = 1, page_size: int = 50, timeout: float = 8.0
    ) -> dict[str, Any]:
        """按频道号查询资讯栏目新闻（tdxi_zxxwnews），频道号见 ``news_channels``。"""
        page = _bounded_int("page", page, minimum=1, maximum=10_000)
        page_size = _bounded_int("page_size", page_size, minimum=1, maximum=100)
        return _call_f10(
            lambda client: client.channel_news(channel, page=page, page_size=page_size),
            timeout=timeout,
        )

    def news_channels(self) -> list[dict[str, Any]]:
        """返回全部资讯频道（频道号 + 中文名），用于 ``channel_news``。"""
        from .f10.news import NEWS_CHANNEL_LABELS

        return [{"channel": cid, "name": name} for cid, name in sorted(NEWS_CHANNEL_LABELS.items())]
    def docs_index(self) -> dict[str, str]:
        """Return MCP resource URIs for the main eltdx documents."""

        return docs_index()

    # ------------------------------------------------------------------
    # v3.4.7 新增：F10 扩展家族 / 个股分析 / 宏观指标
    #
    # 契约测试（tests/contracts/test_runtime_surfaces_contract.py）按
    # ``_McpTools`` 的方法签名推导 input_schema，因此这里必须提供同名
    # 方法；实现委托给模块级函数，保持单一构造点。
    # ------------------------------------------------------------------

    def f10_digest(
        self,
        code: str,
        section: str = "tips",
        page: int = 1,
        page_size: int = 20,
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Query the F10 "latest tips" page (8 sections)."""

        return f10_digest(
            code, section=section, page=page, page_size=page_size, timeout=timeout
        )

    def us_stock_f10(
        self, code: str, section: str = "profile", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query US-stock (mgf10) F10."""

        return us_stock_f10(code, section=section, timeout=timeout)

    def hk_stock_f10(
        self, code: str, section: str = "profile", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query HK-stock (hkf10) F10."""

        return hk_stock_f10(code, section=section, timeout=timeout)

    def bond_f10(
        self,
        code: str,
        kind: str = "convertible",
        section: str = "profile",
        timeout: float = 8.0,
    ) -> dict[str, Any]:
        """Query bond (zqf10) F10 by bond kind."""

        return bond_f10(code, kind=kind, section=section, timeout=timeout)

    def industry_f10(
        self, industry_code: str, section: str = "summary", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query industry (hyf10) F10 by board code."""

        return industry_f10(industry_code, section=section, timeout=timeout)

    def stock_analysis(
        self, code: str, section: str = "industry_rank", timeout: float = 8.0
    ) -> dict[str, Any]:
        """Query stock-analysis (ggzp/sdfx) data."""

        return stock_analysis(code, section=section, timeout=timeout)

    def macro_indicators(self, timeout: float = 10.0) -> dict[str, Any]:
        """List all macro indicators (market 38)."""

        return macro_indicators(timeout=timeout)

    def macro_data(
        self,
        codes: str,
        period: str = "monthly",
        history: bool = False,
        timeout: float = 10.0,
    ) -> dict[str, Any]:
        """Query macro indicator values."""

        return macro_data(codes, period=period, history=history, timeout=timeout)


def create_mcp_server(
    *,
    max_concurrent_requests: int = _DEFAULT_MAX_CONCURRENT_REQUESTS,
    pool_size: int = _MCP_POOL_SIZE,
):
    """Create the MCP SDK 2 server."""

    try:
        from mcp.server import MCPServer
    except ImportError as exc:  # pragma: no cover - depends on optional package install
        raise RuntimeError(
            "MCP support requires MCP Python SDK 2. Install with: pip install 'eltdx[mcp]'"
        ) from exc

    clients = _ClientRegistry(pool_size=pool_size)
    tools = _McpTools(clients)
    calls = _BlockingCalls(max_concurrent_requests)
    control = ThreadPoolExecutor(max_workers=1, thread_name_prefix="eltdx-mcp-control")

    @asynccontextmanager
    async def lifespan(_server):
        try:
            yield clients
        finally:
            try:
                await calls.close()
            finally:
                try:
                    await _wait_for_worker(
                        asyncio.get_running_loop().run_in_executor(
                            control, clients.close
                        )
                    )
                finally:
                    control.shutdown(wait=True)

    def admitted(function):
        @wraps(function)
        async def invoke(*args, **kwargs):
            return await calls.run(function, *args, **kwargs)

        return invoke

    @wraps(tools.docs_index)
    async def read_index():
        return tools.docs_index()

    server = MCPServer(
        "eltdx",
        title="eltdx A-share data",
        description="TongdaXin 7709 market data and 7615 F10 tools.",
        instructions=(
            "Use full stock codes such as sz000001 or sh600000. "
            "Prefer bounded page tools and request only the data needed."
        ),
        version=__version__,
        lifespan=lifespan,
    )

    registrations = (
        ("eltdx_quote", tools.quote),
        ("eltdx_codes", tools.codes),
        ("eltdx_quote_depth", tools.quote_depth),
        ("eltdx_kline", tools.kline),
        ("eltdx_capital_changes", tools.capital_changes),
        ("eltdx_adjustment_factors", tools.adjustment_factors),
        ("eltdx_money_flow", tools.money_flow),
        ("eltdx_daily_price_limits", tools.daily_price_limits),
        ("eltdx_minute", tools.minute),
        ("eltdx_trades", tools.trades),
        ("eltdx_call_auction", tools.call_auction),
        ("eltdx_opening_match_today", tools.opening_match_today),
        ("eltdx_opening_match_history", tools.opening_match_history),
        ("eltdx_auction_data", tools.auction_data),
        ("eltdx_stock_profile", tools.stock_profile),
        ("eltdx_shortline_indicators", tools.shortline_indicators),
        ("eltdx_stock_topics", tools.stock_topics),
        ("eltdx_topic_stocks", tools.topic_stocks),
        ("eltdx_limit_up_down_list", tools.limit_up_down_list),
        ("eltdx_limit_board_ladder", tools.limit_board_ladder),
        ("eltdx_company_profile", tools.company_profile),
        ("eltdx_f10_digest", tools.f10_digest),
        ("eltdx_us_stock_f10", tools.us_stock_f10),
        ("eltdx_hk_stock_f10", tools.hk_stock_f10),
        ("eltdx_bond_f10", tools.bond_f10),
        ("eltdx_industry_f10", tools.industry_f10),
        ("eltdx_stock_analysis", tools.stock_analysis),
        ("eltdx_macro_indicators", tools.macro_indicators),
        ("eltdx_macro_data", tools.macro_data),
        ("eltdx_hot_topics", tools.hot_topics),
        ("eltdx_finance_report", tools.finance_report),
        ("eltdx_company_news", tools.company_news),
        ("eltdx_market_news", tools.market_news),
        ("eltdx_channel_news", tools.channel_news),
        ("eltdx_news_channels", tools.news_channels),
        ("eltdx_docs_index", tools.docs_index),
    )
    for name, function in registrations:
        server.tool(name=name)(
            read_index if name == "eltdx_docs_index" else admitted(function)
        )

    for name, relative_path in _DOC_PATHS.items():
        server.resource(
            f"eltdx://docs/{name}",
            name=f"eltdx_docs_{name}",
            title=f"eltdx {name} documentation",
            description=f"Bundled eltdx {name} documentation.",
            mime_type="text/markdown",
        )(admitted(_doc_reader(relative_path)))

    return server


def main(argv: Sequence[str] | None = None) -> int:
    """Run the MCP server over stdio."""

    parser = argparse.ArgumentParser(description="Run the eltdx MCP stdio server")
    parser.add_argument(
        "--pool-size",
        type=int,
        default=_MCP_POOL_SIZE,
        help="SDK connections per cached market-data client (default 4)",
    )
    parser.add_argument(
        "--max-concurrent-requests",
        type=int,
        default=_DEFAULT_MAX_CONCURRENT_REQUESTS,
        help="maximum admitted blocking tool/resource calls (default 4)",
    )
    args = parser.parse_args(argv)
    create_mcp_server(
        max_concurrent_requests=args.max_concurrent_requests, pool_size=args.pool_size
    ).run("stdio")
    return 0


def _call_once(
    operation: Callable[[TdxClient], _T],
    *,
    timeout: float,
    host: str | None,
    connect: bool = True,
) -> Any:
    client = _client(timeout=timeout, host=host)
    try:
        if connect:
            client.connect()
        return _json(operation(client))
    finally:
        client.close()


def _call_without_market(
    operation: Callable[[TdxClient], _T], *, timeout: float
) -> Any:
    client = _client(timeout=timeout, host=None)
    try:
        return _json(operation(client))
    finally:
        client.close()


def _call_f10(operation: Callable[[F10Client], _T], *, timeout: float) -> Any:
    return _json(operation(F10Client(timeout=_validate_timeout(timeout))))


def _client(*, timeout: float, host: str | None) -> TdxClient:
    return TdxClient(
        host=_normalize_host(host),
        timeout=_validate_timeout(timeout),
        heartbeat_interval=None,
    )


def _validate_codes(
    codes: str | Sequence[str], *, maximum: int = _MAX_CODES
) -> list[str]:
    if isinstance(codes, str):
        code_list = [codes]
    elif isinstance(codes, Sequence):
        code_list = list(codes)
    else:
        raise TypeError("codes must be a string or a sequence of strings")

    if not code_list:
        raise ValueError("codes must not be empty")
    if len(code_list) > maximum:
        raise ValueError(f"codes accepts at most {maximum} securities per call")
    if any(not isinstance(code, str) or not code.strip() for code in code_list):
        raise ValueError("each security code must be a non-empty string")
    return [code.strip() for code in code_list]


def _validate_timeout(timeout: float) -> float:
    if isinstance(timeout, bool) or not isinstance(timeout, (int, float)):
        raise TypeError("timeout must be a number")
    timeout = float(timeout)
    if not math.isfinite(timeout) or timeout <= 0 or timeout > 120:
        raise ValueError("timeout must be greater than 0 and no more than 120 seconds")
    return timeout


def _normalize_host(host: str | None) -> str | None:
    if host is None:
        return None
    if not isinstance(host, str):
        raise TypeError("host must be a string or None")
    host = host.strip()
    if not host:
        raise ValueError("host must not be empty")
    normalized = normalize_host(host)
    if normalized is None:
        raise ValueError(
            "host must be a hostname or IP address, optionally with a port "
            "(for example '116.205.183.150' or '116.205.183.150:7709'); "
            "the port defaults to 7709"
        )
    return normalized


def _bounded_int(name: str, value: int, *, minimum: int, maximum: int) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError(f"{name} must be an integer")
    if value < minimum or value > maximum:
        raise ValueError(f"{name} must be between {minimum} and {maximum}")
    return value


def _optional_bounded_int(
    name: str,
    value: int | None,
    *,
    minimum: int,
    maximum: int,
) -> int | None:
    if value is None:
        return None
    return _bounded_int(name, value, minimum=minimum, maximum=maximum)


def _doc_reader(relative_path: str) -> Callable[[], str]:
    def read_document() -> str:
        return (_docs_root() / relative_path).read_text(encoding="utf-8")

    read_document.__name__ = f"read_{relative_path.replace('/', '_').replace('.', '_')}"
    return read_document


def _docs_root() -> Path:
    bundled = Path(__file__).resolve().with_name("docs")
    if bundled.is_dir():
        return bundled
    source = Path(__file__).resolve().parents[2] / "docs"
    if source.is_dir():
        return source
    raise FileNotFoundError("the bundled eltdx documentation directory is missing")


def _json(value: Any) -> Any:
    payload = to_jsonable(value)
    if not isinstance(value, F10Response):
        return payload

    metadata = _f10_response_metadata(value)
    for table, table_payload in zip(
        value.result_sets, payload.get("result_sets", []), strict=False
    ):
        fields = _result_set_field_keys(table.columns, table.rows)
        labels, unmapped = describe_fields(
            value.entry, value.request_body, fields, metadata=metadata
        )
        table_payload["field_labels"] = labels
        table_payload["unmapped_fields"] = unmapped
        table_payload["field_notes"] = describe_field_notes(
            value.entry, value.request_body, fields, metadata=metadata
        )
    return payload


def _f10_response_metadata(response: F10Response) -> dict[str, Any]:
    metadata: dict[str, Any] = {}
    for table in response.result_sets:
        for row in table.rows:
            for field in ("rtype", "nhytype", "zqname"):
                if field in row and field not in metadata:
                    metadata[field] = row[field]
    return metadata


def _result_set_field_keys(
    columns: Sequence[str], rows: Sequence[Mapping[str, Any]]
) -> list[str]:
    fields: list[str] = []
    seen: set[str] = set()
    counts: dict[str, int] = {}
    for column in columns:
        count = counts.get(column, 0) + 1
        counts[column] = count
        field = column if count == 1 else f"{column}__{count}"
        if field not in seen:
            fields.append(field)
            seen.add(field)
    for row in rows:
        for field in row:
            if field not in seen:
                fields.append(field)
                seen.add(field)
    return fields


if __name__ == "__main__":
    raise SystemExit(main())
