# eltdx 并发与性能代码审查

## 结论

**需要优化，而且影响范围覆盖 Python 和 Rust 的多个批量接口。最优先的工作是让现有连接持续获得任务、修复 Rust 批量串行、控制等待线程数量。**

目前存在四种不同情况。

1. Python 成交明细、K 线、资金流的列表调用已经创建线程，但按组等待，组内最慢的一只会拖住下一组。
2. Rust 成交明细、K 线、分时的多个 `*_many` 接口逐只执行。成交明细和 K 线还把整批固定在同一条连接上，扩大连接池也无法让这些批量调用自动并发。
3. Python 分时的显式 `batch_size` 没有被连接池容量限制，可能产生大量等待连接的线程。
4. 全行情、财务、代码表和部分组合接口仍有独立分片串行。MAC-EX 批量已经并发，但固定分组容易负载不均。

截图中的 3062 只竞价对比缺少双方最终耗时、主站、连接数和分页数，无法据此断言 eltdx 的实际差距。代码已经足以确认上述调度问题，应优先修复。

本报告记录实施前的代码分析，正文中的“当前”均指下方审查基线。随后已在工作区实施两端并发优化，实际配置与行为以 [并发使用说明](docs/concurrency.md) 为准。此次修改未提交、推送或发版，也未运行长时间验收或全市场联网扫描。

两端共用调度、分别保留兼容策略的具体设计见 [Python 与 Rust 统一并发改造方案](/Users/ax/Desktop/eltdx/CONCURRENCY_DESIGN.md)。实际实施按接口族分批，每批同时覆盖两种语言。

## 审查基线与范围

| 项目 | 本次使用的内容 |
| --- | --- |
| 远端最新主线 | `36e22415c43c3e11c7b3af0d41cf836e206c2d36` |
| 最新稳定版 | `v3.4.2`，标签提交 `7c77eb959a4087e609f8933b0a18097e9374cfb3` |
| 审查开始时的本地工作区 | `9412a991bc2b7b7fc82f7cdc59c22704ad867142`，实施前已快进同步到上述远端主线 |
| 分析快照 | `/tmp/eltdx-review-36e22415`，通过 `git archive origin/main` 提取 |
| 源码扫描范围 | `src/eltdx` 和各 Rust crate 共 533 个 `.py`、`.rs` 文件，按文本行计数共 206614 行，包含这些目录中的测试及示例 |
| Python 结构检查 | 解析了 `src/eltdx` 下全部 134 个 Python 源文件 |
| 深入追踪范围 | 客户端配置、主要公开接口、Python 原生桥接、业务服务、连接池、运行时、分页、重试、取消、订阅，以及 HTTP/MCP 入口 |

审查采用全仓接口入口和并发相关代码扫描，再深入追踪相关生产调用链。这里没有声称逐行人工审阅全部 20 多万行。离线解析、DTO、序列化和纯计算模块也纳入模块覆盖检查，它们与联网线程调度问题分开处理。

稳定版与上述主线之间，本报告涉及的主要 SDK 调度实现没有变化。下文源码链接固定到审查提交，避免本地旧版本或后续主线更新导致行号混淆。

## 一、先分清配置和执行方式

| 名称 | 实际含义 | 对速度的影响 |
| --- | --- | --- |
| `hosts` / Rust `endpoints` | 可选择的服务器地址 | 地址数量不直接决定连接数量 |
| `server_count` | Python 主池初始分布使用的服务器数 | 还需要结合每台连接数或总池大小 |
| `connections_per_server` | Python 每台服务器的连接布局 | 默认 1 |
| `pool_size` | 一个池的总连接容量 | Python 和 Rust 的普通 SDK 默认都是 1 |
| `runtime_workers` | Rust Tokio 运行时工作线程数 | 调度异步 I/O，无法替代业务层批量调度 |
| `connect_concurrency` | 同时建立连接的数量 | 当前默认 1，主要影响冷启动和重连 |
| 成交/K 线/分时的 `batch_size` | 列表查询请求的并发上限 | 每个证券仍可能产生独立请求和多页请求 |
| 除权的 `batch_size` | 一次协议请求携带的证券数量 | 当前默认 75，上限 200，与上一行含义不同 |

