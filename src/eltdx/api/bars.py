"""K-line/bar API."""

from __future__ import annotations

from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
import math

from eltdx._bar_time import (
    BAR_TIME_START,
    align_time_bars,
    kline_period_minutes,
)
from eltdx.protocol.constants import MAX_KLINE_PAGE_SIZE
from eltdx.protocol.commands import command_code
from eltdx.protocol.unit import NON_OHLC_PERIOD_ALIASES, normalize_code
from eltdx.transport.native import native_module

from .base import ApiBase, _native_batch_methods


class BarApi(ApiBase):
    def get(
        self,
        code: str | Sequence[str],
        *,
        period: str = "day",
        start: int = 0,
        count: int = 800,
        adjust: str | None = None,
        anchor_date=None,
        kind: str | None = None,
        include_raw: bool = False,
        all_pages: bool = False,
        page_size: int = 800,
        max_pages: int | None = 200,
        batch_size: int | None = None,
        bar_time: str = BAR_TIME_START,
    ):
        """获取 K 线。

        Args:
            bar_time: 时间戳语义。``"start"``（默认）= bar 开始时间（通达信原始，
                上午最后一根 5min 标 ``11:25``、下午第一根标 ``13:00``）；``"end"`` =
                bar 右端点（= 开始 + 周期时长，与 Tushare/同花顺对齐，上午最后一根标
                ``11:30``）。仅对分钟级周期生效；日线及以上不受影响。
        """
        if not isinstance(period, str):
            raise TypeError(f"period must be a string, got {type(period).__name__}")
        # 协议层（unit.rs 的 Period::normalize）把 category 22 映射成历史资金流，
        # 接受 flow / fund_flow / zjlx 三个别名且做 to_lowercase()。这里必须用同一套
        # 别名 + 同样的规范化，否则换个写法就会遗漏检查、继续走 7709 K 线请求。
        if period.strip().lower() in NON_OHLC_PERIOD_ALIASES:
            raise ValueError(
                f"period={period!r} is not OHLC data; "
                "use client.money_flow.history(code, days=...) instead"
            )

        _validate_batch_size(batch_size)
        if not all_pages:
            _validate_page_size(count)
        else:
            _validate_page_size(page_size)
            if max_pages is not None and max_pages <= 0:
                raise ValueError("max_pages must be positive or None")

        if not isinstance(code, str):
            codes = _normalize_codes(code)
            workers = _batch_workers(self._transport, len(codes), batch_size)
            if (
                self._can_native_batch(BarApi, _NATIVE_BAR_BATCH_METHODS, ThreadPoolExecutor)
                and type(all_pages) is bool
                and _native_batch_arguments(
                    period, page_size if all_pages else count, adjust, anchor_date, kind
                )
                and _native_bar_arguments(
                    start, include_raw, max_pages if all_pages else None, bar_time
                )
            ):
                results = self._transport._sdk_batch(
                    "bars", command_code("klines"),
                    [dict(code=item, period=period, start=start,
                          count=page_size if all_pages else count, adjust=adjust,
                          anchor_date=anchor_date, kind=_resolve_kline_kind(item, kind),
                          include_raw=include_raw) for item in codes],
                    workers=workers, collect=all_pages,
                    max_pages=_native_page_limit(max_pages) if all_pages else None,
                    bar_time=bar_time,
                )
                return dict(zip(codes, results))

            def query(item: str):
                return self.get(
                    item,
                    period=period,
                    start=start,
                    count=count,
                    adjust=adjust,
                    anchor_date=anchor_date,
                    kind=kind,
                    include_raw=include_raw,
                    all_pages=all_pages,
                    page_size=page_size,
                    max_pages=max_pages,
                    bar_time=bar_time,
                )

            with self._batch_executor(workers, ThreadPoolExecutor) as executor:
                return native_module().map_batches(executor, codes, query, workers)

        if self._native_services and type(all_pages) is bool and _native_bar_arguments(
            start, include_raw, max_pages if all_pages else None, bar_time
        ):
            return self._transport.sdk_bars(
                command_code("klines"),
                dict(code=code, period=period, start=start,
                     count=page_size if all_pages else count, adjust=adjust,
                     anchor_date=anchor_date, kind=_resolve_kline_kind(code, kind),
                     include_raw=include_raw),
                collect=bool(all_pages),
                max_pages=_native_page_limit(max_pages) if all_pages else None,
                bar_time=bar_time,
            )

        if not all_pages:
            return self._get_page(
                code,
                period=period,
                start=start,
                count=count,
                adjust=adjust,
                anchor_date=anchor_date,
                kind=kind,
                include_raw=include_raw,
                bar_time=bar_time,
            )

        next_start = start
        pages = 0
        first_page = None
        pages_bars = []
        while True:
            page = self._get_page(
                code,
                period=period,
                start=next_start,
                count=page_size,
                adjust=adjust,
                anchor_date=anchor_date,
                kind=kind,
                include_raw=include_raw,
                bar_time=bar_time,
            )
            if not hasattr(page, "bars") or not hasattr(page, "count"):
                return page
            if first_page is None:
                first_page = page
            pages_bars.append(tuple(page.bars))
            pages += 1
            if page.count == 0:
                # Offsets select newest pages first; each page is oldest-first.
                # Reverse pages only, preserving native order within each page.
                bars = tuple(bar for part in reversed(pages_bars) for bar in part)
                return replace(first_page, request_count=len(bars), bars=bars, raw_payload=b"")
            if max_pages is not None and pages >= max_pages:
                raise RuntimeError("bars.get reached max_pages before the server returned an empty page")
            next_start += page.count

    def _get_page(
        self,
        code: str,
        *,
        period: str,
        start: int,
        count: int,
        adjust: str | None,
        anchor_date,
        kind: str | None,
        include_raw: bool,
        bar_time: str = BAR_TIME_START,
    ):
        resolved_kind = _resolve_kline_kind(code, kind)
        page = self._execute(
            "klines",
            code=code,
            period=period,
            start=start,
            count=count,
            adjust=adjust,
            anchor_date=anchor_date,
            kind=resolved_kind,
            include_raw=include_raw,
        )
        # 单页、批量、自动翻页三条路径都经过这里，所以对齐只做一次。
        # 周期用响应里已解析好的 period_raw / period_param_raw，避免重复实现
        # 「周期名 → 编号」映射而与 Rust 侧漂移。
        if bar_time != BAR_TIME_START and hasattr(page, "bars"):
            aligned = align_time_bars(
                list(page.bars),
                delta_minutes=kline_period_minutes(page.period_raw, page.period_param_raw),
                bar_time=bar_time,
                field="time",
            )
            return replace(page, bars=tuple(aligned))
        return page


