"""7709 daily money-flow API."""

from __future__ import annotations

import builtins as _builtins
import json as json
from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from threading import Condition, Lock

from eltdx.exceptions import ConnectionClosedError, TransportError
from eltdx.f10.client import F10Client as _F10Client
from eltdx.models import MoneyFlowBatch, MoneyFlowBlock
from eltdx.models.money_flow import FundFlowRangeSeries
from eltdx.protocol.constants import MAX_KLINE_PAGE_SIZE, TYPE_MONEY_FLOW
from eltdx.protocol.unit import normalize_code, split_code as split_code
from eltdx.transport import PooledSocketTransport, SocketTransport
from eltdx.transport.native import native_module

from .base import ApiBase, _native_batch_methods, _weak_callback


#: 单只标的一次故障转移最多试用的备用主机数（避免新股在几十台主机上全试一遍）。
_MAX_PROBES_PER_CODE = 3
#: 整批预算按前 N 只标的计算：更靠后的票即使全空也不再重试，天然给连接数封顶。
_BUDGET_CODE_CAP = 8


#: 7615 TQLEX 历史资金流向 Entry（``zjlx`` 给 20 日，``zjlx_sj`` 给 3/5/10/20/60 日）。
F10_HISTORY_ENTRY = "CWServ.tdxf10_gg_sj"
#: 服务端接受的历史窗口步长。
HISTORY_DAY_STEPS = (3, 5, 10, 20, 60)
_NATIVE_MONEY_FLOW_EXECUTE = {
    SocketTransport: SocketTransport.execute,
    PooledSocketTransport: PooledSocketTransport.execute,
}
#: 没有 7615 通道时的报错文案。
F10_REQUIRED_MESSAGE = (
    "money_flow.history 需要 7615 F10 通道：请通过 TdxClient 使用，或传入 f10_factory"
)


class _EmptyFailover:
    """单次 ``daily()`` 调用内共享的空数据故障转移状态。

    存在的意义是**给重试次数封顶**：一批 75 只票若每只都在几十台候选主机上逐台重试，
    会开 ``75 × 候选主机数`` 条连接。

    !!! warning "封顶口径：按「次数」封顶，不按「结论」封顶"
        「某台主机对这只票返回空」是**标级**事实，推不出「它对别的票也返回空」。
        早期实现用一个 ``settled`` 布尔量表达「本轮已探完」，于是首只股票（新股、
        停牌）在所有候选主机上都空时，整批剩下的股票**连备用主机都不再试** —— 直接漏数据。
        改成按主机记账也不对：h2 对票 A 空不代表对票 B 空，第二只票照样会被跳过。

        现在的封顶是**次数预算**：

        * 每只票最多试 ``_MAX_PROBES_PER_CODE`` 台（``probes_left`` 为全局预算，
          ``cursor`` 让每只票的起点轮转，避免所有票都去死磕同一台主机）；
        * 预算耗尽后不再重试，直接返回空响应。

        这样「重试次数有上界」和「不因个别标的为空而漏掉其它标的的数据」同时成立。

    ``lock`` 保护预算和探测游标，网络请求在锁外执行。
    """

    __slots__ = ("lock", "transport", "host", "probes_left", "cursor", "inflight", "generation", "epoch")

    def __init__(self, budget: int) -> None:
        self.lock = Lock()
        self.transport = None
        self.host: str | None = None
        self.probes_left = budget
        self.cursor = 0
        self.inflight = 0
        self.generation = None
        self.epoch = None

    def take(self) -> bool:
        """原子地取一个探测配额；返回 ``False`` 表示预算已耗尽。"""

        if self.probes_left <= 0:
            return False
        self.probes_left -= 1
        return True


