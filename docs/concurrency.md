# 并发与速度配置

Python 与 Rust 的普通行情连接池默认都为 1。F10 HTTP 并发独立配置，默认上限为 4。需要并发查询多只证券时，使用列表接口或 Rust 的 `*_many` 接口，并显式配置合适的连接池容量。

## Python 配置

```python
from eltdx import TdxClient

codes = ["sh600000", "sz000001", "sz000002"]
with TdxClient(pool_size=8, f10_max_concurrency=4) as client:
    opening = client.trades.opening_match_today(codes, batch_size=8)
    minutes = client.minutes.today(codes, batch_size=8)
    history = client.money_flow.history(codes, batch_size=4)
```

`TdxClient.from_hosts(..., f10_max_concurrency=4)` 也支持相同的 HTTP 配置。独立使用 F10 时，可以传入 `F10Client(max_concurrency=4)`，通过只读属性 `max_concurrency` 查看上限。

成交、K 线和分时列表调用的实际任务并发取证券数、请求并发上限和所属连接池容量的最小值。分时显式传入较大的 `batch_size` 也受连接池容量约束。历史资金流使用 F10 容量，调整普通行情池不会改变 HTTP 的上限。

### 原生批量与兼容回退

Python 内置接口已通过内部 `sdk_batch` 批量进入 Rust 兼容服务，按容量动态领取任务，再统一转换结果。

| 接口 | 已接入范围 |
| --- | --- |
| `trades` | `today/history`、`all_today/all_history`、对应四个 `*_batch` 及 `opening_match_today/history` 的列表调用 |
| `bars.get`、`delisted_bars.get` | 单页和 `all_pages=True` 的列表调用，单证券分页保持有序 |
| `minutes` | `today`、`history`、`recent` 的列表调用 |
| `codes.all_markets` | 分市场扫描，保留市场内分页和元数据发布 |
| `codes.latest_suspended` | 行情分片查询及停牌状态筛选 |
| `corporate.capital_changes` | 协议分片及前缀返回后的剩余补取 |
| `corporate.finance_batch` | 财务查询及缺失恢复 |
| `money_flow.daily` | 列表主查询，结果继续进入原空数据恢复流程 |
| `money_flow.history` | 内置 F10 客户端的历史列表，原生调度、请求参数、反转切片及结果组装 |

每次调用都会核对 API 与传输的内置类型、原方法、执行器和相关参数及回调。子类、自定义传输、方法或执行器覆盖进入 Python 兼容调度，保留原钩子、异常和结果规则。Python 的每次请求超时语义保持原样。

日资金流空数据恢复仍动态解析原 `transport_factory`，并保留恢复查询覆盖。每只证券最多探测 3 次，整批额度为 `min(n, 8) * 3`，其中 `n` 为输入条数。

历史资金流列表通过一次内部 `NativeHistoryBatch.run` 进入 Rust，复用 F10 所属的有界工作线程，任意任务完成后补充下一项，并按输入顺序汇总。HTTP I/O 继续使用 Python 标准库的 F10 连接池，批量与单项请求共用 `max_concurrency` 和连接。自定义 F10 factory、子类、`params/call/_post` 或历史业务钩子覆盖时走原兼容路径。Ctrl+C 会停止补任务并等待已开始的 HTTP 请求退出，原异常继续向上传递。

### F10 连接与关闭

Python F10 已使用有界 HTTP/HTTPS keep-alive 连接池，总连接数和请求并发受 `max_concurrency` 约束，默认 4。连接按 origin、代理及认证、TLS context 和 IPv4 策略隔离，完整响应读完后才回池。关闭、超时或损坏的连接会被淘汰，借用前发现 idle 连接失效会重连。POST 发送后发生失败直接报错。

