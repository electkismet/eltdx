"""Verified delisted-security daily K-line API."""

from __future__ import annotations

from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace

from eltdx.protocol.constants import MAX_KLINE_PAGE_SIZE
from eltdx.protocol.commands import command_code
from eltdx.protocol.unit import normalize_code
from eltdx.transport.native import native_module

from .base import ApiBase, _native_batch_methods
from .bars import _batch_workers, _native_bar_arguments, _native_page_limit, _validate_batch_size


class DelistedBarApi(ApiBase):
    """Read unadjusted daily bars through the verified ``0x052B`` command."""

    def get(
        self,
        code: str | Sequence[str],
        *,
        period: str = "day",
        start: int = 0,
        count: int = MAX_KLINE_PAGE_SIZE,
        adjust: str | None = None,
        include_raw: bool = False,
        all_pages: bool = False,
        page_size: int = MAX_KLINE_PAGE_SIZE,
        max_pages: int | None = 200,
        batch_size: int | None = None,
    ):
        _validate_period(period)
        _validate_adjust(adjust)
        _validate_batch_size(batch_size)
        if not all_pages:
            _validate_page_size(count)
        else:
            _validate_page_size(page_size)
            if max_pages is not None and (
                isinstance(max_pages, bool) or not isinstance(max_pages, int) or max_pages <= 0
            ):
                raise ValueError("max_pages must be a positive integer or None")

        if not isinstance(code, str):
            codes = _normalize_codes(code)
            workers = _batch_workers(self._transport, len(codes), batch_size)
            if (
                self._can_native_batch(DelistedBarApi, _NATIVE_DELISTED_BATCH_METHODS, ThreadPoolExecutor)
                and type(all_pages) is bool
                and type(period) is str
                and type(adjust) in (type(None), str)
                and _native_bar_arguments(start, include_raw, max_pages if all_pages else None, "start")
            ):
                results = self._transport._sdk_batch(
                    "bars", command_code("delisted_bars"),
                    [dict(code=item, start=start, count=page_size if all_pages else count,
                          include_raw=include_raw) for item in codes],
                    workers=workers, collect=all_pages,
                    max_pages=_native_page_limit(max_pages) if all_pages else None,
                )
                return dict(zip(codes, results))

            def query(item: str):
                return self.get(
                    item, period=period, start=start, count=count, adjust=adjust,
                    include_raw=include_raw, all_pages=all_pages,
                    page_size=page_size, max_pages=max_pages,
                )

            with self._batch_executor(workers, ThreadPoolExecutor) as executor:
                return native_module().map_batches(executor, codes, query, workers)

        if self._native_services and type(all_pages) is bool and _native_bar_arguments(
            start, include_raw, max_pages if all_pages else None, "start"
        ):
            return self._transport.sdk_bars(
                command_code("delisted_bars"),
                dict(code=code, start=start, count=page_size if all_pages else count,
                     include_raw=include_raw),
                collect=bool(all_pages),
                max_pages=_native_page_limit(max_pages) if all_pages else None,
            )

        if not all_pages:
            return self._get_page(code, start=start, count=count, include_raw=include_raw)

        next_start = start
        pages = 0
        first_page = None
        bars = []
        while True:
            page = self._get_page(
                code, start=next_start, count=page_size, include_raw=include_raw
            )
            if not hasattr(page, "bars") or not hasattr(page, "count"):
                return page
            if first_page is None:
                first_page = page
            bars.extend(page.bars)
            pages += 1
            if page.count == 0:
                bars.sort(key=lambda bar: bar.time)
                return replace(first_page, request_count=len(bars), bars=tuple(bars))
            if max_pages is not None and pages >= max_pages:
                raise RuntimeError(
                    "delisted_bars.get reached max_pages before the server returned an empty page"
                )
            next_start += page.count

    def _get_page(self, code: str, *, start: int, count: int, include_raw: bool):
        return self._execute(
            "delisted_bars",
            code=code,
            start=start,
            count=count,
            include_raw=include_raw,
        )


_NATIVE_DELISTED_BATCH_METHODS = _native_batch_methods(DelistedBarApi)


def _validate_period(value: str) -> None:
    if not isinstance(value, str) or value.strip().lower() not in {"day", "1d", "d", "daily"}:
        raise ValueError("period must be 'day'; 0x052B other periods are not verified")


def _validate_adjust(value: str | None) -> None:
    if value is not None and (
        not isinstance(value, str) or value.strip().lower() not in {"", "none"}
    ):
        raise ValueError("adjust must be None or 'none'; 0x052B adjustment modes are not verified")


def _validate_page_size(value: int) -> None:
    if isinstance(value, bool) or not isinstance(value, int) or not 0 < value <= MAX_KLINE_PAGE_SIZE:
        raise ValueError(f"page size must be between 1 and {MAX_KLINE_PAGE_SIZE}")


def _normalize_codes(codes: Sequence[str]) -> list[str]:
    if not isinstance(codes, Sequence):
        raise ValueError("code must be a string or a sequence of strings")
    normalized: dict[str, None] = {}
    for code in codes:
        if not isinstance(code, str):
            raise ValueError("each code must be a string")
        text = code.strip().lower()
        if len(text) == 7 and text.startswith("t"):
            text = text[1:]
        if not text.isascii():
            raise ValueError(f"invalid code: {code!r}; use ASCII digits 0-9")
        normalized[normalize_code(text)] = None
    if not normalized:
        raise ValueError("codes must not be empty")
    return list(normalized)