class MoneyFlowApi(ApiBase):
    """Read the latest daily money-flow records.

    Args:
        transport: 主 transport。
        transport_factory: 可选，无参调用时返回资金流直连池；带 ``host`` 调用时返回
            只连该主机的临时池（用于空数据故障转移）。以弱引用保存，避免子服务与
            ``TdxClient`` 互持形成引用环。
        candidate_hosts: 空数据时按顺序尝试的主机（已按延迟排好序）。
    """

    def __init__(
        self,
        transport,
        *,
        transport_factory=None,
        f10_factory=None,
        candidate_hosts: Sequence[str] = (),
        native_services: bool = False,
    ) -> None:
        super().__init__(transport, native_services=native_services)
        self._transport_factory = _weak_callback(transport_factory)
        self._f10_factory = _weak_callback(f10_factory)
        self._candidate_hosts = tuple(candidate_hosts)
        self._dedicated_transport = None
        self._preferred_transport = None
        self._preferred_host: str | None = None
        self._transport_lock = Lock()
        self._transport_ready = Condition(self._transport_lock)
        self._transport_generation = 0
        self._transport_opening = None
        self._transport_leases = {}
        self._probe_generations = {}
        self._probe_transports = {}
        self._closed_probes = set()

    def _resolve_transport_factory(self):
        """解析 ``transport_factory`` 弱引用；回调已随 client 回收时返回 ``None``。"""

        if self._transport_factory is None:
            return None
        return self._transport_factory()

    def _resolve_f10(self):
        """解析并调用 ``f10_factory`` 弱引用，返回 7615 F10 客户端。

        未接线（或回调已随持有者回收）时抛 ``RuntimeError``：``history()`` 没有
        7709 退路，宁可显式报错也不静默返回空数据。
        """

        factory = self._f10_factory() if self._f10_factory is not None else None
        if factory is None:
            raise RuntimeError(F10_REQUIRED_MESSAGE)
        return factory()

    def _active_transport(self):
        with self._transport_lock:
            requested_generation = self._transport_generation
        factory = self._resolve_transport_factory()
        while True:
            with self._transport_ready:
                if requested_generation != self._transport_generation:
                    raise ConnectionClosedError("money-flow transport closed during initialization")
                if self._preferred_transport is not None:
                    return self._preferred_transport
                if factory is None:
                    return self._transport
                if self._dedicated_transport is not None:
                    return self._dedicated_transport
                if self._transport_opening is not None:
                    self._transport_ready.wait()
                    continue
                generation = self._transport_generation
                self._transport_opening = generation
            try:
                transport = factory()
            except BaseException:
                with self._transport_ready:
                    if self._transport_opening == generation:
                        self._transport_opening = None
                    self._transport_ready.notify_all()
                raise
            with self._transport_ready:
                if self._transport_opening == generation:
                    self._transport_opening = None
                self._transport_ready.notify_all()
                if generation == self._transport_generation:
                    self._dedicated_transport = transport
                    return transport
            _close_quietly(transport)
            raise ConnectionClosedError("money-flow transport closed during initialization")

    @contextmanager
    def _lease_transport(self, transport, generation):
        with self._transport_lock:
            acquired = generation is None or generation == self._transport_generation
            if acquired:
                identity = id(transport)
                self._transport_leases[identity] = self._transport_leases.get(identity, 0) + 1
        try:
            yield transport if acquired else None
        finally:
            if acquired:
                with self._transport_lock:
                    remaining = self._transport_leases[identity] - 1
                    if remaining:
                        self._transport_leases[identity] = remaining
                    else:
                        del self._transport_leases[identity]

    def close(self) -> None:
        closing = {}
        with self._transport_ready:
            self._transport_generation += 1
            for transport in (self._dedicated_transport, self._preferred_transport):
                if transport is None:
                    continue
                identity = id(transport)
                closing[identity] = transport
            for identity, transport in self._probe_transports.items():
                if identity not in self._closed_probes:
                    closing[identity] = transport
                    self._closed_probes.add(identity)
            self._dedicated_transport = None
            self._preferred_transport = None
            self._preferred_host = None
            self._transport_opening = None
            self._transport_ready.notify_all()
        failure = None
        for transport in closing.values():
            try:
                transport.close()
            except BaseException as error:
                if failure is None:
                    failure = error
        if failure is not None:
            raise failure

    def _close(self):
        self.close()

    def daily(
        self,
        code: str | Sequence[str],
        *,
        include_raw: bool = False,
        batch_size: int = 75,
    ):
        _validate_batch_size(batch_size)
        if isinstance(code, str):
            failover = _EmptyFailover(_MAX_PROBES_PER_CODE)
            with self._transport_lock:
                failover.epoch = self._transport_generation
            return self._single(code, include_raw=include_raw, failover=failover)

        codes = [normalize_code(item) for item in code]
        if not codes:
            raise ValueError("codes must not be empty")
        workers = _batch_workers(self._transport, len(codes), batch_size)
        # 整批共享一个**次数预算**：重试总数有上界，但绝不因为「第一只票全空」就
        # 认定后续票也不用试备用主机（那是标级事实，不能跨票推广）。
        budget = min(len(codes), _BUDGET_CODE_CAP) * _MAX_PROBES_PER_CODE
        failover = _EmptyFailover(budget)
        with self._transport_lock:
            failover.epoch = self._transport_generation
        if type(include_raw) is bool and self._can_native_batch(
            MoneyFlowApi, _NATIVE_MONEY_FLOW_BATCH_METHODS, ThreadPoolExecutor,
        ):
            transport = self._active_transport()
            if self._can_native_batch(
                MoneyFlowApi, _NATIVE_MONEY_FLOW_BATCH_METHODS, ThreadPoolExecutor,
                transport=transport,
            ):
                with self._lease_transport(transport, failover.epoch) as leased:
                    if leased is None:
                        raise ConnectionClosedError("money-flow request interrupted by close")
                    responses = leased._sdk_batch(
                        "money_flow", TYPE_MONEY_FLOW,
                        [dict(code=item, include_raw=include_raw) for item in codes],
                        workers=_batch_workers(leased, len(codes), batch_size),
                    )
                blocks = []
                for item, response in zip(codes, responses):
                    response = self._finish_daily(item, response, include_raw=include_raw, failover=failover)
                    if isinstance(response, MoneyFlowBlock):
                        blocks.append(response)
                    elif isinstance(response, MoneyFlowBatch):
                        blocks.extend(response.blocks)
                    else:
                        return response
                return MoneyFlowBatch(tuple(blocks))
        with self._batch_executor(workers, ThreadPoolExecutor) as executor:
            custom, response = native_module().map_money_flow(
                executor, codes,
                lambda item: self._single(item, include_raw=include_raw, failover=failover),
                workers, MoneyFlowBlock, MoneyFlowBatch,
            )
            if custom:
                return response
        return MoneyFlowBatch(tuple(response))

    def _single(self, code: str, *, include_raw: bool, failover: _EmptyFailover | None = None):
        with self._transport_lock:
            generation = self._transport_generation
        transport = self._active_transport()
        with self._lease_transport(transport, generation) as leased:
            if leased is None:
                raise ConnectionClosedError("money-flow request interrupted by close")
            response = self._execute_daily(leased, TYPE_MONEY_FLOW,
                                           {"code": code, "include_raw": include_raw})
        return self._finish_daily(code, response, include_raw=include_raw, failover=failover)

    def _finish_daily(self, code, response, *, include_raw, failover):
        blocks = getattr(response, "blocks", None)
        if blocks is None:
            # 形状不是我们认识的批量响应 —— 这**不是**「空数据」，原样返回、不触发故障转移。
            return response
        if len(blocks) == 1:
            return blocks[0]
        if blocks:
            return response
        # 真正的空数据：可能是这台服务器没有该数据（easy_tdx 同款韧性行为）。
        recovered = self._recover_empty(code, include_raw=include_raw, failover=failover)
        return response if recovered is None else recovered

    def history(
        self,
        code: str | Sequence[str],
        *,
        days: int = 60,
        start: int = 0,
        count: int | None = None,
        include_raw: bool = False,
        batch_size: int = 75,
    ):
        """历史日资金流向（7615 TQLEX ``CWServ.tdxf10_gg_sj``）。

        与 :meth:`daily` 是两条独立通道：``daily()`` 走 7709 ``0x0ffc``，只给最近
        若干个交易日、但每个交易日带 16 个原始分档值；本方法走 7615 HTTP 网关，
        用 ``{"Params": ["zjlx_sj", code, str(days), code]}`` 取 ``days`` 日窗口的历史。

        !!! warning "为什么不再用 7709 ``0x052d`` category 22"
            原实现走 K 线命令的 22 号周期，实测 18 台可达主站（普通池 + 资金流向专用池）
            对它一律返回 2 字节 ``0000`` 空 payload，而同一连接上的 ``category=4``（日线）
            正常有数据 —— 这是服务端行为，不是本包的缺陷。真实客户端用的是本方法的
            7615 通道，所以 ``history()`` 不再碰 7709，也不做空数据换台。

        Args:
            days: 服务端窗口步长，只接受 ``3`` / ``5`` / ``10`` / ``20`` / ``60``，
                其它值抛 ``ValueError``。
            start: 客户端切片起点（距最新偏移），``0`` 为最新一条。
            count: 客户端切片条数，``None`` 表示 ``start`` 之后的全部；非空时上限
                ``800``（与 K 线同一页大小）。
            include_raw: 是否保留 ``raw_payload``（网关响应重新序列化后的紧凑 JSON 字节）。
            batch_size: 传入代码序列时的最大并发；实际并发不超过 F10 max_concurrency。

        Returns:
            单只代码返回 :class:`~eltdx.models.money_flow.FundFlowRangeSeries`；代码序列
            返回 ``dict[str, FundFlowRangeSeries]``，键为规范化后的完整代码。

        返回模型的 ``rows`` **原样保留**服务端 ``N00x`` 列（不做语义臆测）：
        ``N001`` 日期、``N002`` 代码、``N003`` 名称、``N004`` 主力净额、
        ``N005`` 超大单净买入、``N006`` 大单净买入、``N007`` 主买净额、
        ``N009`` 上市日期。客户端先完整反转原始回包，再按 ``start/count`` 截取，
        不解析日期重新排序。服务端通常按日期升序返回，因此反转后通常最新在前；
        原始乱序或重复行仍按反转后的来源次序保留。
        """

        _validate_batch_size(batch_size)
        _validate_history_days(days)
        _validate_history_start(start)
        if count is not None:
            _validate_history_count(count)
        if isinstance(code, str):
            return self._single_history(
                code,
                days=days,
                start=start,
                count=count,
                include_raw=include_raw,
            )

        codes = [normalize_code(item) for item in code]
        if not codes:
            raise ValueError("codes must not be empty")
        capacity = 4
        f10 = None
        if self._f10_factory is not None:
            f10 = self._resolve_f10()
            capacity = getattr(f10, "max_concurrency", 4)
        if isinstance(capacity, bool) or not isinstance(capacity, int) or capacity <= 0:
            capacity = 4
        workers = min(len(codes), batch_size, capacity)
        if (type(days) is int and type(start) is int
                and (count is None or type(count) is int)
                and type(include_raw) is bool and self._can_native_history_batch(f10)):
            f10._http_pool.ensure_open()
            if f10._native_history_batch is None:
                f10._native_history_batch = native_module().NativeHistoryBatch(capacity)
            return f10._native_history_batch.run(
                f10, codes, days, start, count, include_raw, workers, globals(),
            )
        with self._batch_executor(workers, ThreadPoolExecutor, capacity=capacity, channel="f10") as executor:
            return native_module().map_batches(
                executor, codes,
                lambda item: self._single_history(
                    item, days=days, start=start, count=count, include_raw=include_raw,
                ),
                workers,
            )

    def _can_native_history_batch(self, f10):
        from eltdx.client import TdxClient, _NATIVE_F10_PROVIDER

        if (type(self) is not MoneyFlowApi or not self._native_services
                or type(f10) is not _F10Client or ThreadPoolExecutor is not _NATIVE_HISTORY_EXECUTOR):
            return False
        if any(
            getattr(getattr(self, name), "__func__", None) is not original
            for name, original in _NATIVE_HISTORY_API_METHODS.items()
        ):
            return False
        factory = self._f10_factory() if self._f10_factory is not None else None
        if (getattr(factory, "__func__", None) is not _NATIVE_F10_PROVIDER
                or type(getattr(factory, "__self__", None)) is not TdxClient):
            return False
        return all(
            getattr(getattr(f10, name), "__func__", None) is original
            for name, original in _NATIVE_HISTORY_F10_METHODS.items()
        ) and all(
            globals().get(name, getattr(_builtins, name, None)) is original
            for name, original in _NATIVE_HISTORY_GLOBALS.items()
        ) and json.dumps is _NATIVE_HISTORY_DUMPS and (
            _NATIVE_HISTORY_F10_SCOPE.get("list", _builtins.list) is _NATIVE_HISTORY_LIST
        )

    def _single_history(
        self,
        code: str,
        *,
        days: int,
        start: int,
        count: int | None,
        include_raw: bool,
    ) -> FundFlowRangeSeries:
        """一次 7615 ``zjlx_sj`` 请求 + 客户端 ``start`` / ``count`` 切片。"""

        return native_module().money_flow_history(
            self, code, days, start, count, include_raw, globals(),
        )

    def _recover_empty(
        self, code: str, *, include_raw: bool, failover: _EmptyFailover | None
    ) -> object | None:
        """空数据时逐台主机重试，返回首个有数据的结果；全都为空则返回 ``None``。

        **关键语义（与 easy_tdx 一致）**：新股 / 真无数据的标的在所有主机上都是空的，
        此时必须**返回空而不是抛错**，否则会把「本来就没数据」误报成故障。所以本方法
        试完可用主机后返回 ``None``，由调用方原样返回那个空响应。

        封顶由 :class:`_EmptyFailover` 的**次数预算**保证（不是「整批只探一轮」的结论），
        因此首只标的全空不会连带让后面的标的跳过备用主机。候选主机按 ``cursor`` 轮转
        起点，避免整批票都去死磕 ``candidate_hosts[0]``。
        """

        # 「回调本身为 None」与「弱引用已解析不出来（client 已回收）」都走同一降级：
        # 不做故障转移，原样返回空响应。
        if (
            failover is None
            or not self._candidate_hosts
            or self._resolve_transport_factory() is None
        ):
            return None
        candidates = self._candidate_hosts
        total = len(candidates)
        with failover.lock:
            selected = failover.transport
            selected_generation = failover.generation
            epoch = failover.epoch
        with self._transport_lock:
            recovery_generation = self._transport_generation if epoch is None else epoch
            if recovery_generation != self._transport_generation:
                return None
        query = self._native_recovery_query if self._native_services else self._query
        if selected is not None:
            with self._lease_transport(selected, selected_generation) as leased:
                if leased is not None:
                    result = query(leased, code, include_raw)
                    if result is not None:
                        return result
        with failover.lock:
            start = (failover.cursor + failover.inflight) % total
            failover.inflight += 1
        try:
            for step in range(min(_MAX_PROBES_PER_CODE, total)):
                with failover.lock:
                    if not failover.take():
                        return None
                    selected_host = failover.host
                with self._transport_lock:
                    if recovery_generation != self._transport_generation:
                        return None
                    preferred_host = self._preferred_host
                    generation = self._transport_generation
                host = candidates[(start + step) % total]
                if host == preferred_host or host == selected_host:
                    continue
                transport = self._open_host_transport(host)
                if transport is None:
                    continue
                with self._transport_lock:
                    current = generation == self._transport_generation
                    if current:
                        self._probe_generations[id(transport)] = generation
                        self._probe_transports[id(transport)] = transport
                if not current:
                    _close_quietly(transport)
                    return None
                adopted = False
                try:
                    try:
                        result = query(transport, code, include_raw)
                    except TransportError:
                        continue
                    if result is not None:
                        adopted = self._adopt(host, transport)
                        if adopted:
                            with failover.lock:
                                failover.transport = transport
                                failover.host = host
                                failover.generation = generation
                        return result
                finally:
                    with self._transport_lock:
                        self._probe_generations.pop(id(transport), None)
                        self._probe_transports.pop(id(transport), None)
                        closed = id(transport) in self._closed_probes
                        self._closed_probes.discard(id(transport))
                    if not adopted and not closed:
                        _close_quietly(transport)
            with failover.lock:
                failover.cursor = (start + 1) % total
            return None
        finally:
            with failover.lock:
                failover.inflight -= 1

    def _adopt(self, host: str, transport) -> bool:
        """记住这台有数据的主机（仅进程内，不落盘；``close()`` 会释放）。

        Returns:
            ``True`` 表示本对象接管了 ``transport``（调用方不要再关它）；
            ``False`` 表示已有首选连接、本连接**未被接管**，调用方必须自行关闭。
        """

        with self._transport_lock:
            if self._probe_generations.get(id(transport), self._transport_generation) != self._transport_generation:
                return False
            if self._preferred_transport is not None:
                return self._preferred_transport is transport
            self._preferred_transport = transport
            self._preferred_host = host
            return True

    def _open_host_transport(self, host: str):
        factory = self._resolve_transport_factory()
        if factory is None:
            return None
        try:
            return factory(host)
        except TransportError:
            return None

    @staticmethod
    def _query(transport, code: str, include_raw: bool) -> object | None:
        """在指定 transport 上查一次；空数据返回 ``None``（供调用方判断换台）。"""

        response = transport.execute(
            TYPE_MONEY_FLOW, {"code": code, "include_raw": include_raw}
        )
        blocks = getattr(response, "blocks", None)
        if blocks is None:
            return None
        if len(blocks) == 1:
            return blocks[0]
        return response if blocks else None

    def _execute_daily(self, transport, command, payload):
        execute = transport.execute
        if (self._native_services and type(transport) in _NATIVE_MONEY_FLOW_EXECUTE
                and getattr(execute, "__func__", None) is _NATIVE_MONEY_FLOW_EXECUTE[type(transport)]):
            execute = transport.sdk_money_flow
        return execute(command, payload)

    def _native_recovery_query(self, transport, code, include_raw):
        query = self._query
        if query is not _ORIGINAL_MONEY_FLOW_QUERY:
            return query(transport, code, include_raw)
        response = self._execute_daily(transport, TYPE_MONEY_FLOW,
                                       {"code": code, "include_raw": include_raw})
        blocks = getattr(response, "blocks", None)
        if blocks is None:
            return None
        if len(blocks) == 1:
            return blocks[0]
        return response if blocks else None


