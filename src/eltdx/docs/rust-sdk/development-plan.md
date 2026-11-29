# Rust SDK 分阶段开发计划

> **For agentic workers:** 执行时使用 `superpowers:subagent-driven-development` 或 `superpowers:executing-plans`，按独立任务实施与审阅；本文件中的复选框记录开发进度，不代表本次文档工作已经实现。

**Goal:** 交付不依赖 Python 的 Rust SDK，并逐域让现有 Python API 复用同一份 Rust 业务逻辑。

**Architecture:** 新增 `crates/eltdx` 作为公开 API 和共享业务实现，复用已有 protocol/runtime；PyO3 只保留兼容与转换。HQ、F10、EX、MAC、离线文件按边界分离；操作上下文和所有权语义贯穿实现。

**Tech Stack:** Rust 2021 / MSRV 1.89、现有 Tokio/bytes/encoding_rs/flate2、PyO3 0.29.2 兼容绑定、Python >=3.10；HQ 统计 ZIP 依赖在 P2 验证锁定，F10 HTTP 依赖在 P3 验证锁定。

**Spec:** [架构设计](architecture.md)、[公共 API](public-api.md)、[能力矩阵](capability-matrix.md)、[验证规范](verification.md)、[内部执行与兼容实现](execution-and-compatibility.md)、[HQ 接口规格](hq-api-spec.md)、[扩展接口规格](extension-api-spec.md)、[逐项兼容案例](compatibility-cases.md)、[决策与默认值](decision-register.md)、[Python 基线](python-baseline.md)。

## 0. 执行规则

- 所有命令、接口和测试示例均是实施计划，除文档中明确列出的检查外，本轮未运行。
- 修改代码前确认实际 HEAD 与基线 `af471f1` 的差异；不要覆盖用户修改。需要分支时使用 `codex/` 前缀。
- 每个任务先补可失败的行为测试，再实现；按用户明确要求，T01–T30全部实现代码完成之前不执行任何测试、构建或网络验证。全部实现完成后统一运行全套测试及构建矩阵；静态审阅不作为通过证据。
- 每个任务形成独立可审阅变更；提交前检查 diff、范围和测试证据。不得自动发布、打 tag、合并或上传包。
- 默认 `features=[]` 仍提供 HQ；`serde/offline/f10/ex/mac/full` 定义按架构文件，`mac` 启用 `ex`；没有预留但不可用的 async feature。
- 不修改已提交黄金输出以配合错误实现；更新必须说明语义变化、独立来源和新旧差异。
- 共享算法迁移后删除重复实现前必须通过 Python 兼容回归；暂时保留的兼容算法必须有清单和退出条件。
- Python 的安装、导入、参数、返回模型、异常、缓存、自定义 transport、关闭后重连、降级与文件行为以原契约验收。已有缺陷的修复独立记录；新 Rust API 的严格语义不能未经决策就改变 Python 默认。
- 新 Rust 采用整次操作的总期限/累计尝试预算；Python 兼容 policy 保持旧逐请求 timeout、原计时起点及各层次数限制，不能把默认 8 秒改成全流程 8 秒。共用业务算法，详见架构 5.4。
- 关闭后的 Rust 会话不重开。Python 旧重开行为通过新建 generation 兼容。
- 任务结束同步文档源与包内镜像，运行文档链接/镜像检查。
- 跨会话恢复点维护于 [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md)：每阶段、每个进度提交后更新下一步、待办和验证延迟状态。

### 0.1 任务证据格式

每个实现任务的评审记录包含：任务 ID、基线/提交 SHA、涉及需求、运行命令、退出码、用例计数、跳过原因、结果摘要、待解决问题。只写“通过检查”不够；在线验证必须单列，不与离线测试混记。

### 0.2 需求追踪

| ID | 要求 | 首要任务 | 证明方式 |
| --- | --- | --- | --- |
| R01 | 两个产品独立安装与使用 | T04、T28–T29 | 无 Python 的 Rust consumer + 无 Rust 工具链的 wheel consumer |
| R02 | Rust/Python 共用业务 | T12、T18、T23、T27 | 同语料差分 + 旧 facade 回归 |
| R03 | owner/pin/pending 无遗失 | T05–T07 | 确定性竞态、Drop/close 行为 |
| R04 | 操作期限含 startup/队列/子请求 | T06、T08 | 受控时钟/loopback 超时 |
| R05 | metadata 不跨 client 污染 | T09–T10 | 并发多 owner 精度用例 |
| R06 | 顺序、缺失、分页完整性 | T11–T14 | 空页/短页/重复/截断样本 |
| R07 | 单位、日期、复权明确 | T03、T10、T16 | 值与原始位级样本 |
| R08 | 订阅正确持有/释放连接 | T15 | 启停/续订/gap/fanout 测试 |
| R09 | F10/EX/MAC 边界与无损数据 | T19–T20、T24–T26 | 请求黄金、动态列、未知位 |
| R10 | 文件读写/下载安全且有界 | T17、T21–T22 | 截断/ZIP/索引/对齐故障样本 |
| R11 | 兼容行为有明确决策 | T01–T03 | 冲突记录与版本化策略 |
| R12 | 可发布、可复验 | T28–T30 | package/consumer/证据清单 |

## 1. 阶段依赖与可交付物

```text
P0 T01–T03
  -> P1 T04–T10
    -> P2 T11–T18 -> 可用的 HQ Rust SDK
      -> P3 T19–T23 ─┐
      -> P4 T24–T27 ─┴-> P5 T28–T30 -> 全范围候选版本
P6: 独立设计与实施真正 async / 原生 CLI / 服务端
```

P3 与 P4 可由不同人员并行；公共类型、owner 和 operation 的修改必须经过共同评审。T18、T23、T27 是各自阶段的 Python 迁移验收，不能拖到最后才发现兼容问题。

## 2. P0：可复现基线和契约

### T01：修正验证入口，建立源码与能力快照

**文件：** 修改 `scripts/unified_test.py`、`tests/contracts/test_unified_test_plan.py`；新增 `tests/contracts/test_command_registry_consistency.py`、`tests/contracts/manifests/rust_sdk_migration.json`。

**输入：** 当前 26 个 wire code、25 项 Python registry、目录124项、现有测试分组。

**产物：** 不混淆计数的清单、可解析且可收集的离线测试入口、迁移状态逐项记录。

本轮已提供的静态输入是 [Python API 快照](baseline-python-api.json)，生成方法见 [基线说明](python-baseline.md)；它不是下面尚需实施的运行期反射与行为测试。