配置位置见 [Python 连接布局](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/transport/_config.py#L7)、[Rust 默认池大小](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/config.rs#L86) 和 [运行时线程与建连限制](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-runtime/src/engine.rs#L195)。

普通池、竞价过程专用池、资金流专用池，以及 F10、EX/MAC 会话具有各自的传输资源。不能把主池的 `pool_size` 当作整个客户端的总连接数，也不能用它代表 HTTP 容量。

先前关于“8 条连接也会串行”的判断需要细分。

- Python `trades.opening_match_today(list)` 在 `pool_size=8` 时可以同时执行最多 8 个证券查询，但会等待当前一组全部结束才开始下一组。
- Rust `trades().opening_match_many(...)` 当前整批使用一条固定连接，仍然逐只执行。
- 用户自己写普通 `for` 循环逐次调用同步方法时，连接池有 8 条也不会自动把这个循环变成并发。
- `pool_size=1` 限制了相关池的网络并发。单次批量协议请求仍可能很快，不能把所有接口都概括为很慢。

## 二、Python 直接受影响的接口

| 接口 | 当前情况 | 建议修改 |
| --- | --- | --- |
| `trades.today`、`trades.history` 的列表调用 | 有并发，但存在分组等待 | 使用容量受限、完成后立即补充任务的调度 |
| `trades.all_today`、`trades.all_history` 的列表调用 | 同上，单只内部还有分页 | 证券之间并发，单只分页保持有序 |
| `trades.today_batch`、`trades.history_batch` | 共用上述调度 | 一并修复，保留返回结构 |
| `trades.all_today_batch`、`trades.all_history_batch` | 共用上述调度 | 一并修复，保留列式与批量转换语义 |
| `trades.opening_match_today`、`trades.opening_match_history` 的列表调用 | 共用上述调度，慢证券拖住下一组 | 第一优先级，与竞价性能反馈直接相关 |
| `bars.get(list, ...)` | 分组等待，包含 `all_pages=True` | 证券之间持续补充任务，保留单只分页和复权行为 |
| `delisted_bars.get(list, ...)` | 分组等待，包含全量分页 | 接入同一调度，保留退市数据规则 |
| `minutes.today`、`minutes.history`、`minutes.recent` 的列表调用 | 显式并发数未限制到池容量，并且一次提交完整列表 | 限制工作线程和未完成任务数量 |
| `money_flow.daily(list, ...)` | 分组等待，空数据恢复还会持锁联网 | 普通查询并发，缩小恢复路径锁范围 |
| `money_flow.history(list, ...)` | 分组等待，而且 HTTP 并发取自主池容量 | 使用 F10/HTTP 独立并发容量 |
| `corporate.capital_changes`、`corporate.adjustment_factors` | 已经按池容量并发处理协议分片 | 保留现有并发，改进待执行任务数量和执行器复用 |

主要源码位置包括 [成交调度](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/trades.py#L340)、[K 线列表调用](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/bars.py#L73)、[退市 K 线](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/delisted_bars.py#L56)、[分时调度](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/minutes.py#L45)、[资金流](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/money_flow.py#L152) 和 [除权现有并发](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/corporate.py#L48)。

### 2.1 分组等待的根因

Python 多个列表接口最终调用 [原生 `map_batches`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/batch.rs#L42)。传入 `size=workers` 后，它会切出一组，执行 `executor.map`，完全收集这一组的结果，再处理下一组。

例如有 8 条连接，一组 8 只股票中有 7 只很快结束，剩下 1 只需要多翻几页。代码会等待这 1 只结束，其他连接无法提前处理第 9 只。`map_money_flow` 也有相同的分组等待。

修改应集中在公共调度和接入点，避免每个接口各写一份线程逻辑。

1. 按输入顺序给任务分配索引。
2. 首次只提交不超过有效容量的任务。
3. 任一任务结束后，立即补充下一个任务。
4. 按索引存储结果，最终按原输入顺序组装返回值。
5. 保留各接口现有的代码规范化、重复项处理、自定义返回值和原异常对象。

有序输出可以保留，同时让已空闲连接继续工作。异常选择和自定义响应的提前返回仍需按现有接口语义处理，不能直接把完成顺序作为用户可见的结果顺序。

### 2.2 分时需要修复另一种问题

`minutes._run_many` 的工作线程数为 `min(证券数, 显式 batch_size)`，只有未提供 `batch_size` 时才使用池容量。显式传入 200 时，池只有 1 条连接也可能建立很多等待线程。

它还给 `map_batches` 传入 `None`，使执行器对整张列表调用 `map`。在项目支持的 Python 3.10 路径中，会预先提交全部任务。

建议统一计算 `min(证券数, 用户请求并发数, 所属通道容量)`，再使用有限数量的未完成任务。`minutes.aux`、`buy_sell_strength`、`volume_comparison`、`sparkline` 目前是单证券接口，可以继续复用底层传输，无需为本次优化增加列表参数。

### 2.3 资金流需要拆分查询与恢复状态

[Python 空数据恢复](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/api/money_flow.py#L283) 在共享 `failover.lock` 内执行探测和查询。多只证券都遇到空数据时，恢复请求会相互阻塞。

建议锁只保护探测预算、候选主机游标和连接所有权更新。网络等待放到锁外，通过主机级租约保护正在使用的临时连接，待引用归零后再关闭。每只最多 3 次探测、整批 `min(证券数, 8) × 3` 的预算继续共享。

`history` 实际走 7615 HTTP，当前却使用 7709 主池计算工作线程数。这一耦合需要解除。F10 应具有自己的并发配置和准入控制，避免调整行情连接数时意外改变 HTTP 请求量。

## 三、Rust 直接受影响的接口

| 服务与接口 | 当前情况 | 建议修改 |
| --- | --- | --- |
| `TradeService::page_many` | 循环逐只执行，整批持有一个 pin | 证券之间按池容量并发，每只保留自己的连接约束 |
| `TradeService::collect_many` | 同上，包含多页 | 单只分页有序，不同证券并发 |
| `TradeService::columns_many` | 同上 | 调度修复后保留列式投影 |
| `TradeService::collect_columns_many` | 同上 | 同时保留整批工作预算 |
| `TradeService::opening_match_many` | 同上 | 与 Python 竞价列表一起优先修复 |
| `KlineService::page_many`、`collect_many` | 循环逐只执行，整批持有一个 pin | 元数据准备完成后调度独立证券 |
| `KlineService::delisted_page_many`、`delisted_collect_many` | 同上 | 复用同一有界调度 |
| `MinuteService::today_many`、`history_many`、`recent_many` | 请求依次阻塞执行 | 并发执行独立证券请求 |
| `MoneyFlowService::daily_many` | 分块后仍逐只执行 | 并发执行初始查询，单独管理恢复生命周期 |
| `MoneyFlowService::daily` | 同一客户端不同调用仍受全操作互斥锁限制 | 缩小锁的保护范围，允许独立查询并发 |
| `QuoteService::snapshots`、`snapshots_with_policy` | 300 只分片依次请求 | 并发处理独立顶层分片，共享恢复预算 |
| `QuoteService::legacy` | 300 只分片依次请求 | 并发处理独立顶层分片 |
| `QuoteService::depth` | 按 100 只切片，整批在一个 pin 上依次执行 | 核对游标和来源约束后再拆分独立一次性分片 |
| `CorporateService::capital_changes`、`adjustment_factors` | 协议分片串行，分片内部可能继续请求未返回的后缀 | 分片之间并发，后缀补取继续有序 |
| `CorporateService::finance`、`finance_fields` | 300 只分片串行 | 分片之间并发，共享缺失恢复预算 |
| `CodeService::all_markets` 及全市场筛选 | 市场与分页扫描依次执行 | 优先并发独立市场，完成后统一发布元数据 |
| `CodeService::latest_suspended` | 行情校验分片串行 | 并发独立分片，保留筛选和输出顺序 |

主要源码位置包括 [成交 `many_at`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/trades.rs#L710)、[K 线批量服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/klines.rs#L146)、[分时批量服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/minutes.rs#L502)、[资金流批量服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/money_flow.rs#L92)、[行情服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/quotes.rs#L260)、[深度分片](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/quotes.rs#L965)、[财务服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/corporate.rs#L224) 和 [代码表服务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/codes.rs#L384)。

### 3.1 整批一个 pin 的修改重点

当前成交明细 `many_at` 在进入证券循环前取得一个 pin，每只股票都使用该 pin。K 线批量存在相同结构。

建议将固定连接范围缩小到单个证券的完整读取，或者每个有界工作线程自己的独立连接。每只证券翻页期间继续保持必要的来源一致性。批次协调者统一收集结果和释放资源。

整批改用多条连接后，还需要明确日期和来源策略。当前成交批次汇总日期取第一项，原先同一 pin 限制了来源变化。并发后不同主站可能处于不同数据日期，应核验每项来源日期，避免只采用第一项就把整批标成同一天。现有逐响应来源和 raw 数据关联必须继续保留。

### 3.2 Rust 资金流还有一把覆盖整个操作的锁

[专用池 `money_flow_operation`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/hq/domains.rs#L12) 是同一客户端级别的互斥锁。`daily` 和 `daily_many` 在整个网络操作期间持有它。外层增加线程也会在这里排队。

这把锁目前保护临时探测 Engine 的关闭与复用。修改时应把主机探测引擎改成有引用计数或租约的资源，查询仅持有使用权，关闭等待所有使用者退出。普通查询和探测记账分别控制，避免直接删除互斥锁后产生正在使用的连接被另一操作关闭的问题。

### 3.3 并发任务必须沿用一个父操作

公共服务已有 [OperationContext](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/operation.rs#L329)，其取消、重试预算和工作统计已有共享机制。应扩展内部上下文执行路径。

- 并发启动前冻结页数、记录数、字节数等限制，并准备整批涉及市场的元数据。
- 子任务沿用父操作的绝对截止时间和重试预算。
- 子任务不调用会重建操作预算的公开单证券方法。
- 子任务不提前调用父操作的 `finish()`。
- 多个 pin 的关闭共享清理期限，发生错误后停止新任务，并确认已经开始的任务退出。
- Rust 输入中的重复证券按原出现次数保留，结果按输入索引归位。

同步 SDK 会等待运行时回复，不能把这些阻塞调用直接放进同一个网络 Tokio 运行时的工作线程。可采用客户端持有的有限工作线程，或者内部异步服务。第一阶段使用有限工作线程的改动范围较小。

## 四、组合接口和间接受影响的入口

| 接口 | 已确认的主要依赖 | 修改位置与边界 |
| --- | --- | --- |
| Python/Rust `helpers.full_quotes` | 80 只一片，快照后补深度，片间串行 | 并发处理独立分片，保留深度失败时的现有降级 |
| Python/Rust `stock_profile_table` | 全行情、证券元数据、财务分片 | 复用改进后的行情与财务路径，避免重复下载 |
| Python/Rust `shortline_indicators` | 财务分片、逐只近期 K 线 | 批量调度独立证券 K 线，整批共享对齐数据 |
| Python/Rust `limit_ladder` 及别名 | 短线指标、统计数据 | 随底层短线路径一起改进 |
| Python/Rust `daily_price_limits` 及别名 | 参考 K 线、股本、财务和涨跌停规则 | Rust 参考 K 线循环可并发，Python 该段已有按池容量并发 |
| Python/Rust `daily_share_capital`、Python `daily_shares` | 财务及统计资源 | 优化财务分片，保留资源完整性与日期对齐 |
| Python/Rust `board_quotes`、`board_member_quotes` | 板块定义、成员、行情分片 | 并发独立行情分片，保留板块文件来源和缓存策略 |
| Python/Rust `theme_strength_rank` 及别名 | 涨停梯队、逐只 `stock_topics` | 股票之间按 F10 容量并发，之后统一归组排序 |
| Python/Rust `stock_topics` | 题材 ID 与热门题材两个 F10 来源 | 可并发独立来源，保留合并优先级、诊断和原始响应 |
| `topic_stocks`、`index_members`、`index_etfs`、`board_members`、`ipo_calendar` | F10 或板块资源及本地组装 | 复用所属通道资源，保留依赖关系和缓存 |
| `codes.all_markets`、`all_stocks`、`all_a_shares`、`all_etfs`、`all_indices` | 市场目录扫描 | 并发市场层，分页是否能并发另行根据协议证据决定 |
| `latest_stock_list`、`latest_st`、`st`、`latest_stocks`、`latest_suspended`、`suspended` 及 helper 转发 | 代码表筛选和停牌行情检查 | 目录和独立行情分片改进后一起受益 |
| `realtime_rank`、`stock_realtime_rank` | 分类行情、排名分页、可选数据补全 | 先改善独立补全请求，动态排序分页保持现有一致性规则 |
| `auction_data` | 单证券竞价过程、成交或其他补充来源 | 复用底层改进，保留来源和降级含义 |
| `today_fund_flow` | 单证券全天成交明细与本地分类 | 全天成交仍需证明 EOF，跨证券调用可共享有界调度 |
| `market_stat` | 少量专用行情与本地计算 | 保持轻量路径，无需为此额外扩大并发 |

关键实现见 [Python 全行情桥接](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/helpers.rs#L96)、[Rust 全行情](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/helpers/service.rs#L153)、[Python 财务补全](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/helper_profile.rs#L200)、[Python 短线 K 线](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/helper_shortline.rs#L305)、[Rust 短线](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/helpers/shortline.rs#L181)、[Python 题材强度](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/helper_theme.rs#L166) 和 [Rust 题材来源](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/helpers/topics.rs#L449)。

Python `corporate.finance_batch` 是协议批量请求及缺失恢复路径。它与 Rust 自动按 300 只分片的 `finance` 不完全相同。Python helper 的 `_finance_map` 又有自己的串行分片，因此不能只修改公开 `finance_batch` 就认为组合接口全部完成优化。

## 五、底层线程与其他传输通道

### 5.1 Python 到 Rust 服务的临时线程

[原生桥接 `run_legacy`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-python/src/service.rs#L535) 每次服务调用会创建一个 OS 线程，再在 Python 侧释放 GIL 等待结果。它负责信号检测和取消后的清理确认。

因此，一个 Python 执行器工作线程进入 SDK 后，还可能对应一个临时 Rust 服务线程。高频批量查询会反复创建这些线程。

建议使用客户端持有的有限服务执行器，或将内置批量调用整体下沉到原生批量服务。自定义 transport、子类覆盖和 Python 回调继续走兼容路径。保留 Ctrl+C、取消传播、原异常以及关闭确认。

公共执行器还需要避免嵌套等待死锁。组合接口的协调流程不应占满工作线程后，再等待同一个执行器中的子任务。优先只把实际请求任务交给执行器，协调流程留在调用线程。

### 5.2 F10 HTTP

Rust 的 [F10 worker](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/f10/worker.rs#L42) 为每个作业创建 OS 线程和 current-thread Tokio runtime。[客户端请求闸门](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/f10/client.rs#L273) 当前固定为 4，连接检查闸门为 1。[HTTP 实现](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/f10/http.rs#L335) 每次 POST 建连，并显式发送 `Connection: close`。

这会影响经同一 F10 transport 执行的个股、行业、市场、题材、新闻、债券、报表、估值、国际行情、涨停梯队等接口，以及 Rust `money_flow_history().history/range`。无需逐个重写数据字段和命名端点。

建议按客户端生命周期复用运行时，并提供明确的 F10 并发配置。HTTP 连接复用可作为下一步，但需要确认服务器支持 keep-alive，并正确处理响应体读取、代理、TLS、路由隔离、取消及 raw 响应保留。

Python F10 的网络请求走 [urllib 路径](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/f10/client.py#L2340) 和 [请求级 opener](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/f10/_http.py#L59)。请求构造和解析使用原生代码，不代表网络也使用上述 Rust F10 worker。Python 可评估复用 HTTP 客户端，但要继续支持环境代理、重定向、IPv4 优先和用户覆盖。

### 5.3 EX、MAC 和 MAC-EX

Rust EX/MAC 共用的 [扩展 worker](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/ex/worker.rs#L40) 每次完整交换创建线程和 runtime。同一会话只有一条连接，整次发送和接收需要独占。该约束覆盖目录、报价、K 线、分时、成交、板块、文件等经扩展会话执行的请求。

建议复用会话持有的运行时和工作线程。如需多证券并发，使用独立会话组成有限连接池，并保留每条连接的独占交换规则。

MAC-EX 的 [Python `goods_kline_batch`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/ex/mac_client.py#L421) 和 [Rust `bars_batch`](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/mac/batch.rs#L17) 已经使用多条独立连接并发。它们把股票按固定下标分给工作线程，慢股票集中在同一组时会出现空闲工作线程。

建议每个工作线程继续复用自己的连接，证券任务改为从共享队列领取。Python 现有去重、`on_error` 行为与 Rust 保留重复项、逐项错误和整体取消语义分别保留。

## 六、HTTP、MCP 和 CLI 入口

| 入口 | 当前情况 | 修改建议 |
| --- | --- | --- |
| Python HTTP `/rpc` 与 WebSocket RPC | 共享客户端，使用 `asyncio.to_thread`，未配置时主池通常为 1 | 提供明确的池配置，在进入阻塞执行器前限制业务请求并发 |
| Rust HTTP RPC | 每次调用使用 `spawn_blocking`，SDK 准入发生在阻塞任务内 | 在外层异步入口增加有界准入，排队时间计入截止时间 |
| Python MCP 正式服务 | 注册表缓存长期客户端，主池为 4 | 复用 SDK 调度修复，保留注册表已有生命周期机制 |
| Python MCP 导出的独立便捷函数 | `_call_once` 等路径仍可能逐次创建和关闭客户端 | 对高频调用提供可复用客户端路径，避免与正式服务缓存路径混淆 |
| Python MCP 宏观接口 | 创建守护线程并 `join(timeout)`，超时后任务可能还在执行 | 加入真实取消和退出确认，限制残留后台任务 |
| Rust MCP | 缓存客户端主池为 4，但 stdio 主循环逐条同步处理 | SDK 修复优先，需要同时处理请求时再增加有界派发 |
| CLI | 大多是单任务封装 | 优先复用 SDK 改进，不为每个命令额外增加线程层 |

源码见 [Python RPC](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/http_server.py#L446)、[Rust HTTP gateway](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-tools/src/bin/http/gateway.rs#L106)、[Python MCP 配置](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/mcp.py#L33)、[Python 宏观任务](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/src/eltdx/mcp.py#L565)、[Rust MCP 客户端](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-tools/src/bin/mcp/hq.rs#L34) 和 [Rust MCP 主循环](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-tools/src/bin/eltdx-mcp.rs#L52)。

外层请求限流与 SDK 池容量要分层处理。一个 RPC 可能包含多证券批量请求，不能把每个 RPC 都等同于一个连接槽位。订阅、健康检查和关闭也需要保留可执行机会。取消外层异步任务时，还需要向同步 SDK 传播取消。

## 七、协议对应关系与需要保留的顺序

| 数据或接口族 | 主要通道 | 并发适用范围 |
| --- | --- | --- |
| 当日成交、开盘撮合查找 | 7709 `0x0fc5` | 不同证券之间 |
| 历史成交、历史开盘撮合 | 7709 `0x0fc6` | 不同证券之间 |
| 普通 K 线 | 7709 `0x052d` | 不同证券之间 |
| 退市 K 线 | 7709 `0x052b` | 不同证券之间 |
| 当日、历史、近期分时 | `0x0537`、`0x0fb4`、`0x0feb` | 不同证券之间 |
| 分时辅助、迷你图 | `0x051b`、`0x0fd1` | 独立调用之间 |
| 快照、旧版行情 | `0x054c`、`0x053e` | 独立证券分片之间 |
| 深度刷新、推送 | `0x0547` | 一次性独立分片需核对来源约束，订阅继续保持会话亲和性 |
| 分类行情和排名 | `0x054b` | 独立类别或补充来源，动态排名分页需要保留一致性规则 |
| 除权、财务 | `0x000f`、`0x0010` | 独立顶层分片之间 |
| 代码表与数量 | `0x044d`、`0x044e` | 独立市场之间 |
| 日资金流 | 专用 7709 `0x0ffc` | 独立证券之间，恢复资源单独管理 |
| 历史资金流 | 7615 F10 `CWServ.tdxf10_gg_sj` | 独立 HTTP 查询之间 |
| 竞价过程快照 | 专用 7709 `0x056a` | 独立证券调用之间 |
| 文件、统计、财报压缩包 | `0x06b9` 及本地解析 | 独立文件之间 |

`0x0fc5` 和 `0x0fc6` 的一次请求只有一只证券，单页最多 1800 条，并受偏移范围约束。“200 只一片”属于上层组织或调度方式，无法解释为一条竞价协议请求查询 200 只证券。

查询开盘撮合记录时，现有实现可能需要从最新成交向前翻到 09:25。证券之间并发可以改善吞吐，单只证券所需的分页请求仍然存在。没有顺序和索引证据前，不应直接跳页或二分查找。

Rust 当前开盘查找还会 [投影并存储已扫描页面的全部成交记录](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx/src/services/trades.rs#L880)。只返回开盘结果的模式可减少无关记录的物化和存储。保留 raw 时仍需维护来源与索引，不能影响完整成交采集接口。该优化降低 CPU 和内存开销，不会自动减少协议请求数。

### 分片上限不能混用

- `0x0547` 的单次请求上限是 100。Python `get_depth/refresh` 的限制与 Rust `depth` 自动按 100 分片的行为需要分别保留。
- 全行情 helper 当前用 80 只分片。Rust 普通快照和财务收集当前用 300 只分片。
- `SnapshotsRequest` 和 `FinanceBatchRequest` 的构包数量检查使用 `u16::MAX`。这是编码边界，无法证明服务器会完整返回这么多证券。
- Python `get_snapshots` 兼容路径没有 Rust 公开服务相同的自动 300 只分片。接口对齐时需要明确，不能假定两者行为完全相同。
- 缺失恢复、前缀返回后补取和原有请求预算继续保留。优先并发顶层分片，避免同时改动整个恢复树。

上述边界可在 [协议限制](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-protocol/src/limits.rs#L19)、[快照构包](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-protocol/src/commands/quotes.rs#L20)、[财务构包](https://github.com/electkismet/eltdx/blob/36e22415c43c3e11c7b3af0d41cf836e206c2d36/crates/eltdx-protocol/src/commands/corporate.rs#L91) 核对。

### 其他应保留的实现

- 文件下载中的来源固定、连续偏移、终止条件和完整性检查。并行下载独立文件更容易保证一致性。
- 成交、K 线、代码表和特殊涨跌停扫描按实际返回数量推进、空页终止、无进展保护等规则。短页不能统一当作结束。
- 订阅的固定连接、游标更新、推送顺序和来源 generation。回调仍按既有同步契约执行。
- 元数据缓存的单次加载协调、版本和操作内冻结。并行任务开始前应准备整批元数据。
- Engine 已有的长期 Tokio runtime 和每连接 I/O 任务。创建更多 Engine 或盲目放大 `runtime_workers` 会增加开销。
- 连接的每主机上限、全局资源限制和关闭确认。活跃订阅占用连接时，批量调度也要考虑可用容量。

## 八、其他模块的覆盖结论

| 模块 | 与本次问题的关系 | 建议 |
| --- | --- | --- |
| `session.ping/handshake/heartbeat`、Rust health | 会话和连接状态，通常是少量请求 | 复用运行时和服务执行器，保留会话顺序 |
| `company_info.category/content` | 单证券目录、内容读取 | 复用底层调度资源，依赖目录结果的读取仍按依赖执行 |
| `auctions.series` | 单证券竞价过程，使用专用池 | 与 `trades.opening_match_*` 分开理解，现有方法没有列表批量参数 |
| `resources`、`stats`、专业财报下载 | 顺序下载与本地解析 | 可并发独立文件，保留尺寸、解压和来源限制 |
| `workdays`、Rust calendar | 基准指数 K 线加载后本地查询 | 复用 K 线路径和缓存，保留完整加载后发布与日期校验 |
| 主站发现、测速和缓存 | Python 已使用独立线程池测速 | 与业务请求并发分开配置，冷启动耗时单列 |
| offline 日线、分钟线、板块、行业、除权、财报文件 | 本地文件和解析转换 | 不受 7709 池大小直接控制，CPU 热点应单独测量 |
| 协议编码、解析、价格单位、复权、数值计算 | 正确性和 CPU 成本 | 本轮没有证据要求整体重写，调度修复后再根据剖析选择热点 |
| DTO、错误类型、序列化 | 数据与错误契约 | 作为兼容边界保留，不增加逐字段线程化 |
| 文档、示例、RPC 方法注册 | 暴露配置含义和调用方式 | 同步解释实际并发、各 `batch_size` 含义及 Python/Rust 差异 |

日历和组合接口可能在并发冷启动时重复获取相同依赖。可复用按日期、标的和元数据版本区分的加载结果。竞价缓存还必须区分最终撮合结果与临时缺失，避免把未到时点的空结果长期缓存。

## 九、已经有的性能证据

### 9.1 真实 Python 分时调度的短模拟

使用官方 v3.4.2 wheel 的实际 `MinuteApi._run_many`，输入 32 只证券，查询函数用信号量模拟连接池，每次模拟 I/O 等待约 20ms。安装版本的 `minutes.py` 与本次主线快照内容完全相同。没有访问行情服务器。

| 池容量 | `batch_size` | 同时进入查询的任务峰值 | 同时使用模拟连接峰值 | 第一项完成时已提交任务数 |
| --- | --- | --- | --- | --- |
| 1 | 默认 | 1 | 1 | 32 |
| 1 | 16 | 16 | 1 | 32 |
| 8 | 200 | 32 | 8 | 32 |

结果确认两个独立问题。显式 `batch_size` 可以建立超过连接容量的工作线程，整张列表也会提前提交。更多等待线程没有带来相应的连接并发。该模拟用于验证调度行为，耗时不代表真实网络性能。

### 9.2 成交批量分组等待的短模拟

前序检查使用实际 `TradeApi._run_many` 和 8 条模拟连接，输入 64 只证券。每 8 个任务中有一个等待 120ms，其余约 4ms。与最多保留 8 个未完成任务、完成后补充的原型比较，三次中位数如下。

| 调度 | 秒 |
| --- | --- |
| 当前分组等待 | 0.995 |
| 完成后立即补充任务的原型 | 0.221 |

这个人为构造的延迟分布中改善约 4.5 倍。它证明调度会浪费空闲容量，不代表竞价实盘必然加速 4.5 倍，也不代表修复已发布。

### 9.3 前序对话保留的真实网络测量

以下是此前已完成并保存的结果，本轮没有重新扫描。官方 v3.4.2 wheel，同一主站 `111.230.186.52:7709`，3200 只 A 股，元数据和连接预热后测量，三次取中位数。它们不包含 3062 只股票的 `0x0fc5` 竞价查询。

| 场景 | 秒 |
| --- | --- |
| 快照，16 组 × 200，池 1，外层串行 | 2.858 |
| 快照，16 组 × 200，池 8，外层串行 | 3.063 |
| 快照，16 组 × 200，池 8，外层 8 并发 | 0.404 |
| `full_quotes(3200只)`，池 8，一次调用 | 3.001 |
| `full_quotes`，16 组 × 200，池 8，外层 8 并发 | 0.420 |
| 除权，3200 只，每请求 200 只，池 1 | 5.240 |
| 除权，3200 只，每请求 200 只，池 8，现有内部并发 | 0.607 |

这些结果支持“调度方式有明显影响”，也表明 Python 除权已经能够利用多连接。服务器时延、时间段、返回量和连接状态会影响结果。

原始记录保存在 `/tmp/eltdx-speed.ITPKFE/live-results.json` 和 `/tmp/eltdx-speed.ITPKFE/capital-results.json`。临时目录可能在系统清理后消失，因此关键数据已写入本报告。

## 十、修改范围与实施安排

下表按改动位置汇总范围。具体实施批次见统一改造方案。

| 改动组 | 交付内容 | 主要文件 |
| --- | --- | --- |
| 1 | Python 公共有界调度，消除分组等待，修复分时线程超额 | `crates/eltdx-python/src/batch.rs`，`src/eltdx/api/trades.py`、`bars.py`、`delisted_bars.py`、`minutes.py`、`money_flow.py` |
| 2 | Rust 公共批量执行机制，先接入成交竞价、K 线和分时 | `crates/eltdx/src/services/trades.rs`、`klines.rs`、`minutes.rs`，`operation.rs`，内部调度模块 |
| 3 | 行情、财务、代码表与组合接口的独立分片并发 | `services/quotes.rs`、`corporate.rs`、`codes.rs`，`helpers/*`，`crates/eltdx-python/src/helper_*.rs` |
| 4 | 资金流查询与探测生命周期分离，历史资金流使用 F10 容量 | `hq/domains.rs`、`services/money_flow.rs`、`src/eltdx/api/money_flow.py`，F10 配置与客户端 |
| 5 | 复用桥接、F10、EX/MAC 的线程与 runtime，MAC-EX 动态分配任务 | `crates/eltdx-python/src/service.rs`，`f10/worker.rs`，`ex/worker.rs`，`mac/batch.rs`，Python MAC-EX 客户端 |
| 6 | HTTP/MCP 入口准入、配置说明和诊断 | 两种 HTTP/MCP 实现，示例和文档 |

首批先交付公共基础及两端成交、竞价接口，再按接口族接入 K 线、分时、组合接口和资金流。Rust 调度与父操作生命周期一起完成，Python 原生批量路径保留旧版每请求策略。

### 公共调度的具体要求

- 运行中的请求数和等待执行的任务数都受限。最终结果本身的存储量仍随输入规模增长。
- 线程、连接和队列属于客户端或通道生命周期，可正常关闭，避免进程级永久执行器。
- 多个批量调用共享通道容量，避免每个调用各开一整套工作线程。
- 组合接口嵌套调用时只对实际请求准入，避免重复申请同一容量造成死锁。
- 排队也检查取消和截止时间。发生错误后按原接口错误策略停止提交或继续收集，并确认已启动任务的状态。
- 用户可见结果、重复项、缺失项、raw、来源、元数据版本和已有兼容钩子保持一致。

### 默认配置建议

本报告建议先保持底层库默认 `pool_size=1` 的兼容行为，把全市场与批量示例明确配置为 `pool_size=8`，并让批量调度真正使用这份容量。MCP 已有的池大小 4 继续保留。HTTP 应明确暴露并解释连接池设置。

后续调整库默认池大小需要结合普通池、竞价池和资金流池的总资源开销单独评估。既有 `batch_size` 参数保留原含义，文档分别说明并发数与每请求证券数。若新增 `max_concurrency`，应作为可选的清晰配置，避免要求现有用户立即迁移。

### 简短验证范围

实现时用内存 transport、假服务器或模拟任务覆盖以下项目即可先验证核心行为，不安排多小时全量验收。

1. 前一组有慢任务时，后续证券能够在空闲连接上提前开始。
2. 池容量 1、8 与较大的显式 `batch_size` 下，线程数和未完成任务数有明确上界。
3. 乱序完成后仍保持输入顺序、原重复项策略、自定义返回值和错误处理。
4. 取消、超时、客户端关闭后没有残留在途任务或重复释放的 pin。
5. 分页、空页、前缀返回、换主机恢复及共享重试预算不被重置。
6. 全行情可选深度失败时保留现有降级，必需数据缺失仍按原策略报错。

真实网络复核只需选择小样本、同一来源、固定返回范围，分别记录冷启动与预热结果。竞价接口额外记录证券数、总请求数和总页数，才能判断耗时来自调度、主站延迟还是分页工作量。

建议诊断同时记录进入接口、获得连接、发送完成、开始接收、接收完成和解析完成的时间，以及运行中任务数、排队任务数、实际连接数和恢复次数。这样可以区分等待连接、网络延迟、分页和解析的成本，后续优化也有可比较的数据。

## 最终判断

**eltdx 已有可用的多连接基础设施，上层多个接口仍未充分利用。第一阶段应修复批量调度、Rust 整批单连接以及分时等待线程过多的问题，随后处理资金流锁和临时线程、runtime 的复用。**

实际收益需要按接口和工作量衡量。现有证据足以确定具体可改代码，截图中的全市场竞价速度差距仍缺少同条件测量。