_ORIGINAL_MONEY_FLOW_QUERY = MoneyFlowApi._query
_NATIVE_MONEY_FLOW_BATCH_METHODS = _native_batch_methods(MoneyFlowApi)
_NATIVE_HISTORY_EXECUTOR = ThreadPoolExecutor
_NATIVE_HISTORY_DUMPS = json.dumps
_NATIVE_HISTORY_API_METHODS = {
    name: getattr(MoneyFlowApi, name)
    for name in ("history", "_single_history", "_resolve_f10", "_can_native_history_batch")
}
_NATIVE_HISTORY_F10_METHODS = {
    name: getattr(_F10Client, name) for name in ("params", "call", "_post")
}
_NATIVE_HISTORY_F10_SCOPE = _F10Client.call.__globals__
_NATIVE_HISTORY_LIST = _builtins.list
_NATIVE_HISTORY_GLOBALS = {
    "json": json, "split_code": split_code, "FundFlowRangeSeries": FundFlowRangeSeries,
    "normalize_code": normalize_code,
    "F10_HISTORY_ENTRY": F10_HISTORY_ENTRY,
    "str": _builtins.str, "tuple": _builtins.tuple, "reversed": _builtins.reversed,
}


def _close_quietly(transport) -> None:
    try:
        transport.close()
    except Exception:  # noqa: BLE001 - 尽力而为的清理，不能掩盖真正的查询结果
        pass


def _validate_batch_size(value: int) -> None:
    if isinstance(value, bool) or not isinstance(value, int) or value <= 0:
        raise ValueError("batch_size must be a positive integer")


def _batch_workers(transport, code_count: int, batch_size: int) -> int:
    capacity = getattr(transport, "pool_size", 1)
    if isinstance(capacity, bool) or not isinstance(capacity, int) or capacity <= 0:
        capacity = 1
    return min(code_count, batch_size, capacity)

def _validate_history_count(value: int) -> None:
    if isinstance(value, bool) or not isinstance(value, int) or not 1 <= value <= MAX_KLINE_PAGE_SIZE:
        raise ValueError(f"count must be between 1 and {MAX_KLINE_PAGE_SIZE}")


def _validate_history_days(value: int) -> None:
    steps = ", ".join(str(step) for step in HISTORY_DAY_STEPS)
    if isinstance(value, bool) or not isinstance(value, int) or value not in HISTORY_DAY_STEPS:
        raise ValueError(f"days must be one of: {steps}")


def _validate_history_start(value: int) -> None:
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise ValueError("start must be a non-negative integer")