_NATIVE_BAR_BATCH_METHODS = _native_batch_methods(BarApi)


def _native_batch_arguments(period, count, adjust, anchor_date, kind):
    from datetime import date, datetime

    return (
        type(period) is str
        and type(count) in (int, bool)
        and type(adjust) in (type(None), str)
        and type(anchor_date) in (type(None), str, int, bool, date, datetime)
        and type(kind) in (type(None), str)
    )


def _validate_page_size(value: int) -> None:
    if value <= 0 or value > MAX_KLINE_PAGE_SIZE:
        raise ValueError(f"page size must be between 1 and {MAX_KLINE_PAGE_SIZE}")


def _native_bar_arguments(start, include_raw, max_pages, bar_time) -> bool:
    # Temporary adapter for objects with custom comparison/index/truth methods.
    # Their repeated evaluation used to happen once per wire request. Ordinary
    # builtin arguments take the shared Rust business path, including floats
    # accepted by BarApi's historical max_pages comparison.
    return (
        type(start) in (int, bool)
        and type(include_raw) is bool
        and type(max_pages) in (type(None), int, bool, float)
        and type(bar_time) is str
    )


def _native_page_limit(value) -> int | None:
    if value is None:
        return None
    if type(value) is float:
        if not math.isfinite(value):
            # pages >= nan/+inf was always false in the former loop.
            return None
        value = math.ceil(value)
    # No history can issue more than 65536 nonempty u16-offset pages. A larger
    # caller cap is unreachable; the original next-request range error wins.
    return int(value) if value <= 65536 else None


def _normalize_codes(codes: Sequence[str]) -> list[str]:
    normalized: list[str] = []
    seen: set[str] = set()
    for code in codes:
        full_code = normalize_code(code)
        if full_code not in seen:
            normalized.append(full_code)
            seen.add(full_code)
    if not normalized:
        raise ValueError("codes must not be empty")
    return normalized


def _validate_batch_size(value: int | None) -> None:
    if value is not None and (
        isinstance(value, bool) or not isinstance(value, int) or value <= 0
    ):
        raise ValueError("batch_size must be a positive integer or None")


def _batch_workers(transport, code_count: int, batch_size: int | None) -> int:
    capacity = getattr(transport, "pool_size", 1)
    if isinstance(capacity, bool) or not isinstance(capacity, int) or capacity <= 0:
        capacity = 1
    requested = capacity if batch_size is None else batch_size
    return min(code_count, requested, capacity)


def _resolve_kline_kind(code: str, kind: str | None) -> str:
    """Choose the wire record layout when callers leave kind unspecified."""
    if kind is not None:
        return kind
    full_code = normalize_code(code)
    number = full_code[2:]
    if (
        (
            full_code.startswith("sh")
            and number.startswith(("000", "880", "881", "999"))
        )
        or (full_code.startswith("sz") and number.startswith("399"))
        or (full_code.startswith("bj") and number.startswith("899"))
    ):
        return "index"
    return "stock"
