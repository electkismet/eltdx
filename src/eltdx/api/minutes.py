"""Intraday minute-chart API."""

from __future__ import annotations

from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime

from eltdx.protocol.unit import normalize_code
from eltdx.protocol.commands import command_code
from eltdx.transport.native import native_module

from .base import ApiBase, _native_batch_methods


class MinuteApi(ApiBase):
    def today(self, code: str | Sequence[str], *, include_raw: bool = False, batch_size: int | None = None):
        if not isinstance(code, str):
            return self._run_many(
                code, lambda item: self.today(item, include_raw=include_raw), batch_size,
                native=("today_intraday", dict(include_raw=include_raw)),
            )
        return self._query("today_intraday", priced=True, code=code, include_raw=include_raw)

    def history(self, code: str | Sequence[str], trading_date, *, include_raw: bool = False, batch_size: int | None = None):
        if not isinstance(code, str):
            return self._run_many(
                code, lambda item: self.history(item, trading_date, include_raw=include_raw), batch_size,
                native=("historical_intraday", dict(trading_date=trading_date, include_raw=include_raw)),
            )
        return self._query("historical_intraday", priced=True, code=code, trading_date=trading_date, include_raw=include_raw)

    def recent(self, code: str | Sequence[str], trading_date=None, *, include_raw: bool = False, batch_size: int | None = None):
        if not isinstance(code, str):
            return self._run_many(
                code, lambda item: self.recent(item, trading_date, include_raw=include_raw), batch_size,
                native=("recent_intraday", dict(trading_date=trading_date, include_raw=include_raw)),
            )
        return self._query("recent_intraday", priced=True, code=code, trading_date=trading_date, include_raw=include_raw)

    def _query(self, name: str, *, priced: bool, **payload):
        if not self._native_services:
            if priced:
                return self._execute_priced(name, price_codes=[payload["code"]], **payload)
            return self._execute(name, **payload)
        resolver = self._price_resolver() if priced and self._price_resolver is not None else None
        codes = [payload["code"]]
        if resolver is not None:
            resolver(name, None, codes)
        result = self._transport.sdk_minutes(command_code(name), payload)
        if resolver is not None:
            return resolver(name, result, codes)
        return result

    def _run_many(self, codes: Sequence[str], query, batch_size: int | None, *, native=None):
        if batch_size is not None and (isinstance(batch_size, bool) or not isinstance(batch_size, int) or batch_size <= 0):
            raise ValueError("batch_size must be a positive integer or None")
        normalized = []
        seen = set()
        for code in codes:
            value = normalize_code(code)
            if value not in seen:
                normalized.append(value)
                seen.add(value)
        if not normalized:
            raise ValueError("codes must not be empty")
        capacity = getattr(self._transport, "pool_size", 1)
        if not isinstance(capacity, int) or isinstance(capacity, bool) or capacity <= 0:
            capacity = 1
        workers = min(len(normalized), capacity, capacity if batch_size is None else batch_size)
        if native is not None and self._can_native_batch(
            MinuteApi, _NATIVE_MINUTE_BATCH_METHODS, ThreadPoolExecutor,
        ):
            name, payload = native
            compatible, resolver = self._native_batch_resolver()
            if (
                compatible
                and type(payload["include_raw"]) is bool
                and type(payload.get("trading_date")) in (type(None), str, int, bool, date, datetime)
            ):
                if resolver is not None:
                    resolver(name, None, normalized)
                results = self._transport._sdk_batch(
                    "minutes", command_code(name),
                    [dict(payload, code=item) for item in normalized], workers=workers,
                )
                return dict(zip(normalized, results))
        with self._batch_executor(workers, ThreadPoolExecutor) as executor:
            return native_module().map_batches(executor, normalized, query, None)

    def _native_batch_resolver(self):
        resolver = self._price_resolver() if self._price_resolver is not None else None
        if resolver is None:
            return True, None
        from eltdx.client import TdxClient, _NATIVE_PRICE_METHODS
        from .codes import CodeApi, _NATIVE_CODE_BATCH_METHODS

        owner = getattr(resolver, "__self__", None)
        if (
            type(owner) is not TdxClient
            or owner.transport is not self._transport
            or getattr(resolver, "__func__", None) is not _NATIVE_PRICE_METHODS["_normalize_prices"]
            or any(
                getattr(getattr(owner, name), "__func__", None) is not original
                for name, original in _NATIVE_PRICE_METHODS.items()
            )
            or not owner.codes._can_native_batch(CodeApi, _NATIVE_CODE_BATCH_METHODS)
        ):
            return False, resolver
        sink = owner.codes._metadata_sink() if owner.codes._metadata_sink is not None else None
        return (
            getattr(sink, "__self__", None) is owner
            and getattr(sink, "__func__", None) is _NATIVE_PRICE_METHODS["_cache_security_rows"],
            resolver,
        )

    def aux(self, code: str, kind: str | int = "buy_sell_strength", *, include_raw: bool = False):
        return self._query("intraday_aux", priced=False, code=code, kind=kind, include_raw=include_raw)

    def buy_sell_strength(self, code: str, *, include_raw: bool = False):
        """Return the buy/sell commission-strength series with named fields."""
        return self.aux(code, kind="buy_sell_strength", include_raw=include_raw)

    def volume_comparison(self, code: str, *, include_raw: bool = False):
        """Return current versus previous-day cumulative volume fields."""
        return self.aux(code, kind="volume_comparison", include_raw=include_raw)

    def sparkline(self, code: str, *, selector: int = 1, window: int = 20, include_raw: bool = False):
        return self._query("sparkline", priced=False, code=code, selector=selector, window=window, include_raw=include_raw)


_NATIVE_MINUTE_BATCH_METHODS = _native_batch_methods(MinuteApi)