`F10Client.close()` 是终态关闭，重复调用安全，会关闭池内 idle/active 连接并唤醒等待者。关闭后的请求和上下文进入抛 `TransportError`，重新使用需新建实例。独立 F10 客户端支持 `with F10Client(...) as f10`，`TdxClient.close()` 会一并清理 `f10`。动态 `urlopen`、`open_ipv4_first` 覆盖继续使用原打开路径。连接策略与阻塞限制见 [F10 连接策略](F10_7615.md#f10-connection-policy)。

## Rust 配置

以下示例需要 `f10` feature。仅查询普通行情时可以省略 F10 配置。

```rust
use std::num::NonZeroUsize;
use eltdx::f10::F10Client;
use eltdx::types::{SecurityId, TradeQuery};
use eltdx::{OperationOptions, TdxClient};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = TdxClient::builder()
        .pool_size(8)
        .max_connections(8)
        .f10(F10Client::builder().with_max_concurrency(
            NonZeroUsize::new(4).ok_or("invalid F10 capacity")?,
        ))
        .build()?;
    let securities: Vec<SecurityId> = ["sh600000", "sz000001", "sz000002"]
        .into_iter()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    let opening = client.trades().opening_match_many(
        &securities,
        &TradeQuery::new(),
        &OperationOptions::default(),
    )?;
    println!("{}", opening.len());
    client.close()?;
    Ok(())
}
```

### 自定义服务器和连接 {#custom-connection-layout}

Rust 多服务器配置从 `3.4.3` 起提供。Python 和 Rust 的连接数均可设为符合容量约束的正整数，4、8 仅是示例。服务器数、每台连接数、总连接数和运行时线程数可以分别配置。

```rust
use std::net::SocketAddr;
use eltdx::{Result, TdxClient};

fn create_client(endpoints: Vec<SocketAddr>) -> Result<TdxClient> {
    TdxClient::builder()
        .endpoints(endpoints)
        .server_count(3)
        .connections_per_server(5)
        .runtime_workers(4)
        .connect_concurrency(4)
        .connect_concurrency_per_host(2)
        .build()
}
```

传入至少三个不同地址时，此例的普通行情池容量为 15，每台分配 5 条连接。初始连接按需建立，`build()` 不联网，`connect()` 通过一次心跳确认可用连接，不强制预建满整个池。多个独立请求或批量任务可以使用其余连接。同步单项调用逐次等待时，其调用顺序仍由调用方决定。

| 配置 | 作用及默认值 |
| --- | --- |
| `server_count(n)` | 选用前 `n` 个不同候选地址，默认 1，实际数量受候选数及总连接数约束 |
| `connections_per_server(n)` | 未显式给总数时，按有效服务器数乘以 `n` 计算池容量，省略时每台按 1 计算 |
| `pool_size(n)` | 直接指定每个业务池的总容量，省略时由服务器布局推导 |
| `runtime_workers(n)` | 网络运行时线程数，默认取可用 CPU 数与池容量的较小值 |
| `max_connections_per_host(n)` | 每个池内单个地址的连接上限，默认总数除以有效服务器数向上取整，故障切换同样受限 |
| `connect_concurrency(n)` | 同时进行的建连和握手数量，默认 1 |
| `connect_concurrency_per_host(n)` | 同一地址同时建连的上限，默认取 2、单台容量和总建连并发的最小值 |
| `max_connections(n)` | 普通、竞价、资金流及固定来源辅助池共享的 HQ 物理连接总上限，默认普通池容量乘以 4，F10 独立计数 |

显式同时配置总数和每台连接数时，两者必须与有效服务器数一致，参数冲突会在 `build()` 报错。单台容量必须容纳分配量，运行时线程数和总建连并发应在 1 到池容量之间，每台建连并发不能超过单台容量或总建连并发。过大数值、乘法溢出和运行时容量溢出会被拒绝。

| 布局 | Rust 配置 | 正常情况下的分配 |
| --- | --- | --- |
| 一台服务器、多条连接 | `.server_count(1).connections_per_server(5)` | 5 |
| 多台服务器、每台一条 | `.server_count(3).connections_per_server(1)` | 1、1、1 |
| 多台服务器、每台多条 | `.server_count(3).connections_per_server(5)` | 5、5、5 |
| 总数不能整除服务器数 | `.server_count(3).pool_size(7)` | 3、2、2 |

分配在连接被使用后逐步落实，额外候选地址保留作故障切换。节点不可用时，连接槽先尝试未选中的备用地址，再尝试其他选中地址。TCP 建连失败、连接断开或超时可触发备用地址尝试。安全的只读请求在请求已发送后遇到连接断开或超时，也可按 `wire_attempt_limit` 和整次操作的 `extra_attempt_budget` 重试。两者都受截止时间、服务端容量和重试预算约束。服务端返回协议正常的业务错误或限流结果时，当前 Rust 代码会把错误交给调用方，不会据此判断主机过载并自动切换。写入、会话状态及订阅类操作不会在发送后盲目重放。默认单台上限不会为了补满总数而放宽。需要一台存活服务器承接全部 15 条连接时，可以显式设置 `.max_connections_per_host(15)`，实际效果还受服务端限制和总连接上限影响。

正在进行的多页读取有额外约束。页间续读固定在本轮来源上，cursor 也绑定来源。若服务器在分页中途断线或请求超时，`collect`、多页 K 线、退市 K 线和成交读取会丢弃该证券本轮已收集的部分，从这次查询的起始位置重新拉整只证券，避免把一台服务器的 cursor 接到另一台。重拉受整次操作的截止时间和 `extra_attempt_budget` 约束，预算耗尽或其他错误会正常返回。传入 cursor 的续读仍固定在 cursor 指定来源。单页接口不做整只证券重拉。

竞价和日资金流各自使用独立候选表与连接池，沿用普通池的总容量和配置项。若专用候选更少，有效服务器数会收敛，自动单台上限随之重算。显式设置的单台上限始终保留，无法容纳专用池布局时会在构造阶段报错。固定来源的分页或续读辅助池只连接原地址，容量收敛到普通池总数和单台上限的较小值。资金流候选探测保持单连接，相应线程数和建连并发也会收敛。

`client.config()` 返回最终解析后的普通池参数。`connections_per_server()` 返回初始分配中每台的最大连接数，例如总数 7、服务器数 3 时为 3。`client.connected_hosts()` 返回普通池最近一次诊断快照中已就绪的地址，同一地址多条连接会重复出现，更新可能稍有延迟，专用池和 F10 不包含在内。读取配置和诊断均不触发建连。

Rust 的成交、普通与退市 K 线、分时及日资金流批量入口根据池容量执行独立证券任务。行情、财务、除权和目录接口也对独立顶层分片或市场扫描执行并发调度。批量接口共用一次公开调用的截止时间、重试预算与工作预算。

Rust F10 已复用客户端工作线程、运行时及有界 HTTP/HTTPS 连接。总连接数受 `max_concurrency` 限制，默认 4，按 origin、显式代理、TLS 和解析策略隔离。完整读取并接受响应后才复用，逐响应独立保留 raw 证据。失效或损坏连接、超时和取消会淘汰连接，已发送的 POST 失败不会自动重发。idle 默认 30 秒后释放，可用 `with_pool_idle_timeout(...)` 调整，`close()` 和最终 Drop 清理连接与工作线程。

## 已调整的调度行为

| 范围 | 当前行为 | 保持的约定 |
| --- | --- | --- |
| Python 成交、K 线、退市 K 线、分时、资金流列表 | 内置条件下通过 `sdk_batch` 调度，兼容路径有界滚动提交 | 原返回模型、异常对象、规范化与重复项处理 |
| Python 代码表、停牌、除权、财务 | `sdk_batch` 执行市场扫描、分片及恢复 | 市场内分页、补取规则与元数据回调 |
| Rust 成交、K 线、分时、日资金流 `*_many` | 独立证券并发，结果按输入位置汇总 | 重复项、来源、raw 与整批预算 |
| Rust 行情、财务、除权、目录 | 并发执行独立顶层分片或市场 | 缺失恢复额度、市场内分页与完整目录发布 |
| 两端全行情、资料表、板块、短线与参考价 | 独立分片、证券或市场读取可并发 | 缓存、可选来源失败与合并顺序 |
| 两端题材查询与题材强度 | F10 独立容量内执行请求 | 来源优先级、来源内记录顺序与最终排序 |
| 资金流空数据恢复 | 状态锁保护预算和租约，网络请求在锁外执行，Python 动态解析 factory | 每证券最多 3 次与整批 `min(n, 8) * 3` 的原额度 |
| Rust F10、EX 执行资源 | 复用工作线程与运行时，F10 有界复用 HTTP/HTTPS 连接 | 各自的取消、关闭与完整交换约定 |
| Python F10 | 有界复用 HTTP/HTTPS 连接 | 完整响应回池、策略隔离与终态关闭 |
| MAC-EX 批量 | 空闲工作者动态领取下一项 | 两端各自现有的重复项、错误和顺序规则 |

Python 自定义执行器与传输继续可用。没有 `submit` 的自定义执行器保留原有 `map` 调用方式，不能应用滚动提交。不可附加状态或弱引用的自定义传输使用单次调用的有界执行器。普通内置传输按所属传输复用资源，关闭时等待相关任务退出。

题材组合接口使用自定义 F10 对象时，只有该对象显式声明正整数 `max_concurrency` 才并发执行回调。未提供有效容量时保持串行回调顺序。内置 `F10Client` 的默认容量为 4。

## 使用边界

- `hosts` 表示候选主站，主站数量与连接池容量分别配置。`runtime_workers` 控制异步网络运行时线程，无法替代批量任务调度。
- `pool_size=1` 时，该行情池同时可用的连接仍只有一条。调用方逐次执行普通同步单证券方法，也仍然按调用顺序等待。
- 同一证券的分页必须保留先后关系和固定来源。订阅连接、刷新游标、EX 完整交换和文件偏移也继续遵守各自的串行约束。
- 成交列表的 `batch_size` 是任务并发上限，除权列表的同名参数表示单个协议请求携带的证券数。`0FC5/0FC6` 一次仍查询单证券，不会因应用层分组变成一包查询多只证券。
- Python 继续保留每次请求的超时语义。Rust 公开批量调用继续共享一个绝对截止时间。取消、超时与关闭后的资源清理使用已有的独立清理预算。
- 显式 EX/MAC 主站发现使用该次调用自己的运行时。
- 本次短测覆盖调度重叠、线程上限、顺序、分页、取消和清理。未执行全市场联网压测，也未给出真实主站提速倍数。

## HTTP 与 MCP 概览

两个入口默认最多准入 4 个阻塞业务调用，超额请求立即返回忙碌。取消等待者后，容量仍保留到实际工作线程结束，健康检查、方法发现与订阅控制保留独立执行机会。MCP 每个缓存行情客户端的连接池默认仍为 4。

Python 普通共享 SDK 调用取消后，正在执行的同步请求可能继续到既有超时及清理结束。宏扩展任务会主动关闭连接并等待退出，无法确认清理时显式报错并持续占用其受限容量。Rust HTTP 保持已有 RPC 操作选项，Rust MCP stdio 支持带请求 ID 的并发响应、绝对截止时间和取消通知。

以下保留服务入口的详细配置与生命周期说明。

## Server admission details

HTTP and MCP have a process-local request limit. The default is four admitted blocking calls. Admission happens before Python submits work to `asyncio.to_thread` and before Rust HTTP calls `spawn_blocking`. Excess calls fail immediately, so overload does not create additional waiting worker threads.

## Configuration

| Setting | Python | Rust | Default |
| --- | --- | --- | --- |
| HTTP request admission | `create_app(max_concurrent_requests=4)` or `--max-concurrent-requests` | `eltdx-http --max-concurrent-requests` | 4 |
| MCP request admission | `create_mcp_server(max_concurrent_requests=4)` or `--max-concurrent-requests` | `eltdx-mcp --max-concurrent-requests` | 4 |
| HTTP SDK connections | `pool_size` or `--pool-size` | `--pool-size` | 1 |
| MCP SDK connections per cached client | `create_mcp_server(pool_size=4)` or `--pool-size` | `--pool-size` | 4 |
| Python F10 request capacity | `TdxClient(f10_max_concurrency=4)` | | 4 |
| Rust F10 request capacity | | F10 config `max_concurrency` | 4 |

HTTP accepts `--server-count` and `--connections-per-server`. The current Rust source passes the actual layout into the SDK, including the selected candidates and per-host limits. Rust MCP accepts the same layout options. An explicit `--pool-size` must agree with an explicit per-server count after duplicate candidates have been removed and the effective server count has been resolved. Connection counts accept positive integers within SDK and runtime capacity constraints.

Rust HTTP and MCP also accept `--runtime-workers`, `--max-connections-per-host`, `--connect-concurrency`, `--connect-concurrency-per-host` and `--max-connections`. These control network execution and connection establishment independently of `--max-concurrent-requests`, which limits admitted RPC or tool calls. Both programs accept comma-separated candidates through `--tdx-hosts` and a single candidate through `--tdx-host`. Those two options are mutually exclusive. MCP tool-level `host` overrides the configured candidate list for that cached client. Without explicit layout options, HTTP retains one SDK connection and MCP retains four. An explicit server count above one or an explicit per-server count replaces the MCP default total with the derived layout.

```sh
./target/release/eltdx-http --server-count 3 --connections-per-server 5 --connect-concurrency 3
./target/release/eltdx-mcp --server-count 3 --pool-size 7 --runtime-workers 3
```

The current Rust HQ CLI subcommands also accept the same connection and runtime settings. Use `--hosts` for comma-separated candidates or `--host` for a single candidate. These two options are mutually exclusive. The default HQ pool remains one connection. For example, `./target/release/eltdx quote sh600000 sz000001 --server-count 3 --connections-per-server 5` uses the derived layout for that command. EX, MAC and F10 retain their independent connection settings.

```sh
eltdx-http --pool-size 8 --max-concurrent-requests 4
eltdx-mcp --pool-size 4 --max-concurrent-requests 4
```

An application that configures the shared HTTP client directly can set F10 capacity independently. The application owns connection startup and shutdown for an injected client.

```python
from eltdx import TdxClient
from eltdx.http_server import create_app

client = TdxClient(pool_size=8, f10_max_concurrency=4)
client.connect()
app = create_app(client=client, max_concurrent_requests=4)
```

The application must call `client.close()` after the server has finished shutting down. When `create_app` constructs its own client, its lifespan handles startup and shutdown.

## Request and SDK capacity

A request admission slot covers one complete RPC or tool call, including result conversion. SDK connection and F10 limits continue to govern the underlying requests. A batch RPC can issue several SDK requests while holding one entrypoint slot. Entrypoint admission never takes SDK connection permits, so nested helpers can obtain their own SDK resources.

Python HTTP shares admission across ordinary HTTP and WebSocket RPCs. Health checks and method discovery stay on the event loop. Its shared quote hub serializes subscription activation, replacement and polling on a separate single-worker control executor. Subscription cleanup can run while ordinary RPC workers are occupied.

Rust HTTP shares admission across ordinary HTTP and WebSocket RPCs and subscription startup. It additionally bounds long-running subscription workers to the configured request limit. A subscription keeps its worker slot until polling and connection cleanup finish. Unsubscribe, health, discovery and shutdown signaling remain available while request slots are occupied. Shutdown drains admitted requests, cancels subscriptions, waits for subscription workers, then closes the SDK client.

Python MCP wraps registered blocking tools and resource readers in asynchronous admission wrappers. Their signatures and output schemas are preserved. Tool listing, resource listing and the local `eltdx_docs_index` tool remain available during overload. The client registry retains its 16-client cache and its default four SDK connections per client. Registry cleanup runs off the event loop after admitted workers finish.

Rust MCP stdio uses a fixed number of worker threads for `tools/call`. The input thread continues to process initialization, discovery, resource reads, ping and cancellation notifications. Complete response lines are serialized to stdout and may arrive out of request order. Request IDs identify their responses. Duplicate IDs are rejected while their earlier calls remain active. The shared 16-client cache reuses clients with four SDK connections by default and evicts only clients with no active call. EOF drains admitted work before explicit client cleanup.

## Overload, deadlines and cancellation

HTTP overload returns status 503 with `GatewayBusyError` in the existing RPC error envelope. Python MCP reports overload through its normal tool or resource error handling. Rust MCP returns JSON-RPC error `-32000` for excess tool calls. Admission has no waiting queue or renewed timeout budget.

Rust MCP records the request entry time before dispatch and passes an absolute deadline and cancellation token into SDK calls. `notifications/cancelled` signals the matching admitted request. The slot stays occupied until that worker has completed SDK cleanup and written its response.

Python retains the SDK's existing per-request timeout behavior. Cancelling an asynchronous waiter signals a request-local cancellation event and leaves the blocking worker tracked until it finishes. Ordinary shared SDK calls can therefore continue until their existing timeout and cleanup complete. Rust HTTP also retains its existing RPC operation options. Dropping its asynchronous waiter keeps admission attached to the actual blocking worker. Both HTTP implementations wait for tracked workers before closing an owned shared client.

## Python macro tools

`macro_indicators` and `macro_data` use a finite, process-wide limit of four macro workers, including direct Python calls. Each worker is non-daemon. Timeout or MCP cancellation stops subsequent connect and execute attempts, invokes the existing extension client's `close()`, and waits for worker exit. Normal completion and connection failure also close the client. Connection, query, history and cleanup errors propagate to the caller. A failed history request is reported as an error.

The existing macro lifetime budgets are retained. Indicator discovery allows `timeout + 10` seconds. Macro data allows `timeout * (number_of_codes + 2)` seconds and accepts at most 200 codes. Timeout values must be positive, finite and at most 120 seconds. After cancellation, worker exit gets an additional `min(timeout, 5) + 1` seconds for cleanup.

Extension close can interrupt socket work, but Python cannot forcibly terminate a thread. If cleanup cannot confirm exit within that budget, the caller receives an explicit cleanup failure. That worker continues to occupy its macro slot until it actually exits. This bounds accumulation even when an extension operation fails to retire promptly.

## Focused validation

The focused tests use in-memory clients, fake extension clients, bounded synchronization waits and local protocol dispatch. They cover HTTP/WebSocket shared admission, overload responses, cancellation retaining capacity, control work under saturation, macro cleanup, MCP schema preservation and Rust stdio dispatch.

```sh
python -m pytest tests/test_http_server.py tests/test_entrypoint_concurrency.py tests/test_mcp.py -q
cargo test -p eltdx-tools --bin eltdx-http --bin eltdx-mcp
```