- [ ] 加测试：runner 中每个 `file::test_name` 均能由 pytest collection 解析；先让旧的 `all_22_commands` 节点失败。
- [ ] 修为实际 `test_differential_matrix_covers_all_commands`，保留原测试语义。
- [ ] 清单对每条能力记录 `id/source_files/feature/stage/status/fixtures/compatibility`，wire code 独立字段；money_flow 缺 registry 不是通过改数字掩盖。
- [ ] 校验静态快照的签名、默认表达式、导出、属性及模型字段；补真实 import/继承/decorator/dataclass/enum 反射记录，不能把候选定义计数当稳定接口数。
- [ ] 新增 registry 集合差异断言：显式记录允许的差异及原因，不硬编码“所有集合都相等”。
- [ ] `migrated` 记录的 `sdk_evidence` 必须指向 `crates/eltdx/src/lib.rs::PublicSymbol`，并解析为 crate 根的公开声明或单符号 `pub use` 重导出；不得用私有父模块中的声明、注释或字符串文本充当证据，且 `lib.rs` 必须列在该记录 `source_files`。协议层 wire 支持不能充当 SDK 实现证据。
- [ ] `compatibility` 必须是 pytest 默认文件规则（`test_*.py` 或 `*_test.py`）可收集的精确节点，节点路径匹配模块级 `test_*` 函数或一个顶层 `Test*` 类中的 `test_*` 方法；不接受嵌套测试类。排除定义了 `__init__` 或 `__new__`、设置 `__test__ = False` 的测试类，以及被标记为 fixture 或设置 `__test__ = False` 的函数，不得仅凭 AST 中任意同名节点通过。
- [ ] Python 模块覆盖按来源分别校验：`frozen_static_baseline` 必须映射到冻结快照模块；`migration_manifest` 必须以 `record_id` 绑定具有合法迁移状态的记录且模块路径出现在该记录 `source_files`；`compatibility_contract` 的精确 pytest 节点或测试模块级导入必须显式导入对应 `eltdx` Python 模块，其他测试函数的局部导入不得代替。
- [x] `test_unified_test_plan.py` 和 `test_command_registry_consistency.py`：最终 CI wheel 的[Stage180](unified-validation.md#stage180-final-python-contracts)通过 29 条，原始日志含收集数和具名结果。

### T02：补充独立样本与差分基线

**文件：** 新增 `tests/fixtures/sdk/` 的 JSON/二进制数据及 `tests/contracts/test_sdk_fixture_inventory.py`；复用 `scripts/fixtures/canonical.py`、`differential.py`；修改现有 fixture 索引时保留来源。

**产物：** `case_id + source_type + source_revision + request + response + expected + evidence_level`；来源类型区分 capture/synthetic/reference。

先把 [COMP 兼容案例](compatibility-cases.md) 中本域案例落到这里的 fixture 目录；每例同时保存新 Rust 与旧/新 Python 的预期，不能只比较两个都调用同一新 Rust 函数的输出。

- [x] 先检查现有 25 normal +12 extra 生成样本与提交样本的映射，列出 money_flow、非空 category22、EX/MAC/F10 的实际缺口；逐样本来源和 SHA-256 见 `tests/fixtures/sdk/inventory.json`。
- [x] 为批量重复/乱序/缺失、短页后还有数据、日期跨日、ETF/债券精度、无效压缩、ZIP/DAT、重复 F10 列和未知 MAC bit 建立具体样本，位于 `tests/fixtures/sdk/cases/`。
- [x] 期望值来源与独立性逐例记录；既有 Python 生成的期望只标为回归基线，不标为独立 oracle。
- [x] category22 没有非空实测响应时标为实验能力，不伪造“已实测”记录，也不阻止稳定 `0x0FFC` 日资金流和 F10 历史资金流路径。
- [x] 安装最终 CI wheel 后运行 `test_sdk_fixture_inventory.py`、`test_differential.py` 及 `test_static_fixture_inputs.py`：Stage180 修复语料换行及清单后通过 148 条，保留首轮散列失败记录。

实现与测试源码已完成；上述测试执行按用户要求推迟到 T01–T30 全部实现代码完成后统一进行。当前库存导出脚本只生成来源/哈希清单，不调用协议解析器。

### T03：冻结差异决策、单位和代码规范化

**文件：** 维护本目录 `public-api.md`、`capability-matrix.md`；新增 `tests/fixtures/sdk/policy/{price_limits,normalization,units,dates,legacy_boundaries}.json` 和 `tests/contracts/test_sdk_policy_fixtures.py`。

**产物：** 每项冲突有明确新 Rust 行为、Python 兼容方式、证据和变更条件。

- [x] 涨跌停规则逐一记录主板 ST、注册制 ST、北交所上市阶段、指数、退市整理等案例；已在 2026-11-29 的测试分支接入有日期的交易所规则及上市窗口，缺少必要上下文的证券继续返回 `UnknownRule`。
- [x] 有争议且无法证明的场景返回 `Unknown`/明确错误；不默认选一份现有实现当权威。
- [x] 将 today_batch 不支持、裸代码推断遗漏、不同名多 DAT 选择、按位置关联指数、吞错缓存空值分别建立回归样本。
- [x] 为每个已知缺陷注明“新 Rust 可修正”与“Python 仍兼容/另行批准修复”，不能因共享实现就自动改变 Python 行为。
- [x] 明确 Rust `SecurityId` 的严格构造与 Python lenient alias/默认值转换；定义价格/量/金额/比例和时区来源。
- [x] 冻结 Python 每请求 timeout、startup 计时起点、预取/分页/补查的独立尝试限制，以及 `max_pages=None`；新 Rust 总期限另立规则，不能混用预期。
- [x] 按 [决策清单](decision-register.md) 审核默认值和E类待证据项；尚无开始实现的业务域，T03 已列出无证据时的明确限制。
- [x] 审阅所有样本是否能由不看实现的人判断期望；完成后再进入依赖这些规则的任务。最终执行验证按用户要求延期。

## 3. P1：独立 SDK 基础与运行时契约

### T04：新增 crate、稳定类型与纯配置构造

**文件：** 新增 `crates/eltdx/Cargo.toml`、`src/lib.rs`、`client.rs`、`config.rs`、`types/{mod,security,time,numeric,raw,batch}.rs`、`error.rs`；修改根 `Cargo.toml`；新增 `crates/eltdx/tests/config.rs`。

**接口：** `TdxClient::builder() -> ClientBuilder`；`ClientBuilder::build() -> Result<TdxClient>`；公共类型按 API 文档；不立即导出未实现服务。

- [ ] 测试非法负数/零容量、host/port、互相矛盾的 pool 配置；验证失败不创建线程/网络。
- [ ] 测试默认 `build()`、clone、未启动 close 和第二次 close；不得依赖真实主机。
- [ ] 实现验证后私有字段、窄枚举和 `#[non_exhaustive]` 错误种类；不得暴露 `python_kind` 给新 SDK。
- [ ] 定义最低依赖和 feature 表；基础 crate 默认不拉 PyO3 或 HTTP。默认 HQ 所需内部 ZIP 解码在 T17 经验证后加入，不依赖公开 offline feature。
- [x] `cargo test -p eltdx --test config --locked`、`cargo tree -p eltdx --edges normal,build --locked`：[Stage179](unified-validation.md#stage179-plan-commands) 在冻结候选通过 13 条配置用例，并核对默认生产依赖树。

最小测试形状（对应类型落地后执行）：

```rust
#[test]
fn build_and_close_without_network() -> eltdx::Result<()> {
    let client = eltdx::TdxClient::builder().build()?;
    let clone = client.clone();
    client.close()?;
    clone.close()?;
    Ok(())
}
```

### T05：修复底层 pin/pending 交接

**文件：** 修改 `crates/eltdx-runtime/src/engine.rs`、`pin.rs`、`supervisor.rs` 及所属 inline tests；新增 `crates/eltdx-runtime/tests/pin_handoff.rs`，必要时提取最小测试夹具。

**接口：** 现有公开 typed 方法保持；内部未交付 pin 必须退还；取消确认和正常完成共享唯一终态。

- [x] 用 barrier/channel 固定 pending drop 和“pin 已打开、结果尚未发送”的取消顺序；源码也覆盖失败结果发布前已排队的取消，公开回环以 channel 协调，不使用短 sleep。
- [x] 为“先成功后取消”“先取消后成功”“成功发送失败”“PendingPin 未 wait 就 drop”及失败结果交付竞态编写源码用例。
- [x] 源码断言成功 grant 只有一个所有者，释放后 active leases=0；取消/未交付后归零，后续 pin 可重新取得且重复 release 无效。
- [x] 为 pending request 丢弃添加非阻塞取消登记；源码覆盖取消确认超时触发现有 fail-closed 路径，并避免把成功结果误认为仍在执行。
- [x] `cargo test -p eltdx-runtime pin --locked`：Stage179 通过 27 条；Stage167 的 Linux 完整 runtime 运行通过 136 条单元及集成用例，含 FIFO/fencing 回归。

### T06：增加原始回复与绝对执行期限

**文件：** 修改 runtime `engine.rs`、`request.rs`、`deadline.rs`；新增/提取 `execution.rs`；新增 `crates/eltdx-runtime/tests/deadline.rs`。

**接口：** runtime `RawReply`、携带绝对 deadline 的提交 options、原始 pending/reply；现有 `execute(CommandRequest)` 继续兼容。

- [ ] 用可控 loopback 验证首次启动、排队、发送、重试共用同一 deadline；deadline 在开始前过期则不建连。
- [ ] 新路径不得提前调用旧全局精度 parser；原始回包包含请求/epoch/slot/generation/host上下文。
- [ ] 检查 raw reply 交付、丢弃和 parse error 后的预算释放，故障不得留存 lease。
- [ ] 旧 typed execute 使用共同原始执行机制后调用旧 parser，避免两套调度器。
- [x] `cargo test -p eltdx-runtime --test deadline --locked`：Stage179 通过 5 条；原有 close/retry/memory 回归见 Stage167 完整 runtime 日志。

### T07：SDK owner 与关闭状态机

**文件：** 新增 `crates/eltdx/src/session.rs`、`hq/executor.rs`；修改 `client.rs`；新增 `tests/lifecycle.rs`。

**接口：** 私有 `SessionOwner`；公开 `TdxClient::close(&self) -> Result<()>`，`PinnedSession` 不 Clone；所有子服务共享 owner。

- [ ] 先测 clone A close 后 clone B/子服务拒绝新操作；并发 close 只执行一次实际 shutdown。
- [ ] 测试丢弃 client 但仍持有服务句柄/订阅时 owner 按契约存活；最后 owner drop 触发停止，worker不反向保活。
- [ ] 正常Rust首次 close 创建 owner 级绝对 shutdown deadline；停止 admission、订阅、各专用池仅使用剩余预算，并发 closer 不重置期限。确认退出后才成功；错误时保留诊断和后续清理机会。Python兼容按原域顺序/独立预算触发分域gate，不提前全局封闭；COMP-013的阶段间并发与首错后可用域须先录制旧基线。
- [ ] 测试 close 期间新请求拒绝、进行中请求被唤醒、pin释放无死锁；多个繁忙池和并发 closer 的总耗时不能累加为每池完整 timeout。
- [ ] Python 兼容关闭单独冻结主 transport→资金流→竞价的旧顺序、各阶段期限和异常投影；私有 shutdown policy 复用清理状态机，不能给 Python 强套 Rust 总 1 秒。多池繁忙用例分别验证两种预算规则。
- [x] `cargo test -p eltdx --test lifecycle --locked`：Stage179 Windows 和 Stage167 Linux 均通过同一组 3 条行为用例。

### T08：操作上下文和错误边界

**文件：** 新增 `src/operation.rs`、`policy/retries.rs`；修改 `error.rs`、`hq/executor.rs`；新增 `tests/operation.rs`。

**接口：** `OperationOptions`、`CancellationToken` 公共；`OperationContext` 和执行 policy 私有；正常 Rust 网络方法最后参数 `&OperationOptions`。`RustPublicExecutionProfile` 使用总预算，`PythonLegacyExecutionProfile` 保留旧计时；两者共用业务循环。

- [ ] 在公开方法入口、输入验证之前记录 Instant，deadline 从该入口推导；有界验证、metadata、分页、fallback 共用预算，不重置期限。
- [ ] 测试第二页开始前超时、第二次拆批前取消、wire retry与host failover总次数达到上限、取消不影响其他操作。
- [ ] 错误记录 kind/phase/operation/command/host/attempt/source；不得把所有错误降为字符串。
- [ ] 将 close 与业务 token 分开；已经取消的 token 不能阻止释放。
- [ ] 通过 `#[doc(hidden)] pub mod __python_compat` 暴露窄绑定桥接（跨 crate 不能用 `pub(crate)`），内部创建 legacy policy；无 PyO3 依赖、不新增 feature，普通 Rust API 不提供 legacy 切换，此桥接不承诺 SDK 公开稳定性。
- [ ] 增加双 profile 对照：两页分别低于单请求上限、合计超过总上限时，Rust 超时，旧/新 Python 成功；预取、补查、空值 fallback 次数及无限页选项按各自契约验证。不得给 Python 暗加累计尝试上限。
- [x] `cargo test -p eltdx --test operation --locked`：Stage179 通过 3 条。

T04–T12 的跨 crate 类型与执行顺序按 [内部实施规格](execution-and-compatibility.md) 实现；`RequestPermit` 将旧启动后计时与新绝对期限交给共同 runtime 执行，业务循环不自行重置 timeout。

### T09：无全局状态的解析上下文

**文件：** 修改 `crates/eltdx-protocol/src/{unit,response}.rs`、相关 `commands`；新增 `context.rs`；新增 `crates/eltdx/src/hq/decode.rs`、`tests/precision_isolation.rs`。

**接口：** protocol 定义 `PricePrecisionSource`/`ParseOptions`/`parse_with_context`；legacy `parse` 暂保留；新 SDK 只用显式路径。

- [ ] 同一证券在两个 resolver 提供不同精度，交错/并发解析仍分别得到正确结果。
- [ ] 新证券列表解析不写全局；旧入口兼容 wrapper 行为有单独测试。
- [ ] 精度依赖整次 operation 捕获的单份 snapshot，所有分页/拆批/fallback 使用同一版本，不在每条请求或记录中重新读可变共享表。
- [ ] `include_raw=false` 不创建永久 record hex；对保留字段进行语义和位级对照。
- [x] `cargo test -p eltdx-protocol context --locked`、`cargo test -p eltdx --test precision_isolation --locked`：Stage179 分别通过 18 条和 2 条。

### T10：元数据加载、单位投影和时钟

**文件：** 新增 `src/metadata/{mod,store,snapshot,precision}.rs`，`src/types`；新增 `tests/metadata.rs`、`tests/units.rs`。

**接口：** 私有 market snapshot store，public typed value 投影及来源信息；同 key single-flight，独立等待者取消。

- [ ] 测试市场完整分页后原子发布；中途失败不标记已完成，不清除旧好版本。
- [ ] 测试刷新期间已开始请求仍用旧snapshot；两个owner互不污染。
- [ ] 参数化股/手、万元/元、百分比/比值、f32位模式、债券精度、跨日时间；未知单位不猜。
- [ ] 注入时钟验证上海日期边界与 metadata 过期，不改系统时钟。
- [x] `cargo test -p eltdx --test metadata --test units --locked`：Stage179 通过 6 条。

## 4. P2：HQ 完整业务及第一批 Python 迁移

本阶段的完整签名、query默认值、结果字段/单位、EOF及case映射以 [HQ逐接口规格](hq-api-spec.md) 为约束；[决策清单](decision-register.md) 固定拟议新Rust的扫描/批量/尝试上限。新类型进入实现时先补可编译定义，再让后续任务使用。

### T11：代码表、批量快照与缺失结果

**文件：** 新增 `src/services/{codes,quotes}.rs`、`types/batch.rs`；新增 `tests/{codes,quotes_batch}.rs`。

**接口：** `quotes().snapshots(&[SecurityId], &OperationOptions) -> Result<SnapshotBatch>`；按输入索引保留重复；缺失策略见 public API。

- [ ] 测试一次全返回、部分缺失、返回乱序、重复输入、未知响应代码、重复冲突响应。
- [ ] 按 T02 用例实现二分补查，最多32次额外补查并服从操作总预算；具体兼容阈值见矩阵。
- [ ] strict 在确认缺失时返回带原因的结构化错误；allow_partial 用槽位保留缺失原因。两种策略的损坏数据、取消和主请求连接失败都返回错误，不伪装为 missing。
- [ ] 证券全表遇短页继续、空页停止、重复页/无进展报错；不先依赖 count 才能翻页。
- [x] `cargo test -p eltdx --test codes --test quotes_batch --locked`：Stage179 通过 17 条。

### T12：第一条跨语言业务链

**文件：** 修改 `crates/eltdx-python/Cargo.toml`、绑定 `lib/request/response/transport`，新增 `service.rs`；修改 `src/eltdx/api/quotes.py`、`codes.py`、`client.py`；新增 `tests/contracts/test_sdk_quote_bridge.py`。

**接口：** native service 经绑定兼容桥接调用共享 Rust，输出原 tuple/dataclass；Python 特有别名、异常映射与逐请求计时保留。

**实现状态（2026-11-16）：** quote/code bridge 源码和兼容边界审阅完成；测试源码已补齐，所有测试、构建和验证按用户要求延至 T01–T30 实现代码完成后统一执行。普通快照响应保留服务器顺序；恢复结果按 Python facade 的代码队列重组。

- [ ] 用同一 fake/loopback 数据比较旧 Python facade、Rust service 和新 Python facade，字段/顺序/异常/原值全部相符。
- [ ] GIL 释放、KeyboardInterrupt、`__cause__`、自定义 Transport仍被验证；回调不得在持GIL的阻塞I/O中运行。
- [ ] 将旧算法从 native 常规路径移除，兼容 custom transport 路径显式标注和覆盖。
- [x] 运行 `test_client.py`、`test_helpers.py`、`test_sdk_quote_bridge.py` 和 `test_native_errors_contract.py`：Stage180 以最终 CI wheel 通过 152 条。
- [ ] 运行 SDK quote测试，证明 Python绑定变化不改变Rust consumer API。

### T13：K线、退市K线与分钟线分页

**文件：** 新增 `src/services/{klines,minutes}.rs`，完善 `types/time.rs`；新增 `tests/{klines,minutes}.rs`。

**接口：** 稳定 query/options + page/complete结果；raw多页按页映射；周期与跨日按协议保留。

- [x] 已编写短页/空页/重复页、max_pages、无进展、start偏移及总deadline的测试源码；执行延期。
- [x] 已编写周/月/季/年、category8、HQ/EX/MAC时间差异HQ部分的测试源码；结束标签真实跨日并保存source_time。
- [x] 退市结果raw保留首页，普通聚合legacy raw清空；Rust逐页payload/wire保留响应顺序，逐条range对应输出顺序。
- [x] 无效日期、畸形计数、尾部数据按照协议parser契约处理；已编写边界测试源码，执行延期。
- [x] `cargo test -p eltdx --test klines --test minutes --locked`：Stage179 通过 23 条。

T13实现源码与自审已写完，尚未编译或运行；待T01–T30全部实现代码完成后统一验证。M25–M40及M98–M99已接入公开Rust服务，Python迁移仍由T18完成。

### T14：逐笔、竞价、开盘撮合与金额流

**文件：** 新增 `src/services/{trades,auctions,money_flow}.rs`；新增 `tests/{trades,auctions,money_flow}.rs`。

**接口：** typed记录和批量列视图分别明确；开盘撮合按服务器时间/记录性质判定，日内资金流专用策略。

- [x] 已写逐笔全量逆转页序而保留页内序、混合记录/盘后成交源码及合成用例；执行延期。
- [x] 已写Rust today/history列批量及纯转换；Python native today_batch与all_today_batch已支持当日批量，单页和聚合真实传输回归测试通过。
- [x] 已写竞价原序列/秒/f32原位保留及可追踪开盘撮合，不添加固定时间窗过滤；执行延期。
- [x] 已写代码3/整批min(n,8)×3≤24/操作额外预算的原子授权、独立空值策略及合成用例；执行延期。
- [x] 当前未暴露历史区间stub，P3 F10 T20实现后启用；category22仍为实验路径。
- [x] `cargo test -p eltdx --test trades --test auctions --test money_flow --locked`：Stage179 通过 25 条；`0x0ffc` 非空生产取证单列于 Stage168。

T14全部13方法实现及自审源码已写完：M41–M52/M100。专属惰性池、owner物理连接上限、备用探测关闭和错误链一并实现；没有运行编译或测试。测试源码均为合成输入，完整0FFC真实抓包仍缺失。Python迁移及legacy计时/次数/raw投影由T18继续，不能以此任务状态声称两种语言已验证兼容。下一任务T15。

### T15：订阅、单消费者分发和 gap

**文件：** 新增 `src/subscription/{mod,dispatcher,cursor,lease}.rs`；修改 `services/quotes.rs`；新增 `tests/subscription.rs`。

**接口：** `subscribe(&ids, &SubscriptionOptions, &OperationOptions)`；`Subscription` 唯一所有者、typed `PushEvent`；`SubscriptionOptions` 设置长期队列容量、续订间隔和 gap 策略，建立订阅的总预算单独传入。

- [x] 已写metadata预取、静态容量预检、100代码分组/总期限获取及全部回滚源码；执行延期。
- [x] 已写第二组启动失败、动态占用及失败续订回收用例源码；整轮续订成功后才发布，执行延期。
- [x] 已写唯一dispatcher精确源路由、独立订阅与Python独占raw reader；保持原overflow计数/异常投影，执行延期。
- [x] 已写按接收顺序保留跨日游标回退和独立gap控制状态，以及相关源码用例；执行延期。
- [x] 已写close/Drop/父close/无owner环、慢消费者、溢出、源丢失及同源重同步成功/失败用例源码；执行延期。
- [x] `cargo test -p eltdx --test subscription --locked`：Stage179 通过 19 条。
- [ ] 真实 1000 证券在线用例单列 opt-in；离线用例不替代该生产观察。

T15实现及限定源码自审检查点为`e35b5f2`，M24此前检查点为`e995825`。这里只关闭源码实施，不表示编译或运行通过；没有执行测试、构建或等价检查。下一任务T16。

### T16：股本、复权、交易日和涨跌停策略

**文件：** 新增 `src/services/{corporate,limits}.rs`、`adjustment/{mod,factors,apply}.rs`、`calendar/{mod,service}.rs`、`policy/limits.rs`；新增 `tests/{adjustment,calendar,price_limits}.rs`。

- [x] 已写strict prefix续取、原声明/事件位保留、财务31字段/稀疏投影和共享32次恢复源码及用例；执行延期。
- [x] 已写scale+offset、同日原序、anchor/窗口/qfq/hfq及K线单位/来源保持源码与独立仿射预期；执行延期。
- [x] 已写指定指数完整日线、owner不可变缓存、覆盖区间、午夜/清除/失败发布和父close源码与用例；无weekday回退，执行延期。
- [x] 已写0452实际条数分页与空EOF、未知identity/f32位保留、有效日期profile应用及UnknownRule默认；六个T03冲突case源码保持未知，旧Python兼容映射由T18继续。
- [x] `cargo test -p eltdx --test adjustment --test calendar --test price_limits --locked`：Stage179 通过 14 条。交易所实际参考价和限制类型另见 Stage176 取数清单。

T16源码检查点`6fa4bc7`/`84061e7`，另有`tests/corporate.rs`与私有用例源码。M60返回Result传播Clock错误的规格补正见decision-register；没有运行任何编译或测试。后续T17源码已在`88b9036`接续完成。

### T17：服务器文件、统计文件和公司资料

**文件：** 新增 `src/services/{resources,company_info,session,health}.rs`、`src/stats.rs`；新增 `tests/{resources,company_info,stats}.rs`。

- [x] 内部 ZIP 库选型：锁定 MSRV、feature、许可证；用重复条目、加密、压缩/展开大小限额、截断及压缩膨胀语料验收。默认 HQ 构建支持该解码。见[依赖决策](dependency-decisions.md)及[Stage178](unified-validation.md#stage178-zip-decision)。
- [x] 同一文件全程pin；offset/长度/host及物理连接身份校验源码与边界用例已写，整块结尾在预算允许时空块探测；执行延期。
- [x] 有界下载返回 `DownloadResult { data, completion, next_offset }`；到 max_bytes 且 EOF 未证实时为 `LimitReached`，只有 EOF 证据才为 `Complete`。严格方法、分配/来源限额、pin清理源码已写；执行延期。
- [x] 零/精确/超限、短/空块、offset及lost-pin不换源用例源码已写；stats上限加一且解压前拒绝。Python旧截取/逐请求/None行为由T18适配；执行延期。
- [x] 统计文件解析保留源身份、日期、计数字符串与单位，95%/主日期规则留给T18；默认HQ注册唯一ZIP及GBK源码。
- [x] 公司GBK字节范围/有损诊断、会话控制字段、ping/probe及公开客户端用例源码已写，执行延期。
- [x] `resources`、`company_info`、`stats` 用 `cargo test -p eltdx --locked` 逐目标执行：Stage179 合计通过 32 条。
- [x] 同一命令加入 `--test hq_loopback`，Stage179 通过 4 条，含公开 Client 的非空查询、分页和故障后关闭。

T17 源码检查点 `88b9036`。Stage178 核对冻结候选的 ZIP 依赖锁、归档和源码许可证，以及 Stage167 已执行的相关行为用例；上述逐命令验收仍按实际运行记录核对。

### T18：P2 Python 回迁及可用版本验收

2026-11-17第三十四段：`8051295`订阅检查点后，installed-wheel consumer、block-meta本机差分/错误和薄helper兼容用例已写；六项manifest补证据，新增M01–M100源码索引。T18源码范围完成，编译/测试/安装/可用版本验收仍未执行，以下验收复选框不表示通过。总数19源码完成/3部分/8未开始，下一步T19；旧P2标签中的三个F10 helper明确归T23。

2026-11-17第三十三段：批量编排已提交`d49089b`；订阅pin分组/激活/游标/续期/派发/run_once/run循环迁入Rust binding，Python保留异常活动上下文、finally清理和custom hooks，复用T15单一push reader。新增19合同函数源码（含参数化），均未执行。manifest仍source-only，下一步全量证据/installed-wheel consumer及后续全部任务，18/4/8不变。

2026-11-17第三十二段：板块已提交`1b49adc`；资本/复权/资金流/K线/分钟/逐笔批量切片、映射和结果拼装迁入binding，保留Python executor生命周期、容量/custom覆盖、原key/zip、分钟一次map和正常资金流batch退出context后构造。新增15合同函数源码及3项manifest补充，全未执行。下一步subscription/完整manifest/installed-wheel consumer，T18仍部分18/4/8；后续范围及验证延期约定不变。

2026-11-17第三十一段：竞价/市场组合已提交`43028a4`；板块全部业务/缓存/文本和DBF/member/query循环迁入binding，Python保留Path/codec/regex/JSON/hash兼容边界、原写入顺序和错误范围。新增17合同源码，未执行。T18还需批量/订阅/manifest/consumer，18/4/8不变；后续全部范围不缩减。

2026-11-17第三十段：daily limits已提交`eaecc51`；竞价/市场统计/当日flow组合和停牌helper、取数小入口接入Rust binding，共用percentage/product。Python旧positional统计与所有原flags/对象/round3/round2保持；新增13 Python/1 Rust合同源码，全未执行。板块/批量/订阅/consumer等继续，T18部分18/4/8。

2026-11-17第二十九段：短线limit/日期/天梯已提交`0725189`。每日涨跌停高层/规则/IPO/除权/事件/前收盘价绑定已写，保留Python旧策略/末条合格K线/异常范围/原顺序，并与strict共用inverse affine；线程调度仍为Python adapter。新增13 Python/1 Rust合同函数源码，均未运行。T18仍部分18/4/8，继续其余HQ迁移和后续所有任务。

2026-11-17第二十八段：短线source/指标已提交`9f66521`；短线limit/连板/天梯、握手日期及row-date/by-code绑定本段已写。lazy分类、等级日期和auction readiness共用，Python保留ST优先/新股名称规则、numeric与排序/校验顺序和日期错误；新增10 Python/1 Rust合同函数源码，全未执行。T18其余daily/auction/market/boards/批量/订阅/consumer仍待实现，18/4/8不变。

2026-11-17第二十七段：短线日期/缓存已提交`6580450`。短线高层get、source查询和字段构造迁入绑定，shared乘积/比值保持legacy round6/空值/转换次数，保留每请求timeout、源顺序与optional错误范围。新增10合同函数源码，全未执行；短线限价/连板/握手日期及天梯仍待完成，T18部分18/4/8不变。

2026-11-17第二十六段：profile已提交`1989d3c`。短线统计dominant date、缺日期分母/并列较晚日期、双文件校验及锁内成功缓存、前交易日字段映射已接入Rust。保留Python精确错误及cause、custom hook/字段对象/二次读取；新增8合同/2Rust函数源码，全未执行。完整短线source/字段计算仍待迁移，T18部分18/4/8。

2026-11-17第二十五段：排行已提交`73436f2`。profile、证券/财务缓存map和每日股本的legacy循环迁入绑定，共用80分批、换手率/乘积和来源标签。保留Python空/失败缓存、ordered key、原对象/属性/hook、统计日期和缺失/nonfinite语义；新增11合同/1Rust函数源码及两项source-only manifest，全未执行。剩余helper/订阅/批量/consumer继续，T18部分、18/4/8不变。

2026-11-17第二十四段：full_quotes/资金流helper已提交`2c6d9f4`。realtime_rank共用count/offset分页循环，Python保持短页EOF、超目标整页、每页名称补充、连续rank和custom count/数值hook；strict继续空页EOF与原限额。新增5合同/2Rust函数源码和排行source-only manifest，均未执行。其余helper/批量/订阅及consumer仍待完成，18/4/8不变。

2026-11-17第二十三段：special limits已提交`9d75306`；full_quotes的80分批与五档深度资格共用、Python原对象/回调合并及M95逐笔资金流档位累计已接入Rust。Python保留重复depth最后项、四字段替换、Exception降级与BaseException传播、自定义对象/原算术及逐请求时序。新增10合同函数源码和full_quotes source-only manifest，均未运行；其余helper/批量/订阅与consumer仍待做，T18部分、18/4/8不变。

源码首段`e3e768c`已写M95纯classify_fund_flow；第二段`d0f8c2c`增加M79–M85首批HelperService；第三段`14f590c`已写M86 profile/M87共享owner有界缓存/clear。第四段`ab5f8bf`增加M92 auction_data/M93 market_stat/M94 today_fund_flow。第五段`4823fb8`增加M88/M89及共享双stat对齐/缓存/parent collector。第六段`f6a99a8`增加M90短线/M91天梯及未执行用例，覆盖服务端就绪/源日期/单位/可选补扫/UnknownRule天梯诊断。第七段增加M96/M97板块、显式来源/固定HQ下载、内部文本/DBF解析、owner有界缓存、raw/display/excluded及8组公开用例源码。完整Python/native回迁、真实manifest迁移证据及consumer/example仍待完成，T18仍部分；已有M79–M97共19/19方法首批源码不等于完整T18或验证通过。全部执行验证延期，详情task-18-report。

**文件：** 新增 `src/helpers/{mod,market,boards,shortline,profile}.rs` 和 `tests/hq_helpers.rs`；对上述服务及 HQ helpers 逐一修改 `src/eltdx/api`、`helpers`、`equity.py`、`workday.py`、`stats.py` 和 native 桥接；新增域级差分测试与 `crates/eltdx/examples/hq_query.rs`。

2026-11-17补充源码检查点：板块阶段已提交`1bb3c1a`；hq_query例子及`tests/consumers/rust-sdk/`独立manifest/std-only假服务器/非空分页、重复输入、乱序行情、raw/source和关闭consumer源码已写。均未编译运行，workspace外复制及依赖图/feature/MSRV/package实际验收仍延期；T18的完整Python/native和installed-wheel consumer尚待完成。

2026-11-17第九段：例子/consumer已提交`39c8e3e`。普通/退市K线已新增共享bar_collection分页/排序、LegacyOperation.bars及native服务入口，Python常规标量路径接入；不加整段pin/目录预取/总页数上限，保留短页继续、普通反转页/清raw、退市稳定排序/首raw、原max_pages异常及对齐时机。合同/本机差分用例源码和manifest source-only证据已写，custom transport/自定义标量对象暂留adapter并记录退出条件。没有编译/collection/执行，不能把本次源码记录当作已验证迁移；剩余全部HQ域仍继续推进。

2026-11-17第十段：K线阶段已提交`b5ed0b5`；today/history/recent/aux/sparkline五类分钟线Python/native接入源码及10个合同、7个本机差分/集成函数源码已写。共用分钟请求/解码边界，保留原scalar/负volume、raw记录、resolver与原输入市场推断、每请求默认日期和批量workers；同时补上一段K线raw hex恢复。五项manifest仅增加source-only证据，不升迁移状态；仍未编译/collection/执行。继续其他HQ native域、全量manifest及installed-wheel consumer，T18仍部分。

2026-11-17第十一段：分钟线已提交`ac99b99`；session握手/心跳、公司目录/内容四入口Python/native源码及7个合同、4个本机差分集成函数源码已写。共用Rust域请求/解码，保留原raw/session快照/日期、显式市场、旧GBK及字节范围规则；本地ping保持不加载native的transport adapter。四项manifest仅增source-only证据，全部验证延期；T18仍部分，继续目录count/list/筛选统计和其余HQ域。

2026-11-17第十二段：session/company已提交`2cbcd53`。目录count/list与股票/A股/ETF/指数/ST的native纯筛选/统计源码已写，strict/legacy共用Rust边界与选择器；保留原行引用、市场顺序、Unicode ST、limit=0、旧日期/精度registry副作用及自定义属性/异常/求和时序。新增11个合同、7个本机差分集成函数及1个Rust用例源码；两项manifest仅增source-only证据，全部未执行。T18仍部分，继续其他quotes/latest_suspended、其余HQ域、manifest总核对与installed-wheel consumer。

2026-11-17第十三段：目录/筛选已提交`6fd1e05`。legacy/category/refresh行情、CodeApi.latest_suspended及标准subscription group的pin刷新native源码已写，共用Rust请求边界/停牌位规则，保留原resolver/registry/raw/负值/重复及无resolver不预取、先预取后pin顺序。新增9个合同/9个本机差分集成函数源码，三项manifest仅增source-only证据；全部未执行。T18仍部分，继续trades/auctions/dailyflow等其余HQ域、helper与剩余订阅编排、manifest/installed-wheel consumer。

2026-11-17第十四段：行情已提交`d3c1215`。today/history逐笔单页、全量/历史bulk、正式开盘撮合共用Rust分页/请求边界及Python/native接入源码已写。保留原逐请求期限/无整段pin、无metadata预取、重复/超count页、页内次序、首base及非finite/raw/日期、空页优先和原max_pages/offset错误。bulk保留分块及usize总量，不构造Python逐笔对象；today bulk仍拒绝，自定义参数/日期/分页覆盖继续逐页adapter。新增14合同/12本机集成/3Rust函数源码及四项source-only manifest，全部未执行；T18仍部分，继续auctions/dailyflow及剩余HQ/helper/订阅迁移、manifest和installed-wheel consumer。

2026-11-17第十五段：逐笔阶段已提交`6544772`。竞价共用Rust请求/响应边界及Python/native源码已写，保留专用pool的原延迟创建/弱回调/主机配置/关闭重建、execute扩展及legacy原time/count/raw/错误语义，不增加目录预取。新增5合同/4本机集成函数源码及1项source-only manifest，全部未执行；T18仍部分，继续dailyflow及其余HQ/native/helper/订阅/manifest/consumer。

2026-11-17第十六段：竞价已提交`fa7e07d`。daily money flow请求/备用源循环共用Rust源码和Python native接入已写，保留原循环预算3/24、skip扣额、cursor、selected/新源错误区别、factory/adopt/close、raw/unknown/multiple/nonfinite/date及自定义回调；不预取目录。新增12合同/6本机集成/3Rust函数及1项source-only manifest，均未执行。批量调度及F10 history仍是后续scope；T18仍部分，继续corporate/equity/calendar/resources/stats/health及其余helper/订阅/manifest/consumer。

2026-11-17第十七段：daily flow已提交`6b4fc0b`。capital/finance共用Rust请求边界和资本prefix cursor/财务二分树已写；Python保留每请求预算、32次恢复、原始响应序/raw、重复项恢复排序/缺失warning、旧字段别名/生成器/属性读取和custom execute。新增15合同/7本机集成/3Rust函数源码及两项source-only manifest，全未执行。外层资本chunk调度暂保留adapter；下一步equity/calendar/resources/stats/health和剩余T18 scope，任务计数18/4/8不变。

2026-11-17第十八段：corporate已提交`851774a`。equity前后复权共用Rust affine算法，保留稳定日期排序、同日原始顺序、offset及Python非finite/非正乘数错误；custom记录/标量/函数覆盖继续兼容adapter。新增9合同/3Rust函数源码及1项source-only manifest，均未执行。下一步calendar/resources/stats/health和剩余T18；总计18源码完整/4部分/8未开始。

2026-11-17第十九段：equity已提交`fc3088e`。calendar有序日期/范围/邻居/包含查询和Python weekday近似已接入共用Rust源码，保留基准加载/缓存/弱引用失效/边界异常及custom对象；新增9合同/2Rust函数源码，全未执行。日历按模块证据记录，不新增124 capability项。下一步resources/stats/health和剩余T18，总数18/4/8不变。

2026-11-17第二十段：calendar已提交`b7ae0d1`。资源单页/metadata及标准内置连接的下载共用Rust请求和分页cursor，保留原pin生命周期、cap0、EOF/cap截断、逐请求预算/raw/换源错误；custom入口保留adapter。新增8合同/2本机集成/1Rust函数及2项source-only manifest，全未执行；继续stats/health及剩余T18，总数18/4/8不变。

2026-11-17第二十一段：resources已提交`4b0d38b`。stats成员的GBK/文本/数值/行解码共用Rust实现，Python ZIP codec/异常cause、原空表/重复错误顺序和custom parser继续adapter。新增8合同/2Rust函数源码及1项source-only manifest，全未执行；继续special limits/health和剩余T18，总数18/4/8不变。

2026-11-17第二十二段：stats已提交`c2ef123`。special limits共用请求/offset扫描和native接入源码已写，保留raw/nonfinite/未知identity/超目标最终页和逐请求行为；6合同/4本机集成/2Rust函数源码未执行。health沿用已迁移heartbeat及zero-native-load本地ping adapter，并补用例。继续全部helpers/订阅/批量、manifest和installed-wheel consumer；18/4/8不变。

- [ ] 在默认 HQ feature 下实现矩阵中的 full_quotes、每日股本/涨跌停价、排行、board_quotes、limit_ladder、market_stat、shortline 和完整 stock_profile_table。现有 profile 仅依赖 HQ 的 full_quotes、证券目录和 finance_batch，不虚构 F10 依赖。
- [ ] 按代码关联指数、市场统计及各批量来源；短线验证服务器日期、09:25、双文件主日期、>=95% 覆盖和前交易日对齐门槛，不能按返回位置猜对象。
- [ ] 主数据链失败返回错误；full_quotes 刷新等已定义的可选补充源失败保留主数据并附诊断，新 Rust 取消/总 deadline 则终止操作。Python 逐请求超时、原可选请求超时降级条件与结果模型按旧样本验收。
- [x] 运行 `cargo test -p eltdx --no-default-features --test hq_helpers --locked`，证明默认 HQ helpers 不暗含 f10/offline；另测可选功能关闭下的公开 API 编译边界。冻结候选的 52 条行为测试见 Stage174，feature 禁用的编译边界见 Stage169。
- [ ] 按域替换算法，不一次删除所有Python实现；更新迁移清单的fixture和实际状态。
- [ ] 保留close/reconnect generation、custom transport、缓存清理、默认参数与异常因果链。
- [ ] 执行相关Python业务测试及native/contract/loopback套件；不得自动包含未声明在线测试。
- [ ] 构建无Python外部consumer运行本地loopback请求、分页、close；记录实际结果。
- [ ] 发布说明只承诺HQ范围；F10/EX/MAC/离线尚未完成时清楚列出。

## 5. P3：F10、离线与跨来源组合

### T19：HTTP 依赖验证与 F10 基础传输

[Stage181](unified-validation.md#stage181-f10-dependency-decision) 核对了冻结候选的依赖选型与跨平台回环结果。系统证书库和实际系统 DNS 的覆盖范围见[F10 传输索引](f10-transport-index.md)。下列源码阶段叙述保留当时状态。

2026-11-17第五段源码交接（stage113，基础58f7664）：worker/probe租约、原预算授权、DNS/TLS/CONNECT、HTTP driver回收、压缩结束与同步OS调用未确认清理边界已作源码复核；补多重Content-Encoding拒绝及三个形状的公共fixture源码，并以[f10-transport-index.md](f10-transport-index.md)绑定真实用例名。T19实现/测试/交接源码范围完成；依赖解析/API/MSRV/license、所有fixture及三平台验收均未执行，以下验收框保持未通过。当前29源码完整/1部分(T30)/0未开始；T30尚需逐服务普通示例与回环映射及最后源码审阅，未开放统一执行。

2026-11-17第四段源码：HTTP检查点`6196df2`后补zlib结束校验、并发connect共用探测/未确认清理保留串行租约、Params整文档限额、可取消JSON保留副本及服务端附加字段；新增相应并发/取消/压缩/redirect源码用例，全部未执行。T19仍部分，19/4/7不变；不将源码进度当作依赖/平台/运行验收通过。

2026-11-17第三段源码：owner检查点`545dd8b`后接入HTTP/DNS/TLS、原预算授权、4-worker准入/取消/关闭确认、CONNECT/IPv4回退/原始字节/三类限额，补公共F10故障用例源码。依赖选择均暂定，完全未执行验证。T19仍部分待源码边界复查和完整证据，19/4/7不变；随后T20必须覆盖157入口。

2026-11-17第二段源码：值层`8a339c0`后增加独立F10 owner/builder/diagnostics与现有RequestPermit授权转移。只完成本地配置/共享关闭和预算接缝，HTTP/DNS/TLS/connect/call/params仍待接线。新增用例未运行，19/4/7不变。

2026-11-17首段源码：在`515a13c`后开始T19，config/json/request/response和公开值层用例已写；保留数字lexeme/重复字段/多表及Python列名碰撞视图。HTTP/TLS/DNS、客户端owner与完整本机fixture仍待实现，T19仅部分。19源码完成/4部分/7未开始，全部执行验证延期。

**文件：** 新增 `src/f10/{mod,http,request,response}.rs`、测试 `tests/f10_http.rs`；修改crate feature/dependency；测试依赖评估记录放 `docs/rust-sdk/dependency-decisions.md`（实施时创建）。

- [x] 本地 HTTP/HTTPS/代理验证 Host/SNI/证书、CONNECT、环境代理、IPv4 优先及 IPv6 回退：四份日志均通过 TLS、代理和回退具名用例。
- [x] 超时和响应字节限制在读取时执行：通过分片读取、压缩展开和连接释放用例；三平台 Rust 树无 Python 绑定，DNS fixture 使用显式配置，无全局替换。
- [x] 已记录固定 HTTP 依赖的 MSRV、feature 树与许可证。F10 压缩复用 flate2 的 Rust 后端；财报与 T17 统计复用同一 ZIP 解码器。
- [x] 已用独立字节预期验证紧凑 UTF-8 JSON、带 BOM 响应，以及业务错误与 HTTP 失败分开。
- [x] `cargo test -p eltdx --features f10 --test f10_http --locked`：Stage179 在 F10 单 feature 下通过 27 条。

### T20：F10 动态结果、端点与历史资金流

2026-11-17第八段源码：入口清单已提交`7b21857`。157入口及其动态结果/typed集合/字段字典/历史资金流源码范围完成；补取消与过期deadline零请求源用例，按Python原实现修正配股Entry/必填日期文档。T20源码完成不代表验收通过，全部执行验证仍延期；20源码完成/4部分/6未开始，进入T22财报集成。

2026-11-17第七段源码：typed market检查点`fc2e7cb`之后新增148单请求公开入口的HTTP调用/返回/关闭用例源码，补开放selector、closed拒绝、非默认参数、三类基金前置报告期。独立字面量wire清单与实际方法调用分层，不把query.to_call当独立预期。新增157入口实现索引并记录Python日期/身份/分页/字段/自定义hook差异；所有用例仍未执行。T20继续静态收尾，19/5/6不变，之后T22–T30；目标active无额度上限。

2026-11-17第六段源码：请求清单检查点`5b67774`后补typed market结果。分页仅认明确zs列，保留逐页Response/附加表/业务码/顶层属性，业务失败终止且标BusinessError；IPO保留Response。补日期校验视图、非法数字/日期诊断、字段单位/证据等级及顺序去重便利视图；新增七组非空/失败/限额用例源码，均未执行。T20仍需完整入口绑定/分支收尾，19/5/6不变；继续T22–T30，全部验证延期。

2026-11-17第五段源码：历史资金流已提交`da1953f`。新增独立字面量请求清单`f10_route_inventory.rs`，覆盖US/HK/SB/bond/industry/futures默认请求、A股分支、30个基金分区、26个market/alias、缓存/全部84频道与8首页tab及估值ReqId分支；仅源码，不宣称执行覆盖率。TopicCompare构造必填有效ID，first查询跳过不可用ID并拒绝失败前置，FundReport分区/date双向立即校验；补用例。尚需完整分支/typed结果细节收尾，T20仍部分，19/5/6不变，全部执行验证延期。

2026-11-17第四段源码：字段字典已提交`e8392a5`。新增独立F10 `MoneyFlowHistoryService`、query/window及保留原始列的`FundFlowRangeSeries`，`history/range`共用单HTTP请求/原owner预算。按COMP-050先反转源行再start/count截取，不排序；修正本任务原“升序”误写。无HQ fallback，保留业务码/附加表/raw，非法日期/有限数字给诊断、未知金额单位保留。新增COMP-050等五组用例源码，未执行。19/5/6不变，下一步逐项核对157入口/全部分支及typed结果，再继续T22–T30。

2026-11-17第三段源码：在`2a9e05d`基础上完成fields/data字面量首版迁移、显式Entry/scope/nhytype/reporttype解析器和全部模板/notes/通配映射；新增字段语义测试源码，未运行。未知单位及银行现金流T088保持未知。历史资金流、157入口全部分支证据/结果收尾尚待完成，T20仍部分，19/5/6不变。

2026-11-17第二段源码：首批入口`5a4185c`后补共享流式字节预算、prerequisite raw合并、分页期限/去重键和报告期校验；两个涨跌停入口及本地日期注入、逐日统计/未知字段模型已写。新增HTTP/route/result用例源码，未执行。fields全量映射、历史资金流和157方法完整路由分支证据仍待完成；19/5/6不变。

2026-11-17首段源码：已新增具名query/endpoint层及美股/港股/三板、债券、行业/期货、报告、新闻、估值和市场分页首批源码。独立身份类型与方法限定section保留不同域的输入语义；多次请求复用原OperationContext。涨跌停梯队、完整字段字典、历史资金流及逐入口路由/结果用例尚未完成，市场聚合与prerequisite边界待收尾。T20仍部分；19完整源码/5部分/6未开始，任何编译/测试/依赖/平台/兼容性验收均未执行。

**文件：** 新增 `src/f10/{client,fields,news}.rs`，完善response，新增 `tests/{f10_results,f10_routes}.rs`；启用money_flow历史区间。

- [ ] 多表、重复/缺失列、标量行、嵌套JSON保留ordered cells和raw。
- [ ] static/hot/page2/qhf9入口表、参数顺序/类型/默认值与原方法逐项对齐。
- [ ] 报告期→报表等依赖调用共享总deadline；资讯读取实际第二结果集。
- [x] 历史资金流指定days；先反转服务端原始记录，再按距最新的start/count切片，绝不按日期sort（COMP-050）；不得改走category22或0FFC。源码已写，执行验收延期。
- [ ] 为约定宽松输入保留Python映射；严格Rust输入另测，不顺便修正BRK.B等旧行为。
- [x] `cargo test -p eltdx --features f10 --test f10_results --test f10_routes --locked`：Stage179 在 F10 单 feature 下通过 29 条。

### T21：本地行情、股本与行业配置读写

**文件：** 新增 `src/offline/{mod,paths,alignment,bars,block,industry,gbbq}.rs`，测试 `tests/{offline_bars,offline_blocks,offline_industry,gbbq}.rs`。

[Stage183](unified-validation.md#stage183-offline-financial-evidence) 将下列条目对到既有 Rust、Python 执行证据和源码。

- [x] `.day`、`.lc1/.lc5` 共用格式、`.5`、EX 日线四种布局逐字节往返；HK amount 同槽 `u32/f32` 均保留，路径用例另核对各后缀。
- [x] 保留残尾前的完整记录，追加（含空输入）拒绝且原字节不变。本版 `write` 按[离线接口规格](extension-api-spec.md)为追加别名，未提供覆盖入口。
- [x] Python 保持追加语义；日线实测仅比较调用前磁盘末条，输入逆序和重复保留，重叠旧行跳过，空输入也先拒绝残尾。分钟与 EX 的追加模式由现有适配路径核对。
- [x] Rust 写入单测覆盖格式默认、显式 flush/sync 以及失败回报；安装 wheel 核对 Python 日线调用 `fsync` 的 hook，分钟和 EX 默认关闭行为由源码核对。证据不证明断电持久性。
- [x] 日期边界及原始位、股/手与债券系数、ties-to-even 以位级记录、前缀表和并列小数用例核对。
- [x] 路径发现只读元数据；板块拒绝越界文件名，Linux 文件用例核对实际及悬空符号链接；GBBQ 用独立模 `2^32` 语料核对 `wrapping u32` 解码。
- [x] 行业配置验证 GBK 替换解码、少列/非六字符代码跳过、六字符非数字保留、同码后值覆盖、未知行业及空文件；字节与文件入口等价。
- [x] `cargo test -p eltdx --features offline --test offline_bars --test offline_blocks --test offline_industry --test gbbq --locked`（Stage174 与 `financial` 合并执行）。

### T22：专业财报、ZIP 与 DAT

2026-11-17 Stage B第二段：财报集成已提交`6885e00`。补本地/下载Rust示例、required-feature声明及只依赖eltdx的std手写ZIP/DAT独立消费者；列表UTF-8替换解码增加有界取消检查和跨chunk用例。新增financial-implementation-index.md，明确共享ZIP/HQ、来源/完整性/日期/限制和T23差异。T22源码范围完成，所有编译/测试/示例/包消费者均未执行；21源码完整/3部分/6未开始，继续T23–T30与最终验证。

2026-11-17 Stage B首段：在T20检查点`1722815`之后接入同一ZIP预检/解码循环的元数据索引选择和独立选中DAT限额，新增本地read/parse_zip与来源保留、offline根导出、FinancialService和惰性计算服务器构造。共享HQ下载支持分块数限制及u32 offset/总量校验，截断不算完整；list/download/ZIP/DAT复用同一operation。首批ZIP/本地/HQ故障用例源码已写，未执行；T22仍部分，待完整源码复核/consumer/文档收尾，T23继续Python旧策略适配。20/4/6不变，全部执行验证延期。

**文件：** 新增 `src/offline/financial.rs`、`src/financial.rs`；新增 `tests/financial.rs`。

[Stage183](unified-validation.md#stage183-offline-financial-evidence) 核对了财报解析和 HQ 回环证据。

- [x] ZIP 结构预检检查条目、压缩体和声明展开量，流式检查实际展开和 CRC；用例拒绝加密/同名重复，并验证多 DAT 歧义拒绝和精确名称选择。
- [x] DAT `report_size` 非 4 倍数、每记录/累计 float 限额、索引越界/重复/重叠、空和短文件均有对应已运行用例。
- [x] HQ 回环断言列表与下载使用 `0x06B9`；`max_bytes` 与 `max_chunks` 控制源请求，达到上限仍是 `LimitReached`，不会进入完整记录解析。
- [x] 名单 hash 和 size 保留为服务端元数据；回环使用失真的 hash/size 检查不能把它们作为完整性或 EOF 凭据。ZIP CRC 单独验证。
- [x] `cargo test -p eltdx --features offline --test financial --locked`（Stage174 与其他只依赖 `offline` 的目标合并执行）。

### T23：F10/文件组合 helpers 与 Python 回迁

2026-11-17源码收尾：Python F10全部157入口、字段/新闻/模型、历史资金流及offline/财报绑定源码已写；四个F10集合helper、题材/成分/强度组合、独立Rust/wheel消费者源码和完整T23 authored manifest映射齐备。详见[t23-migration-index.md](t23-migration-index.md)。T23仅源码范围完成，下面执行验收复选框继续保持未通过；22源码完整/3部分/5未开始，继续T24–T30。全部T01–T30实现完成前不运行测试、构建或任何等价执行验证。

2026-11-17首段源码：T22最终源码检查点`df29d6b`。binding启用offline，财报文件列表的标准bytes入口改用共享Rust行拆分，Python int调用保留Unicode、任意精度负数和原异常范围；自定义decode对象仍走adapter。四组兼容用例源码已写未执行。T23仅开始，尚需其余offline/DAT/ZIP、全部F10及跨来源helpers/manifest；21源码完成/4部分/5未开始，全部执行验证延期。

**文件：** 在 T18 已有 helpers 中加入 F10/文件相关部分；逐项修改 Python 对应 helper/F10/offline/financial 桥接；新增 `tests/helpers.rs`。

- [ ] 完成 index_members/index_etfs/ipo_calendar、board_members、stock_topics/topic_stocks、theme_strength_rank 及财报等实际依赖 F10/文件的能力；完整 stock_profile_table 与其他 HQ-only helper 保持 T18 的默认 feature 可用性。
- [ ] 每个跨来源 helper 固定必需/可选来源及降级条件；新 Rust 的主源失败/取消/总 deadline 终止，Python 按 legacy policy 保留原逐请求计时与降级，不能强套总期限。
- [ ] 组合helper按实际feature启用，缺feature在编译时没有该方法，不在运行时跨Python补齐。
- [x] `cargo test -p eltdx --features f10,offline --test helpers --locked` 在冻结候选通过 11 条（Stage174）；Python F10、helper、offline、financial 合同以最终 CI wheel 通过 367 条（Stage180）；迁移清单及具名证据见 Stage173。

## 6. P4：扩展市场

P3/P4 的 F10、EX、MAC、MAC-EX、offline 和财报接口由 [扩展逐接口规格](extension-api-spec.md) 规定；功能映射到T19–T27，不能用通用动态接口替代所有承诺的便捷方法而宣称完整覆盖。

### T24：EX profile、帧与命令族

2026-11-17 Stage B源码收尾：独立ExClient/Builder、11个具名业务方法、共用owner/操作授权/串行门/取消清理、持久非阻塞socket、有界完整setup/帧/解压、显式8并发探测与最佳主机/刷新、单页Unknown及raw/provenance已写。补15个公开客户端用例函数和独立std示例源码、[完整实现交接](ex-implementation-index.md)。T24仅源码范围完成，下面验收复选框没有执行通过；23源码完整/2部分/5未开始。关联规则与缺失标记缺少生产抓包证据时保持明确unverified，不能用合成测试冒充。下一步T25复用已提供的SetupProfile/Session/worker/frame I/O接口；全部执行验证继续延期。

**文件：** 新增 `src/ex/{mod,session,frame,commands,models,hosts}.rs`，命令增长时拆 `commands/`；新增 `tests/{ex_wire,ex_session}.rs`。

- [ ] 精确验证92字节setup、完整响应读取、有界解压、序号规则和GBK/UTF-8差异。
- [ ] 输入host优先级、非法配置报错、协议级探测和受限transport错误切换逐项对齐。
- [ ] 同一连接串行请求，response关联校验只采用有录包证据的规则。
- [ ] K线position/amount不同解释、原始record与动态quote缺口明确处理。
- [x] `cargo test -p eltdx --features ex --test ex_wire --test ex_session --locked`（Stage174，40 条通过）。

### T25：MAC、MAC-EX 与未知字段

2026-11-17 Stage B第七段源码恢复点（stage87，基础cb2077f）：T25实现/用例/交接源码范围完成。mac_simple_services新增9个公开函数，覆盖12个简单入口、请求/模型/raw/坏回复/预取消；mac_routing新增5个函数，对照完整Python字段/preset、全部市场HK路由、AH_CODE及bar全部标志/改头。全部未执行，下面验收框保持未通过；真实生产login/optional证据仍未取得。MAC23/23、MAC-EX13/13源码已有，完整分工见[MAC实现交接](mac-implementation-index.md)。25源码完整/1部分（T19）/4未开始（T27–T30），继续完整T27及后续范围。

2026-11-17 Stage B第五段源码恢复点：owner阶段已提交`c66fe5c`；本段接入MAC quote_list/board_members/bars/transactions/boards/unusual及MAC-EX bars/transactions/all_transactions，现分别19/23和6/13方法有源码。新增富Bar/Transaction、秒级跨日、逐响应共享meta、完整页前插与raw行映射；HK复用EX23FC/2406解码与原owner，非HK仍MAC122F。boards须空页证据，unusual单页未满足目标为Unknown，all满保护上限报错。新增14个公开用例函数源码（mac_session共19），全部未执行；T25仍部分，辅助接口/剩余覆盖、T26组合和生产握手证据待完成。23/2/5不变，全部验证延期。

2026-11-17 Stage B第四段源码恢复点：握手证据已提交`2a11033`；独立MacClient/MacExClient及builder/config/profile/owner已在feature mac下登记。MAC首13个简单方法及MAC-EX共享3方法接入既有EX门/worker/frame/预算/取消和探测调度；新增公开Quote的字段位保真/meta及KlineOffsetInfo。原path用例改公共导入，新增5个公开客户端回环/生命周期用例源码。全部未编译/执行，T25仍部分：分页/Bar/Transaction/HK接线与生产默认登录证据仍待完成；后者不能用合成ACK代替。23源码完整/2部分/5未开始不变。

2026-11-17 Stage B第一段：新增简单响应模型/严格解析，覆盖分时/多日图/快照/板块/采样/商品/竞价/异动/服务器/文件及两类27B-prefix GBK JSON；文件名70B与代码22B独立校验。新增14个未执行函数用例，保留位图/原始数值/未知单位/日期/JSON presence，详见[MAC实现交接](mac-implementation-index.md)。T25仍部分，checked queries、profile/握手、owner/client/管理和公开登记尚待实现；总数仍23/2/5，全部执行验证延期。

**文件：** 新增 `src/mac/{mod,session,bitmap,commands,models,routing}.rs`；新增 `tests/{mac_wire,mac_routing}.rs`。

- [ ] 三步MAC握手及无响应步骤、MAC-EX登录、head flag按profile区别。
- [ ] 0x122B/0x122C不同bitmap布局；未知合法位消费4B并保留，reserved151..159不消费。
- [ ] bit别名按上下文投影，原始bit id保留；MAC K线秒级时间不降到分钟。
- [ ] 香港股票逐笔EX路径、其他市场MAC路径、价格除1000和性质转换有独立样本。
- [x] `cargo test -p eltdx --features mac --test mac_wire --test mac_routing --locked`（Stage174 与 `extended_services` 合并执行）。

### T26：扩展组合服务与目录缓存

2026-11-17第五段源码恢复点（stage86，基础27adc95）：T26实现/用例/交接源码范围完成。extended_loopback新增7个函数，共14；extended_catalogs新增6个，共32，涵盖EX真实公开入口92B握手/取消关闭/换源/排队超时、MAC-EX固定来源fallback、下载释放lease、换源缓存/独立owner和宏观80+1/raw。完整映射及Python旧转换差异见[t26-implementation-index.md](t26-implementation-index.md)。全部未编译、收集或运行，以下验收框保持未通过；生产登录证据仍待最终阶段。24源码完整/2部分（T19/T25）/4未开始（T27–T30），继续后续完整范围。

2026-11-17第四段源码恢复点（stage85，基础b6b6860）：新增全部MAC-EX目录/宏观余下7入口与显式snapshot/cache刷新源码，13/13方法均有实现源。全局扫描/前后count/乱序完整过滤、同源goods fallback、actual code/name/desc、epoch/版本/来源有界缓存、宏观唯一匹配及80分批/identity重排/同源bar、logical-request父限额与克隆内存计账已写。新增26个public/6个cache/2个operation函数源码，全部未执行，详见catalog-implementation-index.md。T26仍部分，继续广域EX/MAC/MAC-EX生命周期和换源/多批源码覆盖、T25收尾及T27–T30；23/3/4不变，全部执行验证仍延期。

2026-11-17第三段源码恢复点（stage84，基础29256d1）：同源MAC download_file/download_complete已写，MAC23/23方法现有源码。一个lease沿用共享DownloadCursor，首个metadata/chunk接受后固定endpoint/generation、禁止重连/failover；short/empty且绝对size一致才能Complete，full cap仍LimitReached。cap0不联网，strict要求offset0，普通续传只返后缀；输出/独立解码分配计父字节，原prefix/raw/来源与失败证据保留。新增extended_downloads17个公开函数源码，全未执行。T26仍部分，继续MAC-EX目录fallback/有界缓存/宏观唯一解析/余下7入口及生命周期，T25余下覆盖、T27–T30和最后统一验证；23/3/4不变，active无限额。

2026-11-17第二段源码恢复点（stage83，基础95721fc）：新增公开board_summary/board_ranking/board_change_ranking与私有字段返回模型，MAC现22/23方法有实现源码。全成员/全候选金额成交量聚合、稳定六指标排序/None全候选、缺失和非有限诊断、目标日期向旧分页/不同交易日窗口、原始来源和返回目录行映射已写；所有子请求共享父页/输入记录/字节/期限，bar投影复用同一bars_page，百分比复用共享算术。新增extended_boards16个公开函数源码，均未执行。T26仍部分：同源下载、MAC-EX目录/缓存/宏观及余下方法/回环仍待完成；23源码完整/3部分/4未开始不变，全部验证继续延期。

2026-11-17第一段源码恢复点（stage82）：已接入MAC/MAC-EX QFQ异常→None重取→显式XDXR provider→纯本地修复；父期限/取消/额外尝试/字节/worker清理和原始多来源meta贯通。无provider/事件/有效因子与仍坏有明确诊断及strict错误，源数据重取/provider失败不吞。新增extended_services 13个、extended_loopback 7个公开函数用例源码，全部未执行。T26仍部分，目录/缓存/宏观唯一解析、板块聚合/排行/N日及同源下载尚未实现；总计23源码完整/3部分/4未开始。后续验收复选框仍全部未通过，全部T01–T30源码完成后统一执行。

**文件：** 新增 `src/mac/services.rs`、`src/ex/catalog.rs`；新增 `tests/extended_services.rs`。

- [ ] goods list空值fallback、按市场区间定位、宏观目录唯一匹配和刷新语义。
- [ ] 板块金额/净流入排名先聚合再topN；N日排行受总预算约束。
- [ ] MAC复权异常检测→原始K线→有效除权事件修复流程保留来源，不算transport重试。
- [ ] 未实现排序参数不能假称支持；返回功能状态或在稳定API中拒绝。
- [x] `cargo test -p eltdx --features mac --test extended_services --locked`（Stage174，三组只启用 `mac` 的目标合计 29 条通过）。
- [x] 新增 `crates/eltdx/tests/extended_loopback.rs`，通过公开EX/MAC客户端覆盖各profile握手、半包、切换和释放；运行 `cargo test -p eltdx --features ex,mac --test extended_loopback --locked`（Stage174，14 条通过，生产握手证据另列）。

### T27：扩展 Python 迁移与全能力核对
2026-11-17第二十一段源码恢复点（stage108，基础5bb5f34）：T27完整50项目录/实际符号/hash/用例/fixture及保留适配清单源码完成。权威验收状态和计数不提升，全部证据source_only_unverified；26源码完整/1部分(T19)/3未开始(T28–T30)。继续T28/T29/T30/T19全部源码，再统一验证。

2026-11-17第二十段源码恢复点（stage107，基础1c28931）：单文件独立wheel consumer补齐EX/MAC/MAC-EX非空真实TCP回环/分片/关闭源码，无任何执行；合成登录不作生产证据。下一步完整迁移manifest，再T28–T30/T19源码收尾和统一验证。25/2/3，active无限额。

2026-11-17第十九段源码恢复点（stage106，基础bcc4637）：MAC临时/已替换socket的失败信号清理持久保留并由显式close重试；修正shutdown属性失败的finally范围，补6个Python函数源码（1参数化），全未执行。完整manifest及非空wheel consumer仍待，随后T28–T30/T19和统一验证。25/2/3，active无限额。

2026-11-17第十八段源码恢复点（stage105，基础541a9e7）：字段对象运算/属性已接2个native入口，新增20个合同函数源码（4参数化），全未执行。23业务dataclass及事件/帧/探活/枚举/导出与适配退出条件写入[t27-migration-index.md](t27-migration-index.md)。下一步生命周期清理复查、完整manifest/非空wheel consumer，然后T28–T30/T19及统一验证。25/2/3不变，active无限额。

2026-11-17第十七段源码恢复点（stage104，基础a49cd26）：共用SessionOwner封闭旧连接admission/结果交付；EX/MAC原发布时机、DTO失败、GC引用与信号清理绑定捕获socket。新增7个native入口、18个Python函数（8参数化）/3个Rust源码用例，十六份合同347函数全未执行。生命周期复查/适配器库存、模型/导出/清单/consumer仍待，之后T28–T30/T19和统一验证；25/2/3不变，active无限额。
2026-11-17第十六段源码恢复点（stage103，基础0d5ac47）：EX/MAC transport probe/registry/调度收集/结果/排序/ping迁native，共17入口。原Python锁/异常/线程池适配保留，strict与legacy共享rank尾遍历但去重策略各自保留。新增21个Python函数（1参数化）/1个Rust用例，十五份合同329函数全部未执行。owner/generation、模型/导出/清单/consumer仍待，之后T28–T30/T19及统一验证；25/2/3不变，active无限额。
2026-11-17第十五段源码恢复点（stage102，基础6f1904c）：EX/MAC/MAC-EX全部client管理入口迁native，共11绑定；保留except活动context、各自constructor捕获范围/连接替换顺序/失败重试/主机与缓存语义。新增31个Python函数（2参数化），十四份合同308函数全未执行。实际transport probe/rank、owner/generation、模型/导出/清单/consumer仍待，随后T28–T30/T19及统一验证；25/2/3不变，目标active无额度限制。
2026-11-17第十四段源码恢复点（stage101，基础8ba1708）：EX/MAC socket构造/收包/connect/setup/改头/exchange/finish/close策略迁native，原Python锁与异常适配保留，未引入strict新限额或login证据。新增21个Python函数（6参数化）/1个Rust源码用例，十三份合同277函数，全未执行。owner/generation/client管理/probe/models/清单/consumer继续；25/2/3不变，全部执行验证延期。

2026-11-17第十三段源码恢复点（stage100，基础69cf913）：EX8个主机配置函数迁native，共用strict惰性优先级选择但保留Python空值回退/域名/宽松括号和原hook/异常/显式文件保存适配。新增16个Python函数（1参数化）/1个Rust用例，十二份合同256函数，全未执行。transport/owner/generation/client管理/probe/models/清单/consumer继续；25/2/3不变，全部执行验证延期。

2026-11-17第十二段源码恢复点（stage99，基础08b9af5）：MAC全部18响应和异动描述/数值helper迁native，保留原位图/prefix/partial/秒级/多日分组/JSON/异常/model/文件类型等规则。strict共用响应格式与行步长但不改变其校验。新增28个Python函数（5参数化），十一份合同240函数，全未执行。transport/owner/generation/config/host/probe/models/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第十一段源码恢复点（stage98，基础5f24441）：MAC全部17构造器/18请求builder接native，与strict共用格式/头常量/bar标志/JSON标签/server字节。原类/签名/参数顺序/任意值/捕获与赋值顺序、GBK/struct错误、None字段默认/no quote cap/惰性flags与PEP479/padding双宽度/date算术保留。新增24个Python函数（4参数化），十份合同212函数，全未执行。MAC全parser/helper和transport/owner/generation/config/host/probe/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。


2026-11-17第十段源码恢复点（stage97，基础e9fbac1）：MAC日期/GBK/价格规则及EX/MAC framing/limited-zlib策略接native，共用strict秒与限价算术；原hooks/窗口/ST优先级/round/异常/raw对象规则保留，显式except/custom decompressor为adapter，strict规则审批与生产证据不变。新增22个Python函数（6参数化、7装饰器）/2个Rust函数，九份合同188函数，全未执行。MAC全命令/parser及transport/owner/generation/config/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第九段源码恢复点（stage96，基础3f73981）：全部11个EX响应和私有记录helper迁native，报价/list schema与strict共用；完整保留prefix/raw/编码/动态hooks/无日历时钟校验、普通bar时间先解与amount双义、范围settlement、列表140/300规则及原期货unpack目标错误。新增26个Python函数（5参数化）/1个Rust schema函数，八份新增合同166个Python函数，全未执行。完整MAC命令/parser/codec/price与transport/owner/generation/config/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第八段源码恢复点（stage95，基础c48a967）：EX全部11请求头与strict共用，构造器/builders/范围序号/日期时钟及MAC-EX登录迁native；EX/MAC二进制guard/准备/slice和EX日期helper接线，保留原动态对象/校验捕获赋值顺序/编码与struct错误、class回绕、旧登录启发式、活动异常/cause及不验证日历时钟。显式struct/except shell为Python适配器。新增22个Python函数（7参数化）/2个Rust函数源码，七份新增合同140个Python函数，全部未执行。完整EX/MAC parser/命令/codec/transport/owner/generation/config/清单/consumer继续；25源码完整/2部分/3未开始不变，全部执行验收延期。

2026-11-17第七段源码恢复点（stage94，查询段cbb78cd）：共用_bar_time8函数及MAC日期转换迁native，strict EX/MAC共用年月日分解；保留原identity/短路/校验/比较对象、三域周期8/重复int、动态DTO/时间hooks、当天回绕与真实跨日等规则。新增15个Python/1个Rust函数源码，六份新增合同118个Python函数，全部未执行。完整命令/parser/frame/transport/owner/generation/config/清单/consumer仍需继续；25源码完整/2部分/3未开始不变，全部执行验收延期。

2026-11-17第六段源码恢复点（stage93，目录段1af9450）：EX11方法/MAC14简单入口及MAC-EX直接查询/报价组合/逐笔路由迁native，6个同步HK helper迁完，共用价格除法。保留单页/request形状/捕获顺序、独立默认字段/旧忽略sort、HK原市场/秒/价格/nature/动态分页和50页前缀。新增22个Python/1个Rust函数源码，五份新增合同103个Python函数，全部未执行。bar_time/date与完整命令/parser/transport/owner/generation/config/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第五段源码恢复点（stage92，板块段93be13d）：10个MAC-EX目录/回退/边界/证券/宏观入口迁入native，与strict共用suffix；保留原页内index/数值形状/nonfinite、固定600分页/count0 fallback、边界缓存和证券相对偏移、宏观首对象/重复末值/无TTL/原hooks与错误。新增20个Python/1个Rust函数源码，四份新增合同共81个Python函数，全部未执行。其余直接命令/报价组合/HK/common逐笔及完整命令/parser/transport/owner/generation/config/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第四段源码恢复点（stage91，第三段997ae40）：板块summary/实时排行/history/_board_row迁入native，共用资金字段表/百分比算术；保留七次惰性汇总/原对象、重复代码、涨幅先截取与资金先全汇总、稳定排序/任意slice和短历史/重复日期/原错误策略。新增15个Python/1个Rust函数源码，三份新增合同文件共61个Python函数，全部未执行。完整EX/MAC-EX/catalog/macro/HK、命令/parser/transport/owner/generation/config/清单/consumer继续；25完整源码/2部分/3未开始不变，所有执行验收延期。

2026-11-17第三段源码恢复点（stage90，第二段48b7f07）：MAC分类/成员/K线/逐笔/板块五种分页、QFQ回退及整文件下载编排已迁native，八个Python方法薄委托；strict/legacy复用剩余页算术与惰性修复判断。保留Python原始首请求/首对象/短页/整页前插/超量/custom hooks及partial下载，不新增strict限额。新增16个Python/2个Rust用例函数源码，全部未执行。T27仍部分，summary/rank/history、EX/MAC-EX与完整命令/解析/传输/配置/generation/清单/consumer继续；25完整源码/2部分/3未开始不变，全部执行验收延期。

2026-11-17第二段源码恢复点（stage89，首段ebcb278）：请求位图构建/exclude/AH后处理及本地复权全helper已接native，strict/legacy共用位写入、市场宽度和因子/OHLC/坏价格核心；保留Python动态hooks/任意整数/原NaN与对象策略。新增14个Python用例函数（本域现30）和1个Rust函数源码，全部未执行。client/transport/config/generation/命令/parser/目录/manifest/consumer全范围仍待，T27不能宣布完成。25源码完整/2部分/3未开始，继续全部源码后统一验证。

2026-11-17第一段源码恢复点（stage88，基础5593729）：Python板块代码、FieldSelection/normalize、位图slots/count/active已接入native，共用严格Rust的plan/scan而保留Python动态数值/长度/对象/hooks/惰性策略；新增16个Python和2个Rust公开函数源码，全部未执行。T27仍部分，build/exclude/adjust/models和全部扩展业务/管理/配置/generation/raw/custom transport/manifest/consumer必须继续完整实现。当前25源码完整/2部分（T19/T27）/3未开始（T28–T30）；所有执行验收仍延期。

**文件：** 修改 `src/eltdx/ex`、`mac`、native桥接及迁移清单；新增相应差分测试。

- [ ] EX/MAC/MAC-EX每个公开方法对照能力矩阵，并保留模型字段、raw和异常。
- [ ] 独立客户端的host配置与关闭语义保留；不强行塞进HQ客户端池。
- [ ] 运行Rust full suite与Python扩展相关测试；线上验证单列来源和运行日期。
- [ ] 清单中每项为已迁移/有意保留适配/实验/不支持之一，没有模糊“基本完成”。

## 7. P5：独立消费、发布和文档

### T28：消费者与 feature/平台矩阵

T28 执行证据见[独立消费者与平台索引](t28-verification-index.md)和[统一验证记录](unified-validation.md) Stage131–132、134、149、159、166。Linux 的 Rust 与 Python 消费分别有无对方工具链的镜像证据；Windows/macOS 的独立 Python 安装只验证受限进程 PATH。

**文件：** 新增 `crates/eltdx/examples/`、CI Rust job、独立consumer fixture；`verification.md`包含具体执行模板。

- [x] 无Python环境先编译，再运行build/close及loopback真实请求；不是只导入crate。Stage149 的 Linux 隔离镜像执行 12 种消费者场景。
- [x] default、no-default-features、单feature、代表组合、full均构建；mac蕴含ex。Stage132 的两套 Rust 版本各检查 32 个显式子集及 default/full。
- [x] MSRV1.89与current stable，Windows/Linux/macOS运行有限离线用例。Windows 两套平台矩阵见 Stage131；Linux 的 1.89 和 stable 见 Stage134、148、167；macOS 两套矩阵见 Stage159。各报告保留实际候选 SHA。
- [x] cargo tree确认无PyO3/Python discovery；新例子通过doctest或编译检查。见 Stage131–132、149、159 的依赖树、示例和文档命令。
- [x] 对称验证普通 Python 安装：在未提供 rustc/cargo/maturin 的干净环境，仅用 `pip install --only-binary=:all: --no-index --find-links <wheelhouse> eltdx` 安装已构建 wheel，并执行公开 API 非空 loopback 查询及 close；没有匹配 wheel 必须失败，不允许回退 sdist。Stage166 的 Linux x64/ARM64 镜像中四组消费通过。
- [x] 运行完整协议/运行时/SDK测试、fmt、clippy；在线和压力单列，失败不可改阈值后不说明。命令的候选、平台与记录见 Stage125、131、134、159；压力见 Stage134。

### T29：package 与版本矩阵

T29 的版本、归档和发布顺序见[发布政策](release-policy.md)。Stage159–160 已验证冻结候选的本地归档和首包 dry-run。实际 crates.io 包名与账号权限仍须发布前确认；正式发布以及无 patch 消费由后续发布验收单列。

**文件：** 修改三个Rust库Cargo元信息/内部path+version、bindings依赖；新增发行检查脚本及package consumer配置。

- [ ] 决定新SDK首个0.x版本及可用crate名称，实际查询注册表后记录，不提前断言名称可用。
- [x] protocol/runtime原3.x和SDK0.x依赖范围写明；Python包版本与绑定兼容矩阵明确。见发布政策及 Stage136、166 的兼容验证范围。
- [ ] wheel 消费测试与 wheel 构建 job 分离，记录 wheel 文件名/平台/ABI/hash；安装及运行 job 均无 Rust 工具链。源码构建另列所需工具，不混作普通 Python 安装要求。
- [x] 逐crate列包内容和license/readme；path-only依赖不得残留。Stage159 冻结候选的 macOS 归档检查已执行。
- [x] 已发布下层可执行完整package/publish dry-run；未发布下层用本地registry或明确patch的内容验证，不能当作公开registry成功证据。当前属于未发布分支，Stage159 通过三包的本地解包消费，Stage160 通过首包 dry-run；公开消费仍未执行。
- [ ] 不实际publish/tag；产物hash、source SHA、工具链和features固定后才进入发布审批流程。

### T30：最终覆盖、性能和维护文档

当前执行结果见[最终验收](final-acceptance.md)和[压力与性能索引](t30-evidence-index.md)。下列带日期的段落是源码交接时的历史记录；复选框随验收记录更新。

2026-11-17第四段源码恢复点（stage114，基础fd548ca）：18个service和独立客户端的普通调用、六份feature条件rustdoc include与精确非空回环对应已写；固定连接非空refresh用例、E06七组serde运行合同和三个checked类型compile-fail、serde/f10单独文档门禁及六对include同步检查源码已补。按本任务交付范围收尾源码审阅并同步包内文档。当前30项源码范围完整/0部分/0未开始；此处尚无任何新编译或运行结果。保存本检查点后由root记录全源码门槛，按最终验收顺序准备lock并统一验证；所有下方执行验收框保持未通过，外部生产证据缺口不能改标通过。

2026-11-17第三段源码恢复点（stage113，基础58f7664）：补crate首页可运行惰性/no_run查询rustdoc、六份使用/迁移/最终验收/候选/维护/F10传输文档、MkDocs导航与最小/default/full严格rustdoc/doctest和独立documentation job；EX/财报例子保留业务主错误并另报close错误。压力补actor槽数、实际generation单调和close后零actor/queue。T19源码交接已收尾，29源码完整/1部分(T30)/0未开始。仍未执行任何测试/构建/check/依赖/网络/文档验证；T30还需逐service普通使用示例和现有非空回环对应及最后源码审阅，不以首页示例或表格存在宣布全源码门槛。

2026-11-17第二段源码恢复点（stage112，基础c5584c9）：固定语料Rust/旧新Python性能worker、release wheel来源与84trial采集复验、性能政策和独立workflow已写；10类压力补真实预热/配置/取消及close分阶段时延。详见[performance-policy.md](performance-policy.md)。全部未执行；T30仍部分，继续最终覆盖/文档和T19源码收尾，28完整源码/2部分不变。

2026-11-17第一段源码恢复点（stage111，基础43ec6b5）：10个ignored原生压力场景、私有实际SDK预算遥测、OS采集和原始日志复验聚合器及独立手动工作流已写；详见[t30-evidence-index.md](t30-evidence-index.md)。全部未执行，T30仍部分；性能工具/最终文档与T19源码继续。28源码完整/2部分(T19/T30)/0未开始，以下验收框保持未通过。

**文件：** Rust rustdoc、示例、Python迁移说明、能力索引、发布说明、压力/性能证据索引。

- [ ] 核对R01–R12和能力矩阵逐项证据；实验category22等明确排除稳定承诺。
- [x] 压力证据写入实际参数/计数/峰值/系统/SHA/日志hash，读原始日志复验；禁止只验证字段格式。Stage134 的 Windows/Linux 原始日志分别复验及合并复算通过。
- [x] 新增 `crates/eltdx/tests/stress.rs` 的显式ignored压力用例及证据导出，按验证规范执行；与默认快速离线CI分开。Stage134 两平台各 10 个独立压力场景通过。
- [x] 性能对比固定相同工作量和样本，区别Rust核心、Python转换、外部网络耗时。Stage135 两平台各 84 个配对运行和原始数据复验通过；外网时延未测，不以本地回环替代。
- [ ] 所有示例标记feature需求、错误处理、显式close、单位/时间语义；不把raw=false宣传为零拷贝。
- [x] 同步docs mirror并检查链接、严格构建；保留失败和未验证项。Stage166 的文档构建、链接、镜像和 diff 检查均通过。

## 8. P6：独立后续项目

### A. 真正异步 API

前置：P5同步契约稳定、P1取消与交接用例通过。先写独立设计，规定Future拥有权、drop取消、awaitable completion、用户Tokio环境与后台runtime关系、阻塞DNS限制。不得直接在async fn中调用blocking execute，也不得把spawn_blocking取消当作底层请求取消。

验收必须包括：Future poll不阻塞executor，drop后pin/request回收，close与await竞态，取消确认失败路径，多个runtime/嵌套调用，以及与同步API共享同一业务实现。通过后才增加async feature。

### B. Rust CLI / HTTP / MCP

这些是共享SDK的消费者。各自确定输出兼容和服务生命周期，不进入基础crate依赖。Rust CLI若只是用户需要一个可执行入口可先做HQ查询/文件读取；HTTP/MCP继续复用现有Python适配器也不影响“纯Rust SDK”目标达成。

## 9. 并行实施与冲突控制

| 工作线 | 可以独立推进 | 必须等待 |
| --- | --- | --- |
| runtime | T05–T06测试和底层修复 | T03期限/关闭契约 |
| SDK基础 | T04/T07–T08 | T05–T06接口稳定后联调 |
| metadata/parser | T09–T10 | T03精度/单位契约 |
| HQ业务 | T11–T17各服务域 | T04–T10共用类型与上下文 |
| F10/离线 | T19–T23 | 公共错误/类型及资源下载 |
| EX/MAC | T24–T26 | 公共错误/单位/owner；MAC-EX等待EX |
| Python桥接 | 按完成域推进T12/T18/T23/T27 | 对应Rust服务通过差分 |
| 发布 | 文档和consumer夹具可提前写 | 最终执行等待稳定候选 |

修改公共类型、feature表、OperationContext、SessionOwner必须先向其他工作线通知；不让多个任务同时编辑同一未稳定的接口。边界新增需求先回到契约，不能把局部临时修补扩散为新默认行为。

## 10. 阶段完成标准

P1结束：无网络build、可控close、pin/pending交接、总deadline和metadata隔离都有行为证据。P2结束：矩阵中全部 HQ 域及仅依赖 HQ 的 helpers 由 Rust 独立运行，对应 Python 回迁及兼容测试完成；缺失项要显式缩小版本范围，不能只凭 quotes 通路宣布全 HQ 完成。P3/P4结束：矩阵对应域无遗漏，未知/实验项有明确标记。P5结束：两个方向的独立安装消费者、包、feature/平台矩阵、文档与产物来源可以复验。

任一阶段不得用“代码量搬完”“公开方法存在”“测试名包含功能”作为完成依据。相应验收失败则保留阶段未完成状态，修复或缩小明确声明的交付范围。
