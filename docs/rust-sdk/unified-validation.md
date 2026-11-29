# 全源码门槛与统一验证记录

## 当前结论（2026-11-18）

T01–T30源码实现完成。记录范围内的Rust、Linux、Windows Python 3.10–3.14、压力/性能和stage138本地归档consumer均有通过记录，但属于各自候选SHA与平台的证据，不拼成一个未执行的单候选总矩阵。发布平台隔离、macOS/非Windows产物、授权后的公开registry消费和生产协议样本分属后续外部验收；文档-only变更不触发Rust/Python全矩阵重跑。以下按阶段保留历史原始结果，当前分层结论见[最终验收索引](final-acceptance.md)。

## 源码门槛：stage115

日期为2026年11月17日。root在源码检查点 `23bf1c83718e83d20e9c5ba9b919e9dfac3e2db4` 保存后，确认T01–T30约定的实现、兼容绑定、测试/回环/压力/性能工具、消费者、包和文档源码范围均已写齐；普通Git状态显示工作区干净。根据用户“全部写完后统一测试”的既有指令，从本门槛开始允许统一执行验证。此决定只允许开始验证，**不证明任何编译、行为、兼容或发布验收已通过**。

源码交接：`task-30-report.md`第四检查点、[逐服务示例](service-examples.md)、[Serde合同](examples-serde.md)、[最终R01–R12索引](final-acceptance.md)、[压力](t30-evidence-index.md)与[性能](performance-policy.md)。T01–T30原计划的执行验收框仍保持未通过。

统一验证从实际工具链/解释器发现和依赖lock准备开始，随后基础编译、全部离线合同与故障回环、Python兼容、外部consumer/包、feature/MSRV/平台、文档、压力和性能。失败必须保留原始命令、退出码和日志；修正后记录新候选与需要重跑的范围，不降低测试范围或覆盖原失败。耗时进程保存实际session/输出路径，网络中断后先恢复观察原进程。

## 当前结果

此门槛提交时尚未运行任何新测试、构建、依赖解析、网络探测、格式或文档校验。没有通过计数。后续每阶段在此追加真实结果摘要和原始日志位置，完整证据仍以实际输出为准。

生产MAC-EX登录规则、optional MAC setup关联、category22非空capture、未知涨跌停规则、注册表源码身份、专用无编译器镜像及跨平台实际证据继续分别保留具体缺口，不能以本地合成通过替代。目标继续active，无额度上限。本阶段没有授权发布、push、tag或merge。

## stage116：实际工具、lock与首轮编译修正

本机实际为Windows x86_64 MSVC，PowerShell7.6.9，Rust/Cargo1.89.0，另有stable工具链；Python3.12.6。pytest9.0.2、maturin1.15.0、MkDocs1.6.1及psutil6.1.1已存在，WSL列出Ubuntu22.04，但尚未进入Linux执行验证，也未据此声明干净隔离环境。

原始日志保留在 `artifacts/unified/stage116-tooling/`，不提交生成日志。各attempt独立文件，失败未覆盖：

| 实际命令/记录 | 结果与含义 |
| --- | --- |
| `cargo +1.89.0 generate-lockfile` attempt01 | exit0，选出214包，但generator0.8.12及Windows0.100传递依赖要求Rust1.95；不能据exit0称MSRV兼容 |
| `cargo +1.89.0 check -p eltdx-runtime --features loom --locked` attempt01 | exit101，实际复现上述MSRV冲突 |
| 同一lock命令 attempt02，新增resolver fallback | exit0，选出208个符合Rust1.89的包，generator0.8.11；直接精确版本不变 |
| 同一Loom check attempt02 | exit0，仍有警告；仅编译，不是Loom行为通过 |
| `cargo +1.89.0 check -p eltdx --all-targets --no-default-features --features full --locked` attempt01–03 | exit101，保留Hyper客户端API/私有runtime启动及测试类型推断/导入/结果访问的实际错误 |
| 同一full check attempt04 | exit0，仍有警告；不是clippy或全部行为通过 |
| `f10_http::encoded_chunked_body_and_response_header_caps_apply_while_reading` | 移除不可用Hyper方法后实际出现Protocol≠LimitExceeded失败；补有界原始头观察后最终诊断attempt通过1项，26项过滤，旧失败保留 |
| `cargo +1.89.0 test -p eltdx --lib --no-default-features --features full --locked header_budget_tests` | exit0，3通过、230过滤；exact/逐边界拆包、未终结/超一字节、informational与body分界 |

根因与修正：Cargo resolver2默认接受更新的高MSRV传递版本，仓库增加 `.cargo/config.toml` 的 `incompatible-rust-versions="fallback"` 并重建lock，独立staging复制该配置，压力来源清单也包含它。Hyper1.12的 `is_parse_too_large` 受server feature限制，client-only不可用；不引入server功能，改在既有HTTP明文字节观察器用固定状态跟踪头边界、每头byte cap、informational响应和最终body分界，保留typed LimitExceeded及原错误链。Hyper仍负责完整语法与framing校验。

其余编译修正保持合同：并发close测试通过公开begin_connect启动真实runtime并保留pending；cursor和finance测试补明确类型；F10 extras接受slice；NewsChannel补实际导入；pin结果requested元素直接按SecurityId断言。没有删除用例、降低阈值或变更Python公开合同。

这些运行发生在b94d762之后的工作树修正中，正式同候选验收须在恢复提交后重跑受影响集合。完整Rust行为、PyO3编译/Python兼容、feature/平台/包/文档/压力性能仍未通过，警告仍待处理。后续继续统一验证，不将本节局部通过扩大成项目完成。

## stage117：首轮完整SDK行为失败与文档修正

候选为 `7ab55ba298c677df8936329999504cf1ac9c955b`。实际命令 `cargo +1.89.0 test -p eltdx --no-default-features --features full --locked --no-fail-fast` 最终exit101；原始日志与JSON在 `artifacts/unified/stage117-correctness/sdk-full-attempt01.*`。失败target为lib、ex_session、extended_boards、extended_catalogs、extended_loopback、f10_http、f10_named_methods、f10_results、helpers、hq_helpers、lifecycle、mac_session、quotes_batch、resources，共14个。其余target有通过，full doctest为30通过，Serde合同为7通过；本节不提供尚未独立汇总的总用例通过率。

lifecycle的 `concurrent_client_clones_close_the_same_owner` 超过60秒仍未结束，精确进程身份、持续时间及停止原因保存在 `lifecycle-timeout-attempt01.json`；仅停止该workspace测试二进制，cargo随后继续并完成其他target。这不是已证实的SDK close死锁：源码明确把spawn写入惰性map，在消费前主线程先进入barrier，因此工作线程尚未创建。后续改为屏障前eager collect，再实际重跑并发关闭。

失败排查已发现Windows非阻塞listener的accepted socket未恢复blocking、取消半帧后对EOF和ConnectionReset的不同表现、错误加法预期、测试持有活动OperationContext调用close等具体原因。目录page count、价格单位、来源diagnostic、半帧failover及pin错误继续查生产实现和wire来源；未经证实不能全部归为fixture或直接降低断言。

文档原始记录在 `artifacts/unified/stage117-docs/`。attempt01实际暴露capability-matrix镜像落后，以及public-api内三个源树JSON链接不在MkDocs目录内。同步镜像并将真实源路径写为代码路径后，attempt02的 `check_release_metadata.py`、`mkdocs build --strict`、`check_pages_links.py site` 均exit0；JSON明确记录基于7ab55ba的dirty文档候选。代码修复尚未因此获得行为或兼容验收。下一步先重跑已定位的失败集合，保留每轮失败与新证据，再回到完整矩阵。

## stage118：fixture修正、局部通过及生产缺陷实证

基础提交 `59888d8`，各attempt记录dirty diff全文/hash、SHA、命令、时间、退出码及原始日志，位于 `artifacts/unified/stage118-repairs/`。F10 accepted sockets显式blocking并保留read/write timeout后，`f10-blocking-attempt01` exit0：f10_http27、f10_named_methods6、f10_results23、helpers11，共67项；HTTP隔离子进程另有1项通过。监听器仍nonblocking保留有界accept。

`lib-lifecycle-attempt01` 中lifecycle3项全部通过，证实惰性spawn屏障修正；lib231通过、1失败、1 ignored，剩余为此前被fixture掩盖的retirement race。EOF fixture只允许read返回0或ConnectionReset/ConnectionAborted代表已断连，数据/timeout/WouldBlock继续失败。目录goods请求遵循min(page_size600,remaining record cap100)，只改4项缓存用例中的错误600预期，普通默认600请求不变。`fixture-portability-attempt01` 中EX15、boards16、catalog32、loopback14全部通过。

报价生成器参数以hundredths命名却先除100，随后strict decoder按decimal2再除100。修正生成器直接编码hundredths，纠正hq_helpers里先前补偿此错误的100000输入为1000（10元）；价格生产投影不变。shortline保留StatsResource的`tdx://zhb.zip`来源URI，修正错误裸路径预期。daily行级diagnostic把日期改为Display，实际日期保留ISO形式。独立Python加法与分类器四桶确认F37正确合计2240001，decision-register追加明确取代此前错误补正的记录。`runtime-diagnostic-attempt01` lib232通过/1 ignored、hq_helpers52通过，整体仍exit101。

尚未修正的生产原因已取得具体证据：

1. `mac_session` 半帧EOF返回Protocol，不进入仅对Connection错误的failover；有效完整帧中声明行不足仍应Protocol，两者不能混淆。
2. quotes_batch超时清理返回`Supervisor rejected exact request failure`；新增诊断实测`lifecycle_retirement=false`、`existing_retirement=true`、Supervisor仍Running，即已登记普通取消retirement后worker又报告失败，重复begin_retry被拒。尚需确定性回归及精确wire校验修正。
3. resources lost-pin错误为fallback5字节大于末页请求1字节；计数明确primary2请求、fallback1请求，固定连接确实发生了换源，不是单纯错误断言。尚需禁止pinned请求重连/重试并验证原Python运行时合同。

此检查点保存已验证的部分修正及失败，绝不标记整体验收。下一阶段先写确定性回归、实际确认red，再修生产原因，然后统一重跑完整SDK及下层运行时和Python兼容等矩阵。

## stage119：生产退役、固定来源与半帧断线修复

基础 `74d14b0`，记录位于 `artifacts/unified/stage119-runtime/`。新增运行时确定性用例先实际red：取消已先登记普通Terminal retirement，随后同wire失败再begin_retry返回Internal；修正后green1项，另验证外来generation不能借用旧retirement。原取消原因、精确wire及真实退役确认均保留，不替换为迟到失败原因。首次运行前还修正原有runtime用例的channel错误类型推断和两个Result<Option>误用，原编译失败日志保留。

HQ Rust RequestPermit的pinned提交使用一次物理尝试，沿用原authorization和绝对deadline；普通Rust及PythonLegacy的原重试策略不变。lost-pin公开用例第一次新结果已通过业务断言但fixture主动shutdown后仍写回复，修正fixture显式disconnected状态后attempt02 exit0：primary恰好2请求、fallback0请求，连接丢失不能继续拼文件。扩展transport将未收齐声明帧前的实际EOF归Connection，保留received_bytes及UnexpectedEof source；完整帧的结构/声明行不足仍Protocol。公开MAC partial failover及EX/EX wire/catalog/download五target共107项通过。

合并命令为 `cargo +1.89.0 test -p eltdx -p eltdx-runtime -p eltdx-protocol --no-default-features --features eltdx/full --locked --no-fail-fast`。attempt01暴露两个runtime integration用例的IO错误未转换和SubmissionOptions移动后复用；修正后attempt02完成：SDK所有常规target和30 doctest通过、protocol98通过、runtime lib129与deadline5通过；整条命令仍exit101，唯一失败pin_handoff fixture只accept未回复HQ握手。补完整握手后又实测即时broker缓存断言返回旧0；pool_diagnostics源码明确读取25ms周期缓存。用实时source_identity检查已交付pin取消后仍有效、下一pin排队、原pin关闭失效和下一pin交付/释放替代不可靠的缓存断言，pin-handoff-attempt03 exit0（1项）。这不是放弃独占/释放合同，验证改为运行时实时身份与排队行为。完整合并命令尚需检查点后获得同候选exit0，警告及ignored压力仍待。

WSL实际Ubuntu22.04，任务专用 `/root/.cache/eltdx-sdk-validation/` 下安装Rust/Cargo1.89，install attempt03 exit0，先前Windows到WSL参数转义与CRLF脚本失败保留；没有更改默认用户toolchain或PATH。工具安装不是Linux行为验证。后续继续Windows完整/feature/Loom、Linux真实执行、PyO3/Python、独立消费者/包/文档/压力/性能与生产协议证据，整体目标仍未验收。

## stage120：Windows full合并通过与Python绑定编译修复

干净来源 `1d616698971172621eca9f64bb41adf4ebb1f6c8`，Windows/MSVC Rust1.89的 `cargo +1.89.0 test -p eltdx -p eltdx-runtime -p eltdx-protocol --no-default-features --features eltdx/full --locked --no-fail-fast` 实际exit0。记录 `artifacts/unified/stage120-matrix/windows-full-attempt01.*`：SDK lib232通过/1 ignored，30 doctest、7 serde合同，以及protocol98、runtime129、deadline5、pin_handoff1通过，其他普通integration target同样没有失败。这里不把未独立汇总的全目标用例计数相加；ignored压力没有执行。仍有warning，没有据此声明clippy/fmt或minimal/default/feature矩阵通过。

同一干净来源的Python绑定 `cargo +1.89.0 check -p eltdx-python --locked` attempt01实际exit101，共52个编译错误。根因包括PyO3泛型转换前未确定的数值类型、matches返回Result、Bound/未绑定对象不同签名、list切片和Python比较落到Rust trait、移除的downcast、闭包错误类型推断及跨层错误转换。补明确小整数i32/浮点f64、闭包PyResult、当前PyO3接口；不改变Python小常量的值。attempt02剩3个同类变量推断错误，补width/ratio/value类型后attempt03实际exit0。所有失败、源码diff/hash与新结果都独立保留，未覆盖。当前只是编译通过，实际wheel和兼容行为还待验证。

`run_legacy` 原取消分支把外层mpsc RecvError当作SDK错误，且内层CancelUnconfirmed被忽略。现在分别保留：确认取消/已返回正常结果不增加KeyboardInterrupt cause；SDK CancelUnconfirmed附原SDK错误，通道断开/锁失效附RuntimeError并报告无法确认。真实中断与资源回收仍须由安装候选的Python回环用例验证，不由check推定。

Linux实际首轮 `linux-full-attempt01` exit101，crates.io config.json连接连续超时，没有得到编译或测试结果。attempt02在同一WSL Ubuntu22.04/Rust1.89独立target中，用rsync复制Windows现有registry缓存到任务专用CARGO_HOME，然后 `--locked --offline` 执行相同full合并集合；本检查点尚在运行，未填passed。无系统全局代理、工具链或默认PATH更改。继续实际wheel/完整Python库存和矩阵/消费者/包/压力性能，不减少验收范围。


## Stage121：Python实测与Linux/full、32feature检查

2026年11月17日stage121统一Python与跨平台验收：源码083383113bf297511ed870c508d17f9b4ecfcc4b。Linux Rust1.89/full合并SDK/runtime/protocol在补齐现有crate缓存后locked/offline实际exit0；Windows32feature子集检查exit0。release abi3 wheel构建exit0，wheel SHA256 f5aa24115cc98846eb15b4446741d62425dfccb47dafb9fe771bf07a38e08581。隔离venv安装/pipcheck成功，但公开corporate查询因legacy unpriced admission拒绝而失败，不能算consumer通过。补齐61个未分组文件后122个Python测试文件均归属明确，inventory3通过；golden103通过；完整loopback235通过/41失败，完整local2971通过/17失败。local首轮坏fake目录永不返回空导致无界分页，精确进程记录后停止，修复fake再完整运行；保留失败证据。目录默认1600、普通/退市bar fixture周期与019001旧native解析差异更正后四文件113通过。生产缺口为legacy capital/finance/limits admission与snapshot旧parser、bulk datetime DTO比较和动态transport override；另有测试静态假设/patch作用域/模块导入及全局旧metadata差异待修。原始记录artifacts/unified/stage121-python，各次失败未覆写。30/30仍仅源码范围，整体未验收；目标active无限额，继续修复兼容再跑统一矩阵。


## Stage122：旧profile解析与扩展点修复

2026年11月17日stage122兼容修复：基础a512f4a。legacy corporate/finance/limits增加仅Python profile的unpriced准入与旧parser；strict Rust分支不放宽。快照错误原先经RuntimeError转换后失去ProtocolError来源，修复为保留原始typed source并维持旧分类/context，使旧分裂恢复与单条缺失重新生效。ApiBase每次调用核对内置transport原execute身份，类/实例构造前后替换和恢复都受支持，显式native custom adapter仍保留。确定性red后相关208通过；更新native的四集成文件79通过。批量逐笔原测试混比custom datetime blocks与冻结native lazy tuple blocks，现使用原native per-page bulk路径作参考并追加两者全部公开列相等，不改DTO/dataclass或提前物化。修正pytest模块self函数可收集、ST名称normal=N、MAC hook作用域、offline同名function/module导入及三新增ABI tag/共享buffer静态假设。64模块AST增量逐项审计，旧冻结baseline未改：91新增import绑定、38 sdk方法、2私有DTO helper、1私有__all__及三个可选native_services构造参数，反例防旧契约漂移；13项合同通过。候选wheel attempt02成功并核对native hash41d4ef1f977c4f5ec1dfe0e54314bfbe7870adb3c2ca9d410e7f8b192404e054；任务venv安装3.3.5成功，解决系统旧metadata3.3.2，不改生产版本逻辑。实际新完整Python集合/干净wheel消费、受影响Rust重跑及剩余交付矩阵仍待。证据artifacts/unified/stage122-compat，失败轮次保留。goal active无限额。


stage122完整集合复验补充：任务专用venv装入本轮3.3.5 wheel后，完整round4-local实际3046通过、round5-loopback276通过、round3-golden103通过，均exit0；fixture/静态修复没有改旧golden、模型或版本算法。新AST增量清单当时为untracked，runner diff未含该新文件，故单独保存其SHA256至stage122-compat/ast-additions-identity.json并随本检查点提交。受影响pure Rust/新干净wheel消费及其余矩阵仍待，不据此整体验收。


## Stage123 candidate evidence and cancellation race

2026年11月17日stage123干净候选验收：来源92f033b77adb1d041fc819fbeacc3af60d06c9d2，dirty=false。Windows及WSL Ubuntu22.04/Rust1.89的full合并SDK/runtime/protocol命令均exit0；Windows Loom也exit0（runtime131含两模型、deadline5、pin1）。release wheel重新构建成功，独立venv/no-index/pipcheck与非空HQ/F10/EX/MAC/MAC-EX公开消费exit0；隔离仍仅process-path-only，不是物理无编译器镜像。Windows平台矩阵protocol/runtime、minimal、default完成exit0，但full/all-targets在operation::tests::runtime_two_page_comparison_rust_times_out_both_python_profiles_keep_request_windows偶发失败：业务Timeout之后close得到started cancellation was stale。需确定性回归并修生产退役仲裁，不能把先前full通过视为消除竞态。独立严格Clippy失败于protocol四项warning，fmt --check也exit1；保留原始日志。证据artifacts/unified/stage123-candidate，各attempt不覆盖。忽略压力尚未运行，feature/stable/外部Rust包/平台/压力性能与真实服务器证据仍待。目标active无额度限制，无代理或发布。


## Stage124 late cancellation arbitration

2026年11月17日stage124退役仲裁修复：基础b4ffd32。确定性late cancellation回归在生产修复前实际失败started cancellation was stale（red-attempt02；attempt01因遗漏完整模块名而0项，不能算red）。Supervisor只允许精确wire转terminal意图；Runtime取消加入已有清理，先发生的失败终态保留原原因，待retry/endpoint清理则转取消并禁止新attempt，确认仍等待真正ReconnectAck，owner lifecycle清理保留原归属。新用例覆盖普通/pinned、terminal/retry/endpoint六种顺序及外来generation拒绝，green通过。带最终测试增量的Windows Rust1.89合并all-targets实际exit0：SDK lib232/1 ignored、protocol98、runtime130、deadline5、pin1及全部普通integration/examples成功；不包含doctest/ignored压力。证据artifacts/unified/stage124-retirement。Clippy/fmt、Linux/绑定/Python重新构建、完整交付及压力性能仍待。目标active无限额。

## Stage125：严格Clippy与恢复检查点

2026年11月17日，基础为取消竞态修复0b4bd48，Rust1.89的全工作区格式化独立保存于c62716e428be4190cfee3181a3ea52d3db26fe20。后续语义lint修正没有混入该格式化提交。运行证据位于 `artifacts/unified/stage125-lints/`，每轮原始失败、dirty diff/hash、命令和退出码保留。

`all-targets-attempt11` 的完整命令为 `cargo +1.89.0 clippy -p eltdx -p eltdx-runtime -p eltdx-protocol --all-targets --locked --no-default-features --features eltdx/full -- -D warnings`，实际exit0，来源c62716e加记录的dirty diff，SHA256为516bb299f2a73c9d27a4229d4bcad0314e51adc4fd83cf4715e53b73275ce773。前轮attempt10仅剩测试helper类型复杂度，使用PinReservationRuntime别名后通过。`--fix`成功不算严格lint成功；本结论仅引用未使用fix的attempt11。`format-apply-attempt02` 与独立 `format-check-attempt01` 均实际exit0；后者完整执行 `cargo +1.89.0 fmt --all -- --check`。

修正边界：移除未使用的私有包装/字段/事件分支，实际unstarted取消仍由UnstartedRejected负责；仅单元测试使用的helper限定cfg(test)，集成支持文件的dead_code例外仅限测试共享fixture。测试unwrap/expect许可限定测试目标。生产动态不变量改为typed Internal，固定常量/内建表与高参数数/大枚举仅在具体声明处注明例外；没有全局生产warning豁免。RawResultSender私有send不再返回无人消费的大型SendError payload，而返回送达bool，终态发布顺序不变；对应测试验证真实接收者和终态。私有metadata sponsor helper消耗Self，保持原授权/期限路径；订阅cursor保留先完整校验再修改。

`python-contract-source-attempt01` 实际603 passed、exit0，使用任务venv内先前候选native。它证明本轮Python源码合同通过，不能替代本轮Rust修改后重新构建的wheel/绑定行为验收。此前stage122的local3046/loopback276/golden103及stage123的Windows/Linux/full、Loom和独立wheel消费者仅证明各自记录候选；stage124修复后Windows/all-targets通过也不能推定本次lint修正的运行行为。下一阶段保存新候选后重跑完整受影响Rust正确性、doctest、feature/Loom/Linux，重建wheel并回归Python，再继续外部Rust消费者、包/文档、压力和性能。外部平台/真实协议缺口保持明确，整体目标active且无额度限制。

## Stage126：完整候选复验与交付工具修正

2026年11月17日，干净候选db82b29f66de15bac3d4ca65ab361b81e3b40e66，证据目录artifacts/unified/stage126-candidate。Linux Rust1.89/full合并SDK、runtime、protocol命令实际exit0，包括30 doctest；Windows相同命令exit101，唯一失败是deadline测试在操作完成后立即把25ms缓存broker快照当成实时租约。单独原用例又通过；源码确认pool_diagnostics只读缓存。测试现以同一socket额外非空请求、单Slot实时pin取得/身份/释放证明租约回收，再确认close、peer EOF、STOPPED及raw/decoded零。首次修正误要求关闭后仍有broker快照，green01实际失败；broker epoch在停止后消失，改为实际None合同后green02五项通过，runtime全目标严格Clippy也exit0。没有为此改变生产调度或增加sleep。

Windows Rust1.89的32显式feature子集、default/full以及最小/full生产依赖闭包全部命令exit0；部分非full组合仍有普通dead_code warning，本记录不称其严格lint通过。独立release wheel构建成功，wheel SHA256为4d48d03814eb8239549f36b729eb0017cc69fd292ee95499ab523ba031f46807，native为73f787e5d505848fe139322f264538e31ee0ba66c3eee3b1d4b0fcfa88cbda4c。任务venv和checkout native均换成该产物，完整Python local3046、loopback276、golden103均exit0；外部隔离venv/no-index/pipcheck/非空HQ/F10/EX/MAC/MAC-EX消费也exit0，隔离结论仍为process-path-only。metadata、MkDocs strict、HTML本地链接检查均exit0。sdist构建与inspect通过，实际从sdist重建wheel仍在session64112执行，观察确认编译器仍活跃，不能重启或填passed。

旧性能基线af471f1adf38757f6aa0188968db8110eb23f6ad已在独立managed worktree C:/Users/ax/.codex/worktrees/rust-sdk-performance-baseline/tdx抓包成功构建release wheel，同Rust1.89/Python/固定PROFILE，旧新lock各自保留，不伪称依赖完全相同。该检出只供基线，不把当前源码退回；后续所有实施命令继续显式使用原rust-sdk-implementation目录。WSL Python3.10缺ensurepip，改在任务cache内用virtualenv构建验证环境，psutil6.1.1/maturin1.15.0已安装；未改系统Python或默认工具链。

registry-observation实际读取三名称均404，保留HTTP响应/hash与UTC；不等于命名权或发布成功。首次crate archives在runtime打包失败，Cargo即使--no-verify仍从注册表解析未发布protocol，workspace patch不足。独立directory-packaging-probe实际使三个归档依次成功，正式工具现改为vendor锁定依赖、staging局部目录源、逐个注册已审查的下层归档及真实checksum，再由外部消费者只patch解包内容。正式脚本修改尚须在保存的干净新候选上完整重跑；不以探针替代消费者行为验收。包内不删版本/path验证，未实际publish/push/tag/merge。

接续：保存本轮测试/工具修正，执行新候选archive consumer、Windows平台/strict docs/外部Rust consumer、Loom/stable及受影响Linux回归；新候选wheel与Python结果按源码影响重建/补齐，再实际运行两平台默认压力、84trial性能及原始日志复算。外部macOS/多Python版本/真实生产协议等缺口按要求继续单列。source-complete不等于整体验收，goal active、无额度限制；所有失败attempt保留。


## Stage127：独立归档与当前 stable 实测

2026年11月17日，干净来源7f1f491f554cfa87433b1a4213ac828760be3fa3。artifacts/unified/stage127-delivery/linux-full-attempt01实际exit0：Linux/Rust1.89/full合并SDK、protocol、runtime与30 doctest均通过。新release wheel也实际构建成功，perf-candidate-build/wheel-build.json记录产物身份；checkout和任务Python测试环境仍使用db82b29的native，不能把旧Python通过投射到此产物。stage126的sdist-rebuild-attempt01现已结束exit0，实际从1437文件、261文档的sdist重建Windows abi3 wheel；此前“仍运行”是当时状态。

正式crate-archives-attempt01现已生成、检查三个归档，并基于实际解包归档构建外部最小Rust消费者；整体仍失败于loopback的单连接断言。独立诊断确认两个实际socket：第一页044d走普通池，后两页走endpoint池，054c又复用普通池，不是fixture唤醒连接。Windows/Rust1.89的platform-attempt01中普通测试、minimal/default/full、Serde、五种严格rustdoc、SDK全目标严格Clippy、fmt及最小/full依赖闭包均exit0；整条矩阵最后也失败在外部loopback同一断言。三归档通过不能代表消费通过。

实际当前stable为官方Rust1.100.0（2026-11-12），不是原用户stable1.98。Windows rustup直连attempt01被socket10013拒绝；attempt02经官方manifest/component SHA256验证后安装到任务局部目录并链接current-stable，未改默认工具链。Linux任务局部stable同为1.100。Windows current-stable-platform-attempt02与Linux current-stable-full-attempt01的功能测试均通过；整个流程均因严格Clippy失败而非通过。已知新诊断为固定chunks_exact可用as_chunks、可简化的Option分支，keep-going补充protocol测试中的is_multiple_of；下一步须逐层修正并同时验证MSRV1.89，不能据普通测试通过跳过strict gate。

实际默认原生压力仍0次、性能84trial仍0次。macOS、多Python版本、物理无Python/编译器环境与生产协议证据仍待。所有失败独立保留，不发布、push、tag或merge。


## Stage128：单服务器分页连接复用

基础7f1f491。普通HQ分页在第一页后无条件取得另一endpoint-bound Engine，即使普通目录仅有该唯一endpoint，仍额外占用物理连接。外部消费者单连接断言实际失败；新公开codes回归配置pool_size=1/max_connections=1，pagination-red-attempt01又实际复现第二页LimitExceeded/owner_connections。services::endpoint_engine现在在验证来源属于目录后，仅当目录只有一个endpoint时复用普通Engine；多源目录继续使用原固定来源池。没有提高连接限制或删除原消费者断言，也不改变PythonLegacy运行时路径。

pagination-green-attempt01首次已完成扫描，但新增显式cursor测试误用默认1600大小续读原page_size1游标，实际InvalidArgument；修正测试保持原page_size1后green02为6通过。测试逐请求断言0/1/2扫描和0/1显式续读均为同一物理连接身份。原外部最小消费者consumer-loopback-green-attempt01实际exit0；HQ七target回归hq-regression-attempt01为59通过，SDK/full/all-targets严格Clippy也exit0，均为记录dirty diff的局部证据。归档来源尚未重打包，完整新候选矩阵仍待，不能据局部通过称正式归档流程通过。

接续：先修Rust1.100新增strict lint且保持MSRV1.89，再在干净提交跑完整归档consumer、两平台矩阵/32feature/Loom与受影响Python产物，之后运行默认两平台原生压力和84trial性能。记录的失败/命令/日志/hash位于artifacts/unified/stage128-single-endpoint，统一验收继续，目标active无额度限制。

## Stage129：1.100严格lint与MSRV兼容修正

2026年11月17日。stage129第一次Linux当前stable严格Clippy（attempt01）确定了固定宽度`chunks_exact`、Option末支及其余稳定lint；Rust1.89协议测试98通过。将固定数组读取改`as_chunks`、Option分支用`?`、固定周期用`is_multiple_of`；range-loop改带来源索引的迭代器，枚举手写默认改语言内置derive，测试fixture与重复属性同步清理。try_update虽是1.100新建议，但独立rustc probe证实该API在1.89为unstable，因此保留`fetch_update`语义并只在五个精确调用点注明MSRV限制，未全局屏蔽deprecated。失败attempt01/02/03/04和试验编译错误均保留。

完成这些修改后，Linux当前stable1.100 full/all-target strict Clippy attempt05实际exit0；Windows MSRV1.89 full/all-target strict Clippy attempt03实际exit0。MSRV full合并SDK/runtime/protocol测试在较早stage129 diff attempt01实际exit0（SDK lib232通过/1 ignored，全部常规集成目标、protocol98、runtime130、deadline5、pin1、30 doctest通过）；其中当前diff的严格lint没有改变业务算法。Windows MSRV及1.100整平台矩阵、Linux MSRV/current-stable full已在最终修订diff运行中，结果以其JSON/日志为准；旧stage129 diff不自动代表最新diff。归档attempt01因未提交工作树被脚本正确拒绝，没有生成任何crate archive。

当前strict lint / Rust1.89 full测试通过。正式archive/外部consumer、两种stable 32-feature矩阵、Loom、候选wheel与本机Python全套、无Python环境、两平台原生压力和84trial性能仍未完成。不得把局部严格lint/full test扩大为统一验收。

## Stage130：候选复验结果与最终矩阵

2026年11月17日，检查点提交 `2f3526169e846a07943b2f5e0084312f24aa94cb`。Windows x64/MSVC Rust 1.100.0 platform attempt01 保存于 `artifacts/unified/stage130-clean-candidate/windows-current-stable-platform-attempt01/`，最后仅在fmt失败。attempt03复用专用Rustup toolchain但联网consumer锁生成超时；attempt04启用Cargo离线，完整矩阵31个Cargo门禁全部exit0，包括protocol/runtime、minimal/default/full SDK、Serde、strict rustdoc、strict Clippy、fmt、依赖闭包及所有consumer模式。当前candidate即attempt04成功。另用系统Rust 1.98.0 执行platform attempt02也通过31个门禁，记录在 `windows-stable-platform-attempt02/`，作为额外兼容性数据，不替代官方1.100和MSRV1.89矩阵。

同候选的Rust-only PATH隔离消费者 attempt01 在 `cargo generate-lockfile` 请求crates.io `config.json` 时连续超时，未进入consumer构建；原始日志和失败状态保留在 `rust-only-path-isolated-attempt01/`。离线attempt02现已exit0：最小及full依赖树均无Python/PyO3/maturin；外部Rust consumer的lazy、loopback、offline、financial、F10、EX、MAC、MAC-EX模式，以及offline/F10/EX/MAC禁用模块的负向检查和启用检查均通过。该检查仅证明PATH不暴露Python可执行文件，不能替代物理隔离的无Python容器。stage130文档metadata/MkDocs/site links attempt01在旧检查点通过；加入本次日志后将重跑正式文档门禁。

Windows MSRV1.89 platform attempt01执行于 `2f35261`，协议/runtime、minimal/default/full、Serde、五组strict rustdoc、SDK全目标strict Clippy及所有运行测试/doctest均通过；最后 `fmt --check` 因Rustfmt1.89与1.100对 `eltdx::__python_compat` 和 `eltdx::RawPolicy` 的排序相反而失败。现在测试改为crate-qualified路径，Rustfmt1.89和1.100独立的全仓fmt命令均exit0；完整MSRV平台矩阵待新提交后复跑。旧失败记录保留在 `windows-msrv-platform-attempt01/`。

## Stage131：Rust 1.89 / 1.100 最终平台矩阵

提交 `50e97c2469319e78a3b1309b84e67871f2c61d79` 的Windows x64/MSVC最终平台矩阵均通过，完整报告及逐命令日志分别位于 `artifacts/unified/stage131-clean-candidate/windows-msrv-platform-attempt01/` 与 `artifacts/unified/stage131-clean-candidate/windows-current-stable-platform-attempt01/`。Rust 1.89 使用主机已安装工具链；Rust 1.100 使用任务局部 `current-stable` toolchain。两个矩阵都在Cargo offline模式下执行，各有31条门禁命令、全部exit0：协议/runtime测试、minimal/default/full SDK行为与all-targets、Serde合同、五组严格rustdoc/doctest、SDK full all-targets strict Clippy、fmt、最小/full normal+build依赖闭包，以及lazy/loopback/offline/financial/F10/EX/MAC/MAC-EX外部consumer。两个结果的 `source_sha` 相同且工作区均为clean。

这些平台矩阵中的candidate-only ignored压力用例尚未执行。较早提交 `2f35261` 的Rust 1.100 attempt04、Rust 1.98 attempt02与Rust-only PATH consumer attempt02仍作为补充证据保留；新候选仍需运行两版32 feature子集、Loom、正式crate archives/解包consumer、文档站点检查、最终wheel与完整Python回归、Linux行为、两平台默认原生压力及84-trial性能记录。物理无Python镜像、macOS、多Python版本和生产协议抓包仍需要外部环境/证据。整体验收仍active。

## Stage132：Feature、Loom 与实际归档消费

Windows feature matrices 在 `af0e9cf5adcabed49928f6d1523325eb9539364f` 上以离线模式分别使用Rust1.89及任务局部Rust1.100执行，各37条cargo命令全部exit0。矩阵包含五个feature的32种显式子集、default/full、最小/full normal+build依赖树及对Python/PyO3/maturin的排除断言。非full feature组合可能显示dead-code warning；这里通过的是编译检查，不把它描述成各组合的strict lint。报告见 `artifacts/unified/stage131-clean-candidate/windows-msrv-features-attempt01/matrix.json` 和 `windows-current-stable-features-attempt01/matrix.json`。

同一候选的Windows Loom运行 `cargo +1.89.0 test -p eltdx-runtime --features loom --locked` 与任务局部 `cargo +current-stable ...` 均exit0；每个工具链都实际运行132个runtime单测，其中两项Loom并发模型成功，另有deadline5和pin handoff1成功。命令日志及SHA见 `artifacts/unified/stage132-checks/loom-results.json`。这不是socket或跨平台压力证据。

正式 `rust_sdk_packages.py archives` 在干净候选 `af0e9cf5adcabed49928f6d1523325eb9539364f` / Rust1.89上exit0：协议、runtime和SDK三个实际 `.crate` 均已生成并检查，基于归档逐文件checksum登记staging directory source，再仅从实际解包内容构建外部消费者。24条工具命令全部通过，其中11次consumer运行覆盖最小、loopback、default、full及F10/offline/financial/EX/MAC/MAC-EX；报告为 `artifacts/unified/stage132-checks/windows-archives-attempt01/packages.json`。这是本地归档和patch模拟消费，不是发布、注册表解析、无patch消费者或注册表身份验证。

`artifacts/unified/stage132-checks/docs-attempt02/results.json` 绑定于 `031e5aedb636c88ce8e9da9747790a3fc2af1cfd`，`check_release_metadata.py`、`python -m mkdocs build --strict` 和 `check_pages_links.py site` 均exit0，日志SHA256随报告保存。attempt01没有有效汇总，因为PowerShell包装器未预建静默成功命令的空日志文件；它不作为通过或失败的文档证据。最终wheel/Python、Linux行为、两平台压力、84-trial性能和外部环境缺口仍未完成。

## Stage133：最终 Python wheel 与兼容回归

干净提交 `ef6b243bfc67a9f0d4dde8538967b911a42218ed` 在Windows x64/MSVC、Rust1.89、Python3.12.6下执行 `maturin build --release --locked`，离线构建exit0，生成 `eltdx-3.3.5-cp310-abi3-win_amd64.whl`。wheel SHA256为 `e4b47923031756f514e34171d55aefc1bcbea08c93db17348a1eb4c55adb36fa`；封装及checkout测试路径的 `_native.pyd` SHA256均为 `465e28d1dc950a97ce36bb3ee82766c6aebe52448d3486fad5203b67c030de66`。之前被忽略的checkout native已在构建前备份到 `artifacts/unified/stage133-final-python/prior-checkout-native.pyd`，测试后续都使用候选wheel同字节native。

`round4-local-attempt01` 有3045通过/1失败，唯一失败为全局系统安装ELTDX metadata 3.3.2而源码候选3.3.5；失败原始日志保留。task venv从候选wheel本地安装3.3.5、保留host pytest后，完整round4-local attempt02为3046通过/0失败。相同候选与task venv上的round5-loopback为276通过，round3-golden为103通过；各组日志、计数、source SHA、安装version及native hash记录在 `artifacts/unified/stage133-final-python/{round4-local-attempt01,round4-local-attempt02,round5-loopback-attempt01,round3-golden-attempt01}/result.json`。

独立checkout外wheel消费位于 `wheel-consumer-attempt01/installed-wheel.json`：只用本地 `--only-binary` wheel安装，`pip check`、public API consumer及wheel/installed native字节hash比对全通过。外部临时venv经PATH隔离后找不到rustc/cargo/maturin，证据明确标为 `process-path-only`，不代表物理无工具链镜像。最终wheel、local/loopback/golden和独立消费的整体候选门禁通过。Linux行为、Windows/Linux默认原生压力、84-trial性能仍待；macOS、多Python版本、生产协议抓包与物理无Python镜像仍是外部环境证据缺口。

## Stage134：Linux 最终行为与两平台默认原生压力

2026年11月18日，干净候选 `588d5e439bffe5a61e8ff21c2d7e7f1e658686d4`。Linux Ubuntu22.04/Rust1.89在任务专用工具链及离线registry cache中运行full合并命令（SDK、runtime、protocol；`--no-default-features --features eltdx/full --locked --offline --no-fail-fast`），attempt02实际exit0，65个target汇总1111项通过，含SDK 30 doctest；明确ignored压力由独立负载执行，不记作普通测试通过。Linux Loom命令 `cargo +1.89.0 test -p eltdx-runtime --features loom --locked --offline` 实际exit0：132单测（含2模型）、deadline5、pin_handoff1。完整日志、逐target计数、lock/source/log hash见 `artifacts/unified/stage134-linux-final/results.json`。

原Windows worktree的Git指针不能由Linux原样解析，先用Git archive导出干净候选到Linux本地文件系统，Windows/WSL核对源档SHA256同为 `1dc997c2f2fe498b02c0122ae9a8f54b6db2ed87bcae79e0595205be594684f2`。full attempt01在启动时找不到cargo而exit127，没有进入编译；attempt02使用显式CARGO_HOME/RUSTUP_HOME/RUSTC/RUSTDOC后完成，原失败未覆盖。压力需要Git commit/tree/blob证据，另建 `/root/.cache/eltdx-sdk-validation/stage134-linux-checkout` 的共享clone，HEAD与候选一致且clean；没有把解包源档冒充Git checkout。

同一候选在Windows x64/MSVC及Linux WSL2分别执行 `rust_sdk_stress.py run --implementation-complete`，均使用Rust1.89/full/release/default counts，十个case全部exit0，runner原始事件与资源日志复算均为passed，随后各自独立 `verify` 实际exit0。Linux close为10000次、Windows为2000次，按事前平台政策执行；unique125000、inflight2000、subscription/limits/retry/financial/f10各1000、mac_cache500、budgets32000的终态数不减少。每个负载有独立预热，预热不计业务终态；物理请求、业务identity、取消确认、关闭、raw/decoded预算、线程/socket/FD或handles与RSS阈值均从原始记录重算。

Linux本地原始证据保留于 `/root/.cache/eltdx-sdk-validation/stage134-linux-stress-attempt01`，副本归档为 `artifacts/unified/stage134-linux-final/linux-stress-attempt01.tar.gz`（SHA256 `7b7aa9c1270df191530eb27a83f6d88229126cece663e9b58aca4b0303e00b16`），归档包含原始日志、资源、事件及二进制hash，排除target目录，实际二进制保留在原Linux目录的target中。Windows原始证据为 `artifacts/unified/stage134-windows-stress-attempt01`；两边副本位于 `stage134-stress-inputs`，聚合器核对相同候选tree/源码blob/lock/fixture/script并再读两边全部原始数据，最终结论以 `stage134-linux-final/native-stress-aggregate.json` 与退出码为准。

跨平台aggregate实际exit0，报告status=passed、两平台各10场景。Linux全部case最高RSS 16695296B、线程46、FD20、冷却RSS增量8060928B；Windows对应19496960B、线程50、handles169、冷却RSS增量2314240B，均满足事前政策。两边budgets峰值raw220B、decoded12582912B、queue28、live_actors/configured_workers4；结束后预算和活动actor/queue归零。这里是采样和合成负载证据，不推定生产服务器长期资源行为。

候选588d5e4上的metadata、MkDocs strict和站点本地链接命令也均exit0，记录在stage134 results.json。性能对照见stage135；该文档三门禁先于stage135文档修改，stage135提交前按新文档重跑。Windows两版Rust平台/feature、归档consumer及最终Python回归仍以stage131–133各自候选为准；其后到588d5e4仅文档/恢复记录变更，没有扩大旧结果的源码范围。macOS、多Python版本、生产协议、物理隔离环境及发布后无patch注册表消费继续单列；目标active，无额度限制。

## Stage135：Windows/Linux 配对性能测量

候选 `a3cc4c2317f4714b0e80de29d8f899aef664a59b`，冻结基线 `af471f1adf38757f6aa0188968db8110eb23f6ad`。两者各自由 `maturin build --release --locked` 构建；Windows/MSVC使用Rust1.89/Python3.12.6，Linux Ubuntu22.04使用Rust1.89/Python3.10.12。候选与基线保留各自Cargo.lock hash，不宣称依赖完全相同。每平台固定profile opt-level3/debug0/LTO=false/codegen-units16/incremental=false/panic=unwind，500 samples、50 warmup、7个独立trial/曲线，交错顺序，共84次run；外部网络状态unrun。

Windows run和raw verify都exit0：`artifacts/unified/stage135-performance/windows-measurement/`，candidate wheel SHA256 `a34e90464391c556648fa076ec4e640885be2c2a1e52ce2432d6b8d1c72f2afd`，native `5d997d44a83869b994bcf7555defd7cc5d8d84535a3d706682c437a80f4d7640`；baseline wheel SHA256 `81caf775f94aebb212fbb5397bc88b836ad797382e3a0995e9f290a1b441aca0`。84/84 run无错误，外部测量未运行。

Linux baseline/candidate build、run、raw verify均exit0，Linux结果压缩归档解包后的独立verify也exit0。完整压缩raw证据 `artifacts/unified/stage135-performance/linux-measurement-attempt01.tar.gz` SHA256 `639ebb1898ffb3135673d0e522c4680e0c8cc3621f7233e8d20d8fa0f75cce0e`；candidate wheel SHA256 `8f8940e711527073431a050d303f43c3bc8540796e8c91ec61f53ff4d8c09955`，native `a0af568a32a3fcf24c58e433d61afa97337b56b572dfff65e35cd458ff0a4f57`；baseline wheel SHA256 `47c3da197167894f82c3f0b6c252357dec7c16490b22e1621662f0d7ad3dbff6`。摘要、各项锁及log hash在 `artifacts/unified/stage135-performance/results.json`。

candidate/baseline p50比率（>1表示候选慢）为：Windows parse1.0043、projection1.0049、loopback2.3671、close1.0570；Linux parse0.9628、projection0.9752、loopback1.8178、close1.0368。loopback测的是本机合成服务器，候选额外绝对p50约0.17–0.21ms；它不代表公网请求或真实服务器吞吐。Rust core parse严格策略p50另行记录，不与legacy Python策略作减法。结果按测量政策完整报告，不设必须提速门槛，也不以比值替代API兼容、生命周期或产品验收。

失败准备attempt均保留：Linux安装venv首轮代理超时、绕过代理后因旧apt索引404、更新索引后安装成功；baseline构建attempt01使用了不存在的staging路径，未开始编译，attempt02成功。Windows当前候选wheel build通过。Stage135仍不补齐macOS、其他Python版本、物理无编译器镜像、注册表发布后无patch消费、生产MAC握手/category22/涨跌停权威规则等外部证据。

## Stage135 文档审计与门禁

已在[最终验收索引](final-acceptance.md)为R01–R12逐项记录局部证据和未闭合条件，全部保持“部分”，不将本地fixture、不同候选或缺失的生产/平台证据升级为全通过。stage135文档更新后，`check_release_metadata.py`、`mkdocs build --strict`、`check_pages_links.py site`及`git diff --check`最终结果和日志SHA256保存在`artifacts/unified/stage135-docs-attempt04/results.json`。attempt02曾因T30索引的中文fragment与MkDocs生成id不符而失败；修正为`stage135windowslinux`后通过，失败日志保留在attempt02。

文档检查点`8e4a7ca1196bc239095dc72903ad81cf919d0e76`提交后再次执行上述四项命令，均exit0，见`artifacts/unified/stage135-docs-attempt05/results.json`。随后对照Linux原始构建报告更正本页误抄为Windows值的Linux native哈希；原始性能报告和性能数值未变。更正后的最终文档门禁记录为`artifacts/unified/stage135-docs-attempt06/results.json`，以其中实际退出码和文件hash为准。

## Stage136：Windows Python 3.10–3.14

候选提交`e2b8819c4729de28f0472ecbe743b0c2e100872f`只调整跨解释器测试假设，没有改运行时代码。由该候选构建的Windows x64/MSVC abi3 wheel SHA256为`82b0bf70a847ea7775079cb4d958130cfca850e9ca515ebf1e38b686de65fd3e`，native `_native.pyd` SHA256为`465e28d1dc950a97ce36bb3ee82766c6aebe52448d3486fad5203b67c030de66`，Cargo.lock SHA256为`214eecd8f24fd6c3a2bafc519087e608e0cb2df4fa9c409db33bfba19c475143`。Python3.10.22、3.11.18、3.12.6、3.13.18和3.14.10均安装了同一wheel，`pip check`均exit0，实际native hash均相同。

五个解释器各自执行`round4-local`、`round5-loopback`、`round3-golden`，分别为3048、276、103项通过，合计17135 passed、0 failed、0 errors、0 skipped。每个解释器的临时独立wheel consumer完成本地`--only-binary=:all:`安装、`pip check`、公开API非空TCP回环查询及关闭，三个命令均exit0。consumer工具链隔离记录为`process-path-only`，不等同物理无Rust/cargo/maturin镜像。

Python版本差异修正在测试层：AST快照不再依赖`ast.unparse`的括号格式，Enum反射忽略CPython内部MRO/签名细节；长度提示与datetime错误断言改为结构化或对照当前解释器行为。3.14首轮失败日志保留，修复后的完整五版本复验通过。逐版本JUnit hash、安装/native身份、consumer命令和报告SHA汇总于`artifacts/unified/stage136-python-matrix/results.json`（SHA256 `d0ea046b18f962ee719647c626186aa4bdc0a2b855162c1729bdca0476e846b2`）；各原始日志与JUnit在同目录的`python-3.10/`至`python-3.14/`。

该矩阵补齐了Windows上的声明Python版本范围，不补齐macOS/非Windows wheel、物理隔离环境、公开registry无patch消费、生产MAC/setup/category22样本或权威涨跌停规则。统一验收仍active；这些外部证据缺口维持未闭合。

stage136文档 attempt01 针对本节与验收索引的更新执行了`check_release_metadata.py`、`mkdocs build --strict`、`check_pages_links.py site`及dirty-tree `git diff --check`，四项均exit0，逐命令SHA和日志见`artifacts/unified/stage136-docs-attempt01/results.json`（文件SHA256 `1d8c0013c9efa9af1e78e87983c5c9dc45c31466067b12392b5b2f5a5ecd8d81`）。恢复提交`fa9355e`之后再次执行相同四项门禁，均exit0且Git工作树clean；逐命令日志及hash见`artifacts/unified/stage136-docs-attempt03/results.json`（文件SHA256 `33ceffc0a69374ca7b74c76a74c0d3d74966de5e7ca2249ad885111621b0e41a`）。attempt01保留dirty-tree证据，attempt03绑定已提交的文档树，不相互覆盖。

## Stage137–138：Registry观察与当前归档

提交`aa4255a2e9baeb547ae70f30a67b671bef5cef99`上的只读crates.io观察于`2026-11-17T17:55:41Z`完成：`eltdx-protocol@3.3.5`、`eltdx-runtime@3.3.5`和`eltdx@0.1.0`均HTTP404。原始响应、Rust1.89版本、候选lock SHA和退出码见`artifacts/unified/stage137-registry-observation-attempt01/packages.json`（SHA256 `4cb9969e56817b5149ffeb9f5e1dbf9229d6dc9f068c0e2c4fa073692c360f91`）。这只表示所记录时点查无该名称，不证明名称可发布或账号拥有权限；没有执行发布dry-run或上传。

同一源码树的`rust_sdk_packages.py archives` Windows/Rust1.89 attempt成功：24条命令exit0，生成并检查`eltdx-protocol 3.3.5`、`eltdx-runtime 3.3.5`、`eltdx 0.1.0`三个crate归档；外部Rust consumer从实际解包内容运行11种lazy/loopback/default/full/F10/offline/financial/EX/MAC/MAC-EX模式，均通过。归档SHA256依次为`f12daac55b851830782f8bfed834775ca9acadb37898156f0dc5c633a0150910`、`3d012ac9698de03dc49409f20cfa992fb2b056a834230e80eb0c4354cf6b0c37`、`568ec8eb422337fcd123db3d4cbae50672c1f72456f9173e37722cecb3312cbe`；报告为`artifacts/unified/stage138-archives-attempt01/packages.json`（SHA256 `1519ace848c8809e5a8ad8c337c9a043955f9c26a444c2683471a47f38e1530f`）。这是directory-source与unpacked-patch本地模拟消费，不是registry消费。

发布后无patch注册表消费仍不可执行：当前下层候选名称未出现在registry，实际发布也不在本次授权范围。stage138不提供macOS、物理隔离或生产协议证据；统一验收继续active。

stage139 attempt02在干净候选`a000eaabc7b8e479b9dd288d8a12a548dd090acc`上通过metadata/mirror、MkDocs strict、站点链接和diff-check，报告SHA256 `42732c380e73d5dabbca70d13bc2bdeff7710da63e560e773a97703b82a1374a`。用户中断附近的attempt03结果文件完整，dirty候选四项exit code均为0；保留其记录，不覆盖。验收口径更新后的attempt04–06最终文档候选均在dirty状态下四项exit code为0，attempt06结果JSON SHA256为`424cfed41146d834ffb6f6f0425be4de09baa29b32cb6685bcc5b4cee51fdff8`。随后会对本恢复记录的最终版本执行门禁并提交文档。

## Stage140：当前候选打包与独立 Linux 消费

本阶段候选是干净提交 `16d367e3896247bcd15a89870cf22f482414cfab`，tree `607693b60070f3d3490ee61a809895afe470272a`。它与stage136候选只差文档及恢复记录。Windows锁文件散列沿用stage136；用于Linux的 `git archive` 导出 SHA256 `d1a16c51f674848e85ed73336efa58bd8719cd53428a5ce16cc8c8ba14e2bf39`，导出锁文件的LF字节散列 `589f36a2855fe6f455031205214d7bf274d8b119e443f4190bce5d07bf2b1fb4`。所有下列目录位于 `artifacts/unified/`。

| 项目 | 实际结果与证据 |
| --- | --- |
| Registry 观察 | `stage140-registry-observation-attempt01/packages.json`，SHA256 `5e3283e1c22965b225cc43bbc4a36b96542ad6c849599fcf948717a2e3953722`。UTC 2026-11-17 18:56:33–34，三个crate名称均404，无实际发布。 |
| Windows 归档 | `stage140-archives-attempt03/packages.json`，SHA256 `a5e82fa292f7c95207d742b6ffe706bff420320c72c5666706aae21eb9bb84b5`。24条命令exit 0，3个归档hash均与stage138一致，11种解包消费通过，仍使用局部目录源及patch。attempt01、02被暂停中断，保留原始日志且无完成报告。 |
| 首包发布 dry-run | `stage140-protocol-dry-run-attempt02/result.json`，SHA256 `83ef9df1882e9b04cc70a427b2d976ed5f799def5895eacd19bfb87497358b81`。`cargo +1.89.0 publish -p eltdx-protocol --dry-run --locked` exit 0，标准归档编译通过且Cargo明确跳过上传。attempt01指定offline而exit 101。 |
| Linux x64 wheel | `stage140-linux-wheel-attempt02/result.json`，SHA256 `fc474a5910dc43575bed10add767d12dda97e0dcff1aa1be46ccf1a3f969c2dc`。WSL2 Ubuntu 22.04，Rust1.89/maturin1.15、CPython3.10构建abi3 wheel，exit 0，wheel SHA256 `6303163f21ff7143013ba27a6d1ad44418e8dede07c8f787c5dae237fd8f195e`。attempt01在PowerShell传递shell脚本时失败，未进入构建。 |
| 无 Rust 的 Python 消费 | `stage140-isolated-wheel-attempt02/installed-wheel.json`，SHA256 `2372c2eb531dcbb716f1f2bbf91fba443d01ab1c851ac9725509d93b4cb0b97f`。完整镜像中没有rustc/cargo/maturin及C编译器；CPython 3.12.16二进制离线安装、pip check和回环非空查询/关闭三项exit 0。镜像摘要、原始日志及过程记录见同目录。attempt01的内部消费成功，但外层包装器把末尾CR传给shell而返回2；修正后新attempt的外层exit 0。 |

隔离使用官方 `linux/amd64` OCI 镜像的展开文件系统。WSL2的独立mount/PID/IPC/UTS/network命名空间不挂载宿主源码或工具，验证时网络只启用loopback。Python镜像 `python:3.12-slim-bookworm` 的 manifest digest 是 `sha256:0f086103b026048cc50cb5da25ec435c023c5241a83fc44daea593377abc61c4`，rootfs tar SHA256 `b16b488c85b743bef8594b9811f1ab5ada8735b65bde702255ceac215b07d7c4`。镜像导出及检查散列见 `stage140-oci-inputs-attempt01`；这证明工具链隔离，不推断物理硬件或macOS产物。

无Python的Rust隔离结果见 `stage140-isolated-rust-attempt01/`。镜像 `rust:1.89.0-slim-bookworm` 的 manifest digest 是 `sha256:294917190b5a3fed18d3303213943f40ec9b644b3cd6e5cdc8cd029334a770b3`，rootfs tar SHA256 `32627f624fc8c7dfd65c14c0141e90b0a5ac4e14fac39e4819071297beef1f07`。实际运行12次独立消费者场景，验证offline/F10/EX/MAC关闭时分别产生预期的E0432、启用时编译通过；最小和full生产依赖树均无Python绑定。镜像内验收脚本写出的 `exit-code.txt` 为0；其 `consumer.log` SHA256 `9ecdb9cfa0bbaec9c944c5b072840dbb52b3ad534d819a36c26b1f19c7917fb3` 与镜像内散列一致。外层WSL包装器在复制完整证据后因末尾CR将 `exit 0` 解析失败而返回2，保留此状态，不能把外层run标记为exit 0。

macOS runner入口已在本地准备：向公开仓库的 `codex/rust-sdk-implementation` 分支推送含工作流变更的候选时，仅在macOS执行Rust 1.89/stable平台矩阵与归档消费；不触发PyPI/tag发布。工作流用actionlint 1.7.12检查，见 `stage140-actionlint-attempt01/result.json`。候选尚未推送，没有macOS运行结果。后续可对同一远端候选使用已有 `Publish` 手动模式，只构建和验证wheel/sdist，不上传到PyPI。缺少crates.io发布凭据及新生产证据；MAC-EX登录/setup、非空category22及涨跌停规则的生产结论仍未验证。

交易所规则文本的第一轮取证成功下载了上交所通知、修订说明和深交所通知，北交所主域名返回403；原文及状态散列见 `stage140-exchange-rules-attempt01/results.json`。第二轮从北交所公告域名下载当前规则，详见 `stage140-exchange-rules-attempt02/results.json`；同目录的上交所规则正文附件SHA256为 `fc922c433438b2636cb631eab25cca405209712acbb6aaded768c45456ff8888`。条款与适用限制见[决策记录](decision-register.md)。规则文本未提供历史逐证券类别、风险状态与上市日；尚不足以启用生产profile。

## Stage141：公开 registry 无 patch 消费入口

干净候选 `2540b02f5a9c52bff6c28cc37fbf67b6473c5fd6` 增加只读 `registry-consumer`。它要求下载的三个 `.crate` 与公开 checksum 一致，核对候选的源码字节与许可证，再在工作区外用全新 Cargo home 生成 lock、核对三包版本/来源/校验值并运行既有11种消费者场景。产品源码与工作区 Cargo.lock 未改。下列证据在 `artifacts/unified/`：

| 项目 | 结果 |
| --- | --- |
| 消费验证合同 | `stage141-red-attempt01/pytest.log` 保留新增入口及锁检查尚未实现时的6项失败。`stage141-green-attempt02/pytest.log` 记录7通过，SHA256 `64a614102fc81276bdcacd0d424fdb5b9fddfc2e71ce890608b5a25126e4aaf1`；模拟已发布的成功场景验证命令、来源和证据流程。 |
| 真实 registry | `stage141-registry-consumer-attempt01/packages.json`，SHA256 `9de1c1827c632a603bc9a81e1e4b387756450ddeed999ed3f272f3a410bf14f5`。2026-11-17 20:31:16–18 UTC，三个名称均404；命令exit 1，未进入Cargo消费。无发布凭据且未上传。 |
| Windows 归档回归 | `stage141-archives-attempt01/packages.json`，SHA256 `d689be960ad89757c924677789224ea3d45a5d1b15e8c87c9e0558163ccb3516`。24条命令exit 0，三归档hash与stage140一致，仍是本地目录源及解包patch消费。 |
| 文档 | `stage141-docs-attempt01/results.json`，SHA256 `472851f5993cfda947e7af5fb7956feea1c93032505f7dc7d1102b8a909faeff`。严格构建与站点链接通过；metadata/mirror、Ruff和diff检查亦通过。 |

接续：macOS候选未推送，须获得公开推送授权或接入现成macOS runner；三个 crate 发布后按[发布政策](release-policy.md)再次执行 `registry-consumer`；生产证据缺口与stage140相同。

## Stage142：从源码分发包重建 Linux x64 发布 wheel

干净候选 `b9d50758d3b711786c0802fc8e6458fa9ab06bd4` 在 Windows 上以 maturin 1.15.0 生成 `eltdx-3.3.5.tar.gz`，归档检查通过，包含1438个文件、261份镜像一致的文档。sdist SHA256 `7b1cc8733fb78e5b36088c57ba9821c57093a791c46163a97a8e863d57ce2f1d`。记录位于 `artifacts/unified/stage142-sdist-attempt01/`。

从该归档解包，在 WSL2 隔离的 `quay.io/pypa/manylinux2014_x86_64` 文件系统内以 Rust 1.89.0、CPython 3.10.22、glibc 2.17 和 GCC 10.2.1 离线运行 `maturin build --release --locked --compatibility manylinux2014`。镜像摘要 `sha256:e6a785657009c612fe2a85fa933051d03a50ba62b1c5e47d62abcab546a2e423`，锁文件 SHA256 `214eecd8f24fd6c3a2bafc519087e608e0cb2df4fa9c409db33bfba19c475143`。生成的 `eltdx-3.3.5-cp310-abi3-manylinux_2_17_x86_64.manylinux2014_x86_64.whl` SHA256 `49ecdcce3427ab67cd534b20942c42f9c13137be0f12b84612018fea5ef4452d`。构建成功后的首次离线 MCP 冒烟因无法下载可选依赖返回1，保留 `stage142-manylinux-rebuild-attempt01/result.json`（SHA256 `0e70b62227f3e9fcd8f542f112fbda77bb2014080e5377c9aa256048924b78ff`）。

对同一 wheel，CPython 3.10.22、3.14.10 均通过无索引二进制安装、`pip check`、本地非空公开 API 查询与关闭。两版本也各自通过带 MCP 的 `verify_wheel_matrix.py --single-wheel`，仅依赖安装阶段使用 PyPI。四个验证进程均 exit 0，见 `stage142-manylinux-consumer-attempt01/exits.txt` 与 `result.json`（SHA256 `d71d581ea2b3ca39233e2818dcd360592f20f67b0dad6fd47d90bb715f9cde8a`）。这一证据覆盖 Linux x64 发布标签及 sdist 重建；无编译器镜像证据仍由 stage140 提供。Linux arm64、macOS、公开 crates.io 发布及生产协议证据仍待取得。

## Stage143：从源码分发包重建 Linux arm64 wheel（模拟环境）

使用 Stage142 的 sdist（源码 `b9d50758d3b711786c0802fc8e6458fa9ab06bd4`，归档 SHA256 `7b1cc8733fb78e5b36088c57ba9821c57093a791c46163a97a8e863d57ce2f1d`），在 WSL2 x64 上用 QEMU AArch64 6.2 模拟 ARM。官方 manylinux2014 aarch64 镜像 digest `sha256:c2995cae5e2d433fbe757d1466486727b3edd68ba644cd60df253365f35fda9e`，使用 glibc 2.17、ARM Rust 1.89.0、maturin 1.15.0 离线编译，整个进程 exit 0。命令、镜像与日志散列见 `artifacts/unified/stage143-arm64-build-attempt01/result.json`（SHA256 `12c24d22bb58ee9eb16d56b59256d7663a6bc23faabcdc24e31c8f13cd503839`）。

`eltdx-3.3.5-cp310-abi3-manylinux_2_17_aarch64.manylinux2014_aarch64.whl` SHA256 `dd0ea192e344e53922555ce8b5187813932b497fd7e89f984423670854665077`。原生扩展 ELF 机器号为 183（AArch64），SHA256 `39d3f3adebec11f35aeed6e9d48baf1a3f7f888bd595c9411e0c10f7a19f4af3`。CPython 3.10.22、3.14.10 同一 wheel 的无索引二进制安装、`pip check`、公开 API 非空回环查询与关闭均通过，各三条命令 exit 0；报告分别在 `cp310/installed-wheel.json` 和 `cp314/installed-wheel.json`。未在这一模拟环境执行 MCP 验证；该结果早于 Stage145 的商品总数修复，也不替代最终候选在原生 ARM 机器上的构建和运行。

## Stage144：带证券状态与日期的交易规则证据

在源码提交 `0f7b2dad4afa325f039e5f255ca900d1016ffc2f` 上读取了交易所及官方披露平台的公开资料。`artifacts/unified/stage144-exchange-status-attempt01/` 和 `stage144-exchange-status-attempt02/` 分别保留请求响应、时间、HTTP 状态、原始文件及散列。两次下载中保留的上交所网页没有计入五份证券边界公告。用 pypdf 逐页检查了纳入的五份 PDF，共 18 处核对，复验文件 `stage144-exchange-status-attempt02/verified-notices.json` SHA256 `4cead22131f482203315cdf68d1cedc929f383d5464eb964e8f3790a939a5206`。

[决策记录](decision-register.md)列出沪深风险警示、创业板上市前五个交易日、北交所上市首日和退市整理首日等已核对案例。仍缺交易日历、逐日状态以及与昨收或除权参考价对应的交易所实际涨跌停价样本。未扩大 `UnknownRule` 的生产规则范围，也未取得 MAC-EX 登录/可选 setup 或 category 22 非空协议数据。历史记录中 category 22 在 18 个曾可达主站都返回空；稳定历史资金流仍走 F10。

同一候选的 GitHub `git push --dry-run origin HEAD:refs/heads/codex/rust-sdk-implementation` 确认能创建新分支，没有实际推送。仓库启用了 Actions；候选 push 工作流仅运行 macOS Rust 1.89/stable 平台与归档任务，分支上的 `Publish` 手动运行可以产生发布审计用 wheel/sdist（含原生 Linux arm64 及 macOS 两种架构），不会走 tag 专属 PyPI 上传。当前没有已配置的本地 crates.io 凭据，GitHub 仓库也没有配置发布用的仓库级 secret。macOS runner 和 registry 发布仍没有执行证据。

## Stage145：MAC-EX 公开主站与商品总数兼容修复

Windows CPython 3.12 安装了 Stage136 的 wheel（SHA256 `82b0bf70a847ea7775079cb4d958130cfca850e9ca515ebf1e38b686de65fd3e`）。对项目内置的两台公开 MAC-EX 行情主站，Python 标准登录、全市场商品总数和关闭通过，两个主站均返回110651。与[上游历史实测](https://github.com/electkismet/eltdx/pull/32#issuecomment-6676380445)的调用路径一致。原始帧、解压数据、时间、脚本及散列均留在 `artifacts/unified/stage145-mac-ex-public-attempt01/` 与 `stage145-mac-ex-wire-attempt01/`、`stage145-mac-ex-wire-attempt02/`。

旧登录样本在独立Rust客户端上失败：记录 `stage145-rust-public-attempt01/result.json` 与 `stage145-rust-wire-attempt01/result.json`。两条路径发出的92字节请求散列相同，透明本地转发确认主站帧头和299字节解压长度相同，但分钟和秒的字节随时间变化；换成即时采到的完整回复后，严格匹配可以通过。即使严格登录成功，修复前的生产商品总数仍失败：`stage145-rust-fresh-attempt01` 实见主站返回31字节，而解析只接受23字节。该结果单列，不以登录阶段通过代替全流程通过。

使用真实生产商品总数帧建立回环复现，`stage145-mac-count-red-attempt01` 返回101，在相同23/31字节断言处失败。提交 `45f658d6842765483420942667b37ab9866fda0c` 只在MAC-EX目录路径增加带 `TDX_DS` 前缀、长度恰好31的格式；小端计数仍从偏移19读取，不解释尾部8字节。标准EX仅接受原23字节布局，截断帧继续报错。`stage145-mac-count-green-attempt01` 四个相关Rust测试目标共86项通过，无失败；格式和diff门禁通过。

在干净提交 `45f658d` 上构建独立Rust consumer workspace（仅依赖SDK的`mac` feature）。即时完整登录回复作为显式、窄范围证据，分别对两个实际主站执行登录、全市场商品总数与关闭。两次均exit 0，返回110651，与同一轮Python结果相同；见 `stage145-rust-fresh-attempt02/result.json`（SHA256 `5fef8a791f193308e72722056d43f435b385f6cb91a87f50f1846a03ca688506`）。该验证不提供可跨时段复用的默认登录规则；未知回复仍拒绝。剩余MAC-EX登录规则需有跨时间的完整样本、字段约束及可独立核对的拒绝样本；普通MAC可选setup、category22非空响应及涨跌停行情边界仍待。

同一干净候选在 Windows/Rust 1.89 离线重跑三包归档，24条命令均exit 0，包括11种解包消费者模式。`stage145-archives-attempt01/packages.json` SHA256 `368aa763736b15a96dcfa6c06d9a61df1412ae4a7270519d5009a65176e93584`。protocol 与 runtime 归档散列不变，新SDK归档 SHA256 `b5f7d4e3a5d568b9065dbd10b2da358fd3c171cde00ce8ba09c930241e21b5e9`。这是本地归档和显式patch消费。

## Stage146：公开普通 MAC 主站的标准三步握手

在仓库列出的三个公开 MAC 主站分别使用标准Python连接和服务器信息查询。每个会话按序完整收到三条setup响应（帧头均16字节，响应体86、86、179字节），第一条业务帧的响应体为203字节，解析得到日期 `2026-11-18`。各帧头、UTC时点、原始帧及散列见 `stage146-mac-setup-attempt01/result.json`（SHA256 `ce6a1331b86d49ccd43eba4af2404eb2f52b1def6dd355e7ba4e81724c94c579`）。

基于 `45f658d` 的独立Rust consumer使用 `MacClient` 默认策略，在同三台线上主站完成连接、服务器信息查询、有效交易日期解析和关闭，三台均返回 `2026-11-18`，整个进程exit 0。见 `stage146-rust-mac-attempt01/result.json`（SHA256 `4bd129b734128050c3f0817a65ad03adc08985815b1edb0a3ffbe5d21ef03143`）。本轮每一步都有回复；未观察到省略、延迟或交错的可选setup响应，不能据这些标准会话启用可选策略。

## Stage147：修复后 Windows wheel 与 registry 复核

基于运行时代码 `45f658d6842765483420942667b37ab9866fda0c`（打包时有尚未提交的 Stage145–146 文档更新），离线执行 Windows `maturin build --release --locked`，exit 0。生成 `eltdx-3.3.5-cp310-abi3-win_amd64.whl`，SHA256 `a6dc247b031b27cff823b9fada04c29b3065c482d543b57561e673d3e5d0eb1d`。CPython 3.10.22 和 3.14.10 分别独立安装同一 wheel，通过 `pip check` 和非空公开 API 回环查询/关闭，两个消费命令均 exit 0。数据与命令见 `stage147-win-wheel-attempt01/result.json`（SHA256 `96b0bc2807c05a3dbeb24cc1284bda537c365b34c7a04d67e37861add69610b9`）。只验证改动后的 Windows 端点版本安装，与 Stage136 全解释器矩阵分开记录。

registry 查询 attempt01 因未提交文档被干净候选门槛拒绝，没有访问公开 registry。文档提交 `b405057470c7c58ea5b9962330639c2cd3927066` 后 attempt02 实际查询，2026-11-17 21:09:59–21:10:00 UTC 三个包名均404。记录 `stage147-registry-observation-attempt02/packages.json`（SHA256 `19999c91fa3f28219283f8cb8f137a35c62d4413a7d0cffaf08d94008c4a8bfd`）。同一干净候选的 GitHub 分支推送 dry-run 成功，未实际公开候选、未上传 crate。发布权限和发布后消费未验证。

## Stage148：标准 EX 实盘与当前候选回归

原候选 `290307115c8073bd648fdcc185542f514d7f31a9` 的独立 Rust EX consumer 在 `116.205.143.214:7727` 完成连接和市场查询，但商品总数 `0x23f0` 收到31字节，旧解析只接受23字节，退出1，关闭正常。Python 同一主站的标准会话返回52个市场和111218个商品；响应带 `TDX_DS\0` 标记，小端计数偏移仍为19。原始帧、解压数据及请求记录均保留；解压数据 SHA256 为 `25e4732a72894241fb43713abc87987c0a66ba5e7109e6e39cc17cda61baca16`。新增回归在旧解析上复现失败（exit 101），见 `stage148-ex-red-attempt01/`。

修复 `f2703c1fa52abf3bc683a12e60e07f4c06807489` 统一 EX 与 MAC-EX 的商品总数解码。原23字节布局仍可用；31字节布局必须带该标记，拒绝截断、超长、错误标记，不解释末尾8字节。该修复不改变 Python API。下列报告均位于 `artifacts/unified/`：

| 验证 | 结果与证据 |
| --- | --- |
| 实盘复验 | `stage148-ex-attempt02/result.json`（SHA256 `37225d4ed8186cdb2003029b904381c5a7377d1fca37d8ae65ec1abcbea00bf4`）。独立 Rust 1.89 consumer 仅启用 `ex`，同一主站一次正常会话查询得到52个市场、111218个商品，和 `stage148-ex-wire-attempt01` 的 Python 实测一致，关闭成功，exit 0。修复前失败见 `stage148-ex-attempt01`。 |
| Windows x64 和 Linux x64 | 同一干净提交以 Rust 1.89.0 运行 `ex_wire`、`ex_session`、`extended_catalogs`、`extended_loopback`、`mac_wire`、`mac_session`，两平台各113项通过、0失败。Windows `stage148-windows-clean-attempt01/result.json`（SHA256 `b39ef798838932b9f0e0c05aeb24a1a427e7a7091b6a786296a2504483759988`）；Linux WSL2 使用干净 Git 归档，`stage148-linux-candidate-attempt04/result.json`（SHA256 `8460123549321a25b0eb142e3455d597faa1e6258d4d7197a2dd8b373b048530`）。Linux attempts 01–02 未进入测试，attempt03 的112项绑定原候选 `2903071`。 |
| 独立 Rust 归档 consumer | `stage148-archives-attempt01/packages.json`（SHA256 `10d1f874e2b40d77e29471368c399f03d941de580a6e6e05228c55f98a8478cb`）。Windows/Rust 1.89 同一干净候选三包打包、解包检查及11种消费者场景，24条命令均 exit 0。`eltdx-0.1.0.crate` SHA256 `114022e2edc98e201bf352c0670cbd971ef12eb18b9f371b97a7254ac018e6fd`；下层包散列未变。消费使用本地目录源及解包 patch。 |
| Windows abi3 wheel | `stage148-win-wheel-attempt01/result.json`（SHA256 `6b8baecc2e0a324843dfd555b55f22102f4295f073b337170d94dc39ddbc8d01`）。从同一干净候选在 Rust 1.89 离线构建，wheel SHA256 `974e9ae5a45a988bee6f51fe964fdc5730041d7c280a14fff71d9066e5a1023e`。CPython 3.10.22 和 3.14.10 各自独立安装，`pip check`、公开 API 非空查询与关闭均通过。这个端点版本验证不替代 Stage136 的五版本完整矩阵或 Stage140 无编译工具镜像。 |
| 公开注册表 | `stage148-registry-observation-attempt01/packages.json`（SHA256 `33a924bc83cd74ecbe4d8b6ddc34153cf681ca881e665340f53983932ff23f9a`）。2026-11-17 21:20:30–31 UTC，三个名称仍为404。本机没有 Cargo 发布凭据，未发布；404不证明命名权或发布权限。 |

程序候选冻结在 `f2703c1`；后续文档提交只更新证据和接续说明。macOS 平台及归档任务沿候选分支 push 事件运行，`Publish` 可以对该分支手动运行 wheel/sdist 验证（包括 Linux 原生 ARM、macOS Intel/ARM），该触发方式不会上传 PyPI。仓库 Actions 已启用，无接入的自托管 runner；候选分支尚未公开。MAC-EX 可复用生产登录规则、MAC 可选 setup、category 22 非空数据和交易所实际限价仍缺相应生产证据。标准 EX 通过只覆盖本主站本次会话。

## Stage149：当前候选的 Linux x64 发行与工具链隔离

干净候选 `33d542d544579456b996f550fecdffdf87363bda` 包含 Stage148 的程序修复，工具链隔离复验使用 Git 源归档（SHA256 `7a36d706b1347a442fe78d24b96166b5d338f52c02114ab159e4e72a6fd4e348`）。三次运行使用固定 OCI 镜像展开的文件系统，WSL2 的独立 mount/PID/IPC/UTS/network 命名空间，隔离网络只启用 loopback；不挂载宿主的工具或源码目录。Rust 消费阶段只导入离线 Cargo registry 的索引和压缩依赖包。记录位于 `artifacts/unified/`：

| 验证 | 结果与证据 |
| --- | --- |
| 无 Python 的 Rust 消费 | `stage149-tools/rust-attempt01.json`（SHA256 `5c89473e613a2ecc0ad7d652aeca22f4ffcd70121c826fcbaf0283c1f2b5a4cb`）。复用 Stage140 的 Rust 1.89 OCI 镜像，检查文件系统和 PATH 不存在 Python/pip/maturin；12次独立消费者运行成功，最小和 full 生产依赖无 Python 绑定。四个扩展模块在 feature 关闭时均确认 E0432、开启时编译成功。内外层均 exit 0；`stage149-isolated-rust-attempt01/consumer.log` SHA256 `0f6cfe27d4f338f5961a4b65a57c09fd577e9fd82c7a6e00357c1dc447542bb2`。 |
| sdist 和 Linux x64 发布 wheel | `stage149-sdist-attempt01/result.json`（SHA256 `c767cd3ea0064962dba4bcf0a640534dea368076f7015f18263bd2e0c2d8d7b9`）。sdist SHA256 `58977a2ac01f0a1287db88ce9844e7a3787a8269f42850633895a43caf64a058`，归档检查含1438个文件、261份镜像一致的文档。`stage149-tools/manylinux-attempt01.json`（SHA256 `79a9225f8eb01edf0515757a86ea04197a4af8d126ea72a5081e17953da5ebc2`）记录在 Stage142 固定的 manylinux2014 镜像中用 Rust 1.89/maturin 1.15，从该 sdist 离线重建 cp310-abi3 wheel，exit 0。wheel SHA256 `9af2aa792efa8bce55758e51131673de5d2eafbd842018cf8f5d8a4674733632`。 |
| 无编译工具的 Python 消费 | `stage149-isolated-python-attempt01/installed-wheel.json`（SHA256 `3b49692dc7502a45844718fea946e7367d7e3d39ba34dd6ccfb980ccf617adcc`）。Stage140 的 CPython 3.12.16 slim 镜像中确认没有 Rust/C 编译工具、Cargo 与 maturin；同一 wheel 的无索引二进制安装、`pip check`、非空公开 API 回环查询与关闭均 exit 0，内置扩展 SHA256 `312064aebd194c055dd5a7fae0a8f1b0ec5bd7a9c38786402b89abaef94d4b5b`。 |

本轮补齐带 Stage148 修复的候选在 Linux x64 的工具链隔离证据，不表示物理主机隔离，也不覆盖 macOS、原生 ARM、公开 registry 或生产字段语义。公开候选分支仍不存在，本机发布凭据仍未配置；生产缺口沿用 Stage148。

## Stage150：历史涨停价的独立交叉核验

源码 `7c55cd37f9d1e21998cba03b811ca2ebfa0ae360`。`artifacts/unified/stage150-prices-attempt01/sources.json`（SHA256 `76c50bdb533c5528c945b15768c22273c6793f0bcf63cbf0aad76f3554da98c7`）记录公开监管通报、交易所上市公告和规则、接口规范及独立未复权日线的原文、时间、HTTP 状态与散列。使用 `stage150-tools/verify.py` 核对全部下载的散列、原文与日线，运行 exit 0；`verified.json` SHA256 `a301407744f4bcdc260d04612ace9e5f640a1aa5a24365f73be8ef3691ef8e48`。

宏德股份 `sz301163` 上市于 2022-04-19。三个交易日（04-29、05-05、05-09）的前收盘分别为 41.95、50.34、57.10 元；以历史规则的 20% 和最小价位四舍五入复算，与证监会明确记载的当日涨停价 50.34、60.41、68.52 元逐笔一致。复核了深交所历史规则的前五交易日豁免和最小价位条款。北交所规范查实上下限及无限制标记；上交所所查规范段落的订单价格字段属于指定交易业务。具体来源和口径见[决策记录](decision-register.md)。这三笔是单侧历史实证，仍缺同日交易所现货静态文件的实际跌停价、参考价以及其他市场与特殊证券状态，不新增生产规则或修改 Python 兼容行为。

## Stage151：MAC-EX 实盘帧回放

在干净候选 `28fdfc46ded04b2b9d250d6360c29d529fe42cdc` 上用 Windows x64/Rust 1.89 离线构建独立消费者，只启用 `mac` feature。构建命令、返回码和二进制散列见 `artifacts/unified/stage151-mac-ex-replay-attempt01/build.json`（SHA256 `b36b70eac5914973cdce6acdd93a632b3eecefc1f0dd7acba150deacf5c74dfc`）。`replay.py` 校验 Stage145 两台主站、两个时点、每台各两次会话原始帧及解压数据的 SHA256，然后只通过 `127.0.0.1` 回放原始响应。

10 个场景全部通过。8 个完整匹配场景逐一校验登录请求和商品总数请求，均从真实响应读得 111651 并关闭连接。另有 2 个双向交叉场景把另一个时点的成功回复配置为唯一已知模式；两个真实回复只在解压数据的零基偏移 57、60 不同。客户端均将回复判为未知、未发送业务请求并关闭连接。逐场景命令和结果见同目录下 `replay.json`（SHA256 `ee780a18190fbde0e90ae4790091c666cb8ee780c198313269f21319afee6765`）。

这两次未知回复来自成功会话，仅验证客户端匹配失败时的行为。仍需服务方拒绝样本和更长时段的独立成功样本来约束可复用规则；不把任何字节从匹配条件中排除，也不将本地回放记作本轮新实盘连接。公开候选分支和 Cargo 发布凭据仍未配置。

## Stage152：Linux 归档消费与跨平台产物比对

候选 `6e0a65f9e8f414c952839c9362398e726798e9ea` 从本地 Git bundle 检出至 WSL2 Linux 文件系统，验证 SHA、tree `476d4af889f278b06e260564a016cd578892e64a` 和干净状态。attempt01 的 clone 未能从仅包含候选分支的 bundle 推断默认 HEAD，未执行打包；保留其失败日志。attempt02 显式以 SHA 检出，使用 Linux x64、Rust 1.89、Python 3.12 离线验证三包；24 条命令均 exit 0，包括 11 种独立解包消费者场景。报告 `artifacts/unified/stage152-linux-archives-attempt02/packages.json`（SHA256 `f8a23bbca3def7f03334a4f135c7883cc74ae948cc105c965ae2bc5b06e1fb14`）；三份归档、外层命令及原始日志在同目录。此轮仍是本地目录源和解包 patch 消费。

与 Stage148 Windows 归档比对：三包文件清单一致，`src/` 内容逐字节一致；两份 `Cargo.toml.orig` 和三份 `LICENSE` 只有 LF/CRLF 差异。解析两端归档内的锁文件后确认，runtime 和 SDK 唯一的结构差异是各自下层依赖的 checksum，且与各平台实际归档一致。`archive-comparison.json` SHA256 `bdd407dae1800d2721efcd15409b9cbc8c9ecebf4d8eddf767a86810e624e45b`；`lock-comparison.json` SHA256 `e3b7f7ab9f4bd967a9351f34210cecaa40ec660306c2e711e3f675071c37d386`。发布及身份校验须使用相同换行设置的干净检出，以公开 registry 实际 checksum 为准。

另核对 Stage150 保存的上交所接口规范 §2.8–2.9，定位开市前经 MDGW、ztDisk 分发的现货产品基础信息文件和第二批价格更新。具体所需记录见[决策记录](decision-register.md)；本轮未取得交易所当日文件。

## Stage153：MAC-EX 跨小时成功样本

在干净检查点 `051c11f10e8516b24319e19b86e4a123236dbbdc` 上，用 Stage148 的 Windows wheel（SHA256 `974e9ae5a45a988bee6f51fe964fdc5730041d7c280a14fff71d9066e5a1023e`）对两台已知公开主站各建立一次正常会话。2026-11-17 22:04 UTC，两次登录、商品总数查询及关闭均成功，均返回 110651。`artifacts/unified/stage153-mac-ex-hour-apart-attempt01/result.json` SHA256 `5f858e8dfd440a15569f857d2455849f82d1f4c575156ae325f38f14b254f417`；同目录保留原始帧、解压数据、命令和日志。

离线校验逐主站与 Stage145 首批样本对照，两轮相隔约 4160 秒。登录帧头和解压长度 299 均未变；零基偏移 57、58、60 是仅有的载荷差异。将偏移 53–60 按小端年份、月、日、分、时、固定零字节、秒解读为 UTC+8 时间时，与各次采集起点误差均小于 5 秒。`verified.json` SHA256 `00e14d2199e6c3dfa1ca5010461d344cfa3eee51407c49f579e7430a1a775df1`。这为跨小时成功响应中的候选时钟字段提供依据；未跨日、未覆盖其他网络条件，无独立服务端拒绝样本，仍不能启用默认生产登录规则。Rust 与 Python 产品代码未改。

## Stage154：Linux x64 wheel 的五版本独立消费

使用 Stage149 在 `33d542d544579456b996f550fecdffdf87363bda` 构建的同一份 manylinux2014 x64 `cp310-abi3` wheel，在干净检查点 `5373824aa3d7b717427001ccdcc9f9b27e806b6a` 执行消费验证。两提交之间的产品代码、Cargo.lock 和消费者脚本一致。CPython 3.10.22、3.11.18、3.12.16、3.13.18、3.14.10 各自以独立虚拟环境执行只接受二进制的无索引安装、`pip check`、非空公开 API 回环查询和关闭，15 条命令和外层脚本均 exit 0。五次都核对 wheel SHA256 `9af2aa792efa8bce55758e51131673de5d2eafbd842018cf8f5d8a4674733632` 和内置扩展 SHA256 `312064aebd194c055dd5a7fae0a8f1b0ec5bd7a9c38786402b89abaef94d4b5b`。

命令、逐版本报告和原始日志位于 `artifacts/unified/stage154-linux-python-matrix-attempt01/`；`result.json` SHA256 `89f4abed6b7b08a0f225f5e2415c9ab02a9eb18540a2dbe4029a19558d18f4e8`。环境为 WSL2 manylinux2014 x64，独立命名空间只开启回环，限制了消费者 PATH；另由 Stage149 的无编译工具镜像验证无需安装编译工具。此轮未运行完整 Python 回归套件或 MCP 扩展，不覆盖 macOS、原生 Linux ARM 或生产行情。

## Stage155–158：公开候选、原生 ARM 与 macOS 复验

- **Stage155**：从 `103b19a6efff471a93bea2dbdbb9c160c3e20d61` 生成公开候选 `4b31a562150970b351cf385e2acbbfb8a47aabad`。相同产品、测试和工作流文件，未包含本地 `.superpowers` 记录或 `artifacts`。push 触发 [macOS Rust 与归档验证](https://github.com/electkismet/eltdx/actions/runs/44187902677)，同 SHA 手动分发 [wheel/sdist 验证](https://github.com/electkismet/eltdx/actions/runs/44187905757)。没有合并 `main`、创建标签、发布 PyPI 或 GitHub Release。
- **Stage156**：在固定为 `core.autocrlf=false` 的干净公开候选检出上，2026-11-17 22:14:41–43 UTC 三个 crates.io 名称均返回 404；`cargo +1.89.0 publish -p eltdx-protocol --dry-run --locked` 验证归档编译，退出 0，按 dry-run 模式取消实际上传。`artifacts/unified/stage156-registry-preflight-attempt01/result.json` SHA256 `643723382c21bd6c7b6d33e4d6036af7f3fd121d79d4d5756e102c1bc25a3263`。未拿到 crates.io 发布凭据，也未证实包名注册权。
- **Stage157**：在 GitHub `ubuntu-24.04-arm` 原生 ARM64 和 Linux x64 上，分别构建 manylinux2014 `cp310-abi3`，CPython 3.10.22 与 3.14.10 各自通过无编译工具镜像中的独立二进制安装、`pip check` 与公开 API 非空查询及关闭，共 12 条命令 exit 0。下载的 ARM64 wheel SHA256 `758fe7703240852b7d30a1ed1928f0a83af3b16c2f2eec15a53788d4c5eb5c50`，报告和命令日志摘要见 `artifacts/unified/stage157-actions-evidence-attempt01/verified-partial.json`（SHA256 `78b41a2331be2d288cc4bbfb051c670d7e60a5b080ac14b6793f46b948ccdf6b`）。同 SHA macOS 15.8.2 ARM64 上 Rust 1.89.0 与 stable 1.100.0 均在 `f10_http` 的取消/超时/关闭测试中因 fixture 收到 TCP `ConnectionReset`、只接受 EOF 而退出 101。两份原始矩阵和日志保留在同批证据目录。
- **Stage158**：`24fa65d` 仅修正上述测试的连接释放断言，继续核对业务退回的 Cancelled/Timeout/Closed 类型，并保留数据或超时视为失败的行为。Windows Rust 1.89 上 `f10_http` 27 项通过，fmt 和 diff 检查通过。修正的公开候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 只新增此测试和工作流触发范围变更；[macOS Rust 与归档复验](https://github.com/electkismet/eltdx/actions/runs/44188994800)和[同 SHA wheel/sdist 验证](https://github.com/electkismet/eltdx/actions/runs/44189071921)已启动。源码包包含该测试文件，故同候选验证须等第二次结果；本记录暂不判 macOS 或全平台发布通过。

## Stage159–160：macOS Rust 和最终候选发布预检

`6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 在 [macOS Rust 与归档复验](https://github.com/electkismet/eltdx/actions/runs/44188994800)的三个任务全部通过。macOS 15.8.2 ARM64 上 Rust 1.89.0 与 stable 1.100.0 各 31 条命令退出 0；首轮曾失败的 F10 用例两边均通过。归档任务的三包、24 条命令及 11 种独立解包消费均通过，依然使用目录源和显式 patch。下载的归档、安装报告与日志经过核对，摘要 `artifacts/unified/stage159-actions-confirmation-attempt01/verified-linux-and-rust.json` SHA256 `50ee43d6b1751d8e3386fb1b284013b7a59ecc18e45a8ddb76f53d7fc7dfb5d0`，包含同候选原生 Linux x64/ARM64 的 CPython 3.10/3.14 无编译工具镜像安装结果。前一候选 `4b31a56` 的 [wheel/sdist 工作流](https://github.com/electkismet/eltdx/actions/runs/44187905757)已通过全部 10 组独立安装、五份 wheel 和一份 sdist 核验；`stage157-actions-evidence-attempt01/release-dist/artifacts.json` SHA256 `03e79ae8a835f8b87d096d3053a432ceb17ff0e9055411224277be5d5f4f804c`。这是前一 SHA 的完整打包报告，不能当作修正候选的工作流结论。

最终候选的干净发布检出位于 `artifacts/unified/stage158-macos-retest-attempt01/registry-source`（`core.autocrlf=false`）。2026-11-17 22:34:47–48 UTC 三个包名仍均返回 404；`cargo +1.89.0 publish -p eltdx-protocol --dry-run --locked` 再次退出 0。`stage160-registry-preflight-attempt01/result.json` SHA256 `ddd40cea6de59d8897b08753e0ff3a05cbf86b313e725ae79d7c9808fcc849cc`。没有本机发布凭据，尚未上传 crate 或运行正式 registry consumer。

## Stage161–163：限价取证渠道、产物上传重试与 F10 实盘

- **Stage161**：公开的 [LDDS 接入测试方案](https://www.ciis.com.hk/hongkong/tc/uploadfiles/202303/29/2023032914245965374292.pdf) 第 2 页确认参与单位须接收、加载 `cpxx0201`、`cpxx0202`，第 6 页明确测试数据不得外发。保存的 PDF SHA256 `f64c5fdccb0eb618a33d21ddba0e589f87d459c2edc234bb5f772ea5482740a1`。它只确认取证渠道；验收仍需获得有授权的实际交易日记录，不以测试数据替代。
- **Stage162**：[最终候选的 wheel/sdist 工作流](https://github.com/electkismet/eltdx/actions/runs/44189071921)首轮的 macOS Intel wheel 构建及 CPython 3.10/3.14 冒烟均成功，随后产物服务报 `Failed to CreateArtifact: Unable to make request: ENOTFOUND`。原 job `134413314117` 的日志 SHA256 `433866ba5c9007c6277c4fe063ddfc9d9ca57dac550d8a82cec0d163b5c9376e` 保存在 `stage162-macos-upload-retry-attempt01/`。运行中单 job 重试被 GitHub 拒绝；首轮结束后 `gh run rerun 44189071921 --failed` exit 0。重跑绑定原 SHA，原始任务状态和提交命令保存在 `stage162-macos-upload-retry-attempt02/`；待重新生成的 wheel、安装报告和聚合产物核对通过后才关闭本项。
- **Stage163**：从 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的干净发布检出构建仅启用 `f10` 的独立 Rust consumer，使用 1.89，依赖解析与构建离线。向正常 `static.tdx.com.cn:7615` 入口发起一次 `CWServ.tdxf10_gg_sj` 五日历史资金流查询，上海 `600000` 返回 5 条记录，业务状态成功，日期为 2026-11-17/16/13/12/11，每条带匹配的证券代码和非空主力净额，关闭成功，exit 0。命令、独立 lock、源码与结果保存在 `stage163-f10-production-attempt01/`；`result.json` SHA256 `e92f86f000ed66764f460cdbd4299814bac30ac440aa1f2a70c9440e0323cd68`。只验证该次稳定 F10 入口，未调用 category 22，也不证明所有 F10 入口、交易所实际限价或字段的独立数据一致性。

## Stage164：两家行情源的同日参考与双侧限价

`c291bda` 干净检查点从东方财富和腾讯行情取得五份 HTTP 200 原始响应，覆盖 2026-11-17（UTC+8）三个市场的普通交易样本。`artifacts/unified/stage164-published-quotes-attempt01/verify.ps1` 校验响应散列、代码、名称、交易日、成交价、参考价及上下限，再按既有交易所规则与公告以十进制复算；执行 exit 0。`verified.json` SHA256 `4a31def4135931038521367b85d6e08920e45e83682f952a6bb4d847867a5c86`。

| 证券 | 限幅 | 参考价（元） | 上限（元） | 下限（元） |
| --- | --- | --- | --- | --- |
| 沪市主板 `sh600000` | 10% | 10.78 | 11.86 | 9.70 |
| 创业板 `sz301716` | 20% | 303.00 | 363.60 | 242.40 |
| 北交所 `bj920117` | 30% | 20.68 | 26.88 | 14.48 |

两家供应商的同日快照相互印证，但可能共享交易所上游；这些样本不替代交易所分发的原始文件，也未覆盖无涨跌幅、除权参考及其他特殊交易状态。运行时代码及 `UnknownRule` 行为未变。

## Stage165：上市首日与除息日的独立核验

对干净检查点 `c8c9de5cf5cc3d71c639936fe587b6e05780e071`，首轮取数窗口止于 10 月 31 日，未覆盖实际除息日；保留 `artifacts/unified/stage165-special-prices-attempt01/` 原响应，第二轮延至 11 月 3 日。`stage165-special-prices-attempt02/verify.py` 校验两个目录的 9 份原始响应、交易所网站公告及两个行情源 11 条未复权日线的 OHLC，exit 0。`verified.json` SHA256 `0c43e9de1dfc34f838509295ab07ac97b1f021d0000a7fa081d7fb39dc3a764f`。

- 鸿富诚 `sz301716`：深交所披露确认 2026-09-29 上市、发行价 76.86 元和上市后前五个交易日不设涨跌幅。东方财富和腾讯这一天的收盘价均为 578.88 元，与普通创业板 20% 限幅不适用一致。未取得交易所静态文件中的无涨跌幅标记。
- 广钢气体 `sh688548`：上交所披露确认 2026-11-02 除息和每股 0.078 元现金红利，腾讯除息事件字段与公告一致。两家未复权日线的上一交易日收盘价均为 23.08 元。按公告的差异化分红公式得除息参考价 23.00 元，以 20% 复算上下限 27.60/18.40 元。东方财富未复权日线涨跌额仍以 23.08 元为基准；不能据此字段判定除息日参考价。复算值尚未取得当日交易所文件对证，不修改 SDK 的 `UnknownRule` 行为。

## Stage166：同一候选五平台发行产物验证完成

[GitHub Actions 44189071921 attempt 2](https://github.com/electkismet/eltdx/actions/runs/44189071921) 在 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 成功结束。最后一组 macOS ARM64 / Python 3.14 安装通过后，五个 wheel 与一个 sdist 聚合成功，分支候选的 release metadata 验证也成功。此运行未上传 PyPI 或创建 GitHub Release。

从 Actions 下载 `installed-*`、`release-dist` 和 `release-verification`。`artifacts/unified/stage159-actions-confirmation-attempt01/verify.ps1` 全量模式核对十组安装、30 条命令日志、每个平台的 wheel/native 散列、非空公开 API 结果、定位不到编译工具，以及 macOS 两套 Rust 与归档日志。`verified-platforms.json` SHA256 `4a9647dfba9aa43ce53733ea43ea01a66c506c0a07574f90eb1d3162da7b4431`。两个原生 Linux 架构运行于无编译工具镜像；Windows、macOS 是独立虚拟环境和受限 PATH。

同目录 `verify-aggregate.py` 核对运行 SHA/attempt、六份实际文件与 `SHA256SUMS`、十份消费报告的 wheel 身份，以及两个 CI 清单逐字节一致；独立生成的 JSON 清单经解析完全一致，文件散列只因 LF/CRLF 不同。`verified-aggregate.json` SHA256 `1b11f63726120a90d436c3b5acd63c53f355b56b2c7c56822e1bdf87d484500d`，聚合清单 SHA256 `eb33e7efe703426c496338c7cb6e58ef17b55ac0b2bcf1b197bd3d4bb5768d32`，`SHA256SUMS` SHA256 `e3432bd0806f4aa91f157534672110219d125c25c749aa594e439e1ad5ec3340`。正式 crates.io 发布及其无 patch 消费证据仍待可用发布凭据。

## Stage167：冻结候选的 Linux stable 行为与严格检查

从 Git 归档核对候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 后，解包至 Ubuntu 22.04 WSL2 x64 本地文件系统，在 Rust/Cargo 1.100.0 运行 locked、offline 的 SDK full、runtime 和 protocol 合并测试。65 个测试目标的汇总为 1113 passed、0 failed、10 ignored；ignored 负载不计为本轮通过。三个 crate 的 full all-targets Clippy（`-D warnings`）和 `cargo fmt --all -- --check` 均 exit 0。

首轮因 Windows 路径的反斜杠被 WSL shell 解释，未运行 Cargo（exit 127）。保留 `artifacts/unified/stage167-linux-stable-attempt01/`，第二轮确认 WSL 路径可读后成功。`stage167-linux-stable-attempt02/result.json`（SHA256 `a2c8e8f6289d353cd3dae4fadfc49780b4f363987848b3215f8e51518dc2514f`）记录命令、时间、退出码和原始日志散列。Windows 生成的源归档 SHA256 `6e367ce8d957b650a6c4ecfa78ac609ce9b807ff398e1724364880ff3fa00ce0`，其中 Cargo.lock 因 CRLF 与发布检出的散列不同；转换为 LF 后一致（SHA256 `214eecd8f24fd6c3a2bafc519087e608e0cb2df4fa9c409db33bfba19c475143`）。本轮补齐同候选 Linux stable 范围，不重跑平台矩阵或压力性能，也不替代公开 registry 或生产证据。

## Stage168：HQ `0x0ffc` 非空生产原始帧

2026-11-17 23:26 UTC，从固定换行的干净候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 用 Rust 1.89 和独立锁文件运行最小 feature 的消费者。经仓库列出的一个专用主站正常调用 `money_flow().daily`，证券 `sh600000`，保留 wire 与解压后 payload，正常关闭，exit 0。响应含 40 字节证券头及 5 条各 88 字节的记录，分别为 2026-11-17、16、13、12、11。

`artifacts/unified/stage168-hq-money-flow-attempt01/verify.py` 独立核对日志散列与退出码，解压 483 字节响应帧得到同一份 480 字节 payload，核对帧类型 `0x0ffc`、证券身份、各条日期、金额浮点位模式和全部 16 个分档，均与 SDK 结果一致。`verified.json` SHA256 `46bbdc7e1cbc5cd1fca6833da1edbaf0c3bfac06675406ff8afea157c42a1879`。wire SHA256 `ba2b983c6c0986155d733204cb79b8d09636cf1ad677fddd27083ca921812446`，payload SHA256 `7651e31c65a34de0434948532f9d008394ab19515e8ecf8636461cfd436ea4c7`。

补齐冻结 fixture 库存中 `money_flow/0x0FFC/nonempty-wire-capture` 的外部验收证据，不修改其冻结清单或发布候选。结果只覆盖该主站和该证券的本次查询，不确认金额单位，SDK 仍返回 `Unknown`；实验 `0x052d` category 22 的非空证据继续缺失，Stage163 的 F10 历史资金流也单列。

## Stage169：同一候选的无 Python Rust 消费和发布名称复查

2026-11-17 23:35–39 UTC，在固定换行的干净检出 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 生成 Git 归档，SHA256 `387dae5b396a4713b0aaa0f20ef1a66a5d121a6a40f1b9e0878ef466b28ea907`。复用固定 OCI `rust@sha256:294917190b5a3fed18d3303213943f40ec9b644b3cd6e5cdc8cd029334a770b3`，检查镜像文件和 PATH 不含 Python、pip、maturin；WSL2 独立命名空间仅有 loopback，未挂载宿主工具或源码目录。使用 Rust 1.89，以离线索引和压缩依赖包在镜像内从独立 Cargo workspace 编译。

12 次消费者运行全部通过，覆盖最小、默认和 full，包括非空 HQ/F10/EX/MAC/MAC-EX 回环及离线文件；最小和 full 的 normal/build 依赖树均不含 Python 绑定。`offline`、`f10`、`ex`、`mac` 禁用时均命中 E0432，逐一启用后编译成功。根 Cargo.lock 与发布检出字节一致。内外两层均 exit 0，证据为 `artifacts/unified/stage169-isolated-rust-attempt01/` 和 `stage169-isolated-rust-tools-attempt01/`。首轮复核表达式漏计 `f10`，保留失败日志；在同一份运行原始日志上修正并复核通过，`verified.json` SHA256 `3ab8e3932e720bd01e0b106a78f02c032b1c15f3ae2c84a0616eb96ac6882c84`。此项验证的是 Rust 源码独立消费；公开 registry 消费仍须另行验证。

在同一干净检出读 crates.io，2026-11-17 23:35:01–02 UTC 三个名称仍均返回 HTTP 404。查询原响应逐份核对哈希，`artifacts/unified/stage169-registry-observation-attempt01/packages.json` SHA256 `dd018166ef956be1e978d02744364380210a5cdb3300299ec8100e4a0e0e974d`。本机无发布凭据，未执行上传，404 不证明账号有命名或发布权限。

## Stage170：category 22 生产空响应与日线对照

通过 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的 CI Windows wheel 安装现有协议编解码器，校验 wheel/native 散列。在一个普通主站和一个资金流专用主站各开一次标准 7709 会话，以同一连接查询 `sh600000`：`0x052d` category 4 与 category 22 均请求 start 0、count 5。两台的普通日线均返回 5 条、96 字节 payload；category 22 均返回 2 字节 `0000`，连接关闭。两台的对应响应帧逐字节相同，不能据此推定其后台数据源相互独立。

`artifacts/unified/stage170-category22-attempt01/` 保留握手、两个查询的请求、响应帧和解压后载荷，以及实际命令、时间和退出码。`verify.py` 逐份复算散列，独立验证帧长度、消息 ID、命令、证券身份、查询类别和记录计数，exit 0；`verified.json` SHA256 `87dfeafa3858c876ba18480f885a19ce0ef774014eb59e8cf58618f792eb1ca7`。这补齐公开主站空响应的原始证据，非空布局和业务字段仍未验收，稳定历史资金流继续使用 F10。

## Stage171：最终候选兼容差异与交易所数据渠道

对比 Windows Python 全矩阵候选 `e2b8819c4729de28f0472ecbe743b0c2e100872f` 与冻结候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e`。产品源码、依赖清单和锁文件的唯一变化在独立 Rust 的 `decode_instrument_count`，新增对已观察到的 31 字节 `TDX_DS` 变体的支持。Python 的 `get_instrument_count()` 和无市场参数的 `goods_count()` 经既有 PyO3 入口读取同一偏移，调用路径和解析文件的 Git blob 相同，不经过此次改动。冻结候选的 Linux stable、macOS 1.89 和 macOS stable 原始日志均包含 EX 和 MAC-EX 两条回归通过。证据 `artifacts/unified/stage171-compatibility-delta-attempt01/verified.json` SHA256 `e0cf4facde8bf6536750fb759d906066ebe3e1c89162ca285bec6028b2772f0f`。未重跑 Stage136 全矩阵，Stage166 最终候选的五平台消费结果独立记录。

上证所信息网络有限公司的[行情历史数据产品](https://www.sseinfo.com/services/assortment/historical/)列出证券基本信息文件，并提供[业务申请](https://bsp.sseinfo.com/business/?id=1703682586115227650)；2.0.0 说明书只列出若干行情字段，未确认基本信息产品提供 `cpxx0201`、`cpxx0202` 或同等字段。申请前应确认能否获得指定交易日的有效参考价、上下限和限制类型，以及是否允许留存验收证据。保留网页与说明书原件于 `artifacts/unified/stage171-sse-history-channel-attempt01/`；`sources.json` SHA256 `c4bbad13c82e6ee426b3dcc5ce565cc761b30a5e899bc27e4ebb46da629a76fe`。本次未申请或取得生产文件。MAC-EX 上两轮时钟样本均属 UTC+8 的 2026-11-18；应在服务端日期变更后再采第三轮。本机仍无 crates.io 凭据，未上传。

## Stage172：冻结候选测试追溯与生产网络限制 { #stage172-local-evidence-and-network }

使用 Stage167 已保留的 `full.log` 核实 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 和原运行退出码、日志 SHA256，然后按 R03–R10 提取各目标的外层测试汇总与具名结果。去重后 40 个测试目标、411 条通过、0 条忽略。`artifacts/unified/stage172-target-audit-attempt02/verified.json`（SHA256 `ba2378f1607923c6b85d2ac3afb488aac740068bbaf02e669ac37208b81295ab`）保留对应关系和节点。首轮提取遇到 F10 子进程输出与父测试交错，未找到 `f10_http`；第二轮按目标边界和外层汇总核对。此项读取既有 Linux stable / `eltdx/full` 日志，未重跑矩阵，也不推定每一种单独 feature 命令或生产协议已验证。

2026-11-18 00:01 UTC，Linux 云端 Box 对既有两台 MAC-EX 主站各尝试一次标准连接，两次均立即返回 `Errno 101`（网络不可达），未发送登录请求、未接收协议帧。`artifacts/unified/stage172-cloud-mac-ex-attempt01/capture.json` 原件 SHA256 `0202771d75659a60a2dde87a412e0ed36601bbac0bf9e022227add12c8084e8f`，已与云端逐字节核对。这次结果不计作登录拒绝或跨网成功样本。后续使用可直连主站的国内网络，在 UTC+8 服务端日期换日后补采一次；独立线路样本也要求实际可直连。

## Stage173：迁移目录的实际用例与样本来源 { #stage173-migration-evidence }

R02 的迁移目录和样本库存自 Python 五版本矩阵候选至冻结发布候选无变化。读取 Stage136 CPython 3.12.6 的 local、loopback、golden 三份原始 JUnit（Python 候选 `e2b8819c4729de28f0472ecbe743b0c2e100872f`），以及 Stage167 Linux stable 的 full 原始日志（Rust 候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e`），校验各原件散列、Python 实际计数和 Rust 退出码。把迁移清单 124 条目录记录、8 组补充映射的具名测试引用逐个对到实际通过记录：去重后 Python 341 个、Rust 68 个，无未匹配的具名引用；Python 参数化的已执行实例另有明细。只列文件或源码的映射不在此计数中。

核对 fixture 库存的实际文件散列和来源：37 份旧黄金样本均是 Python 回归基线，历史输出可检查回归，不能证明协议字段正确。7 份补充样本中，`COMP-052` 与 `COMP-056` 的预期值来自独立协议推算，其余为冻结 Python 合同或协议回归输入。当前两个语言入口共用算法的比对只证明该用例覆盖的行为一致，无独立预期的字段不能由此确认。

`artifacts/unified/stage173-r02-audit-attempt01/` 保存 `audit.py`、`run.log` 与逐行 `verified.json`（SHA256 `50fbf17e7f3b93e044e47a3bb1a0ed2cc95eacb9ab8bf2a8b41ff8d2dbc02c30`）。本次未改变迁移清单、Python 公开行为或发布候选，也未重跑原矩阵。正式注册表和待补的国内生产样本均不受本次用例核对影响。

## Stage174：冻结候选的定向 feature 测试 { #stage174-targeted-features }

在 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的干净发布检出，以 Windows x64/MSVC、Rust 1.89 执行六条 `--locked --offline` 测试命令。每条仅启用计划指定的功能，覆盖 Stage172 的 full 日志无法独立证明的功能组合。六条均退出 0，13 个测试目标合计 201 条通过、0 条失败、0 条忽略。

| 计划 | 功能组合 | 测试目标 | 通过 |
| --- | --- | --- | ---: |
| T18 | 无可选功能 | `hq_helpers` | 52 |
| T21–T22 | `offline` | `offline_bars`、`offline_blocks`、`offline_industry`、`gbbq`、`financial` | 55 |
| T23 | `f10,offline` | `helpers` | 11 |
| T24 | `ex` | `ex_wire`、`ex_session` | 40 |
| T25–T26 | `mac`（依赖 `ex`） | `mac_wire`、`mac_routing`、`extended_services` | 29 |
| T26 | `ex,mac` | `extended_loopback` | 14 |

命令、环境、候选 SHA、锁文件散列和原始日志保存在 `artifacts/unified/stage174-windows-feature-tests-attempt01/`。`result.json` SHA256 `daa20be60deaa9022743a13dea8adc058d30c69c18358d3c6d8d181c5637fe59`。六份日志散列及汇总均已复核。发布检出测试前后干净；本次未重跑平台矩阵，且未进行实盘连接或注册表发布。

## Stage175：最终候选源码包的离线重建与消费 { #stage175-final-sdist }

直接取 Stage166 汇总的 `eltdx-3.3.5.tar.gz`，核对 SHA256 `6532d70b286b87e083213863fa6cc95a343d7cdb01a565d153a685477d12d862`，绑定冻结候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e`。Windows x64 上使用 CPython 3.12.6、Rust 1.89.0、maturin 1.15.0，以本机已有的构建后端和缓存依赖执行 `pip wheel --no-deps --no-index --no-cache-dir --no-build-isolation`；Cargo 禁用联网，maturin 从源码包读取 locked 构建设置。实际从 pip 的解包目录编译通过，生成 `eltdx-3.3.5-cp310-abi3-win_amd64.whl`，SHA256 `650e3fbf1e32b824df2d07c4f570c3f3f9c55194c9e82694dcfe5d495c09dded`。该 wheel 是单独重建的验证产物。

重建 wheel 在候选检出外的新虚拟环境中通过无索引二进制安装、`pip check`、公开 API 非空回环查询和关闭。消费环境使用受限 PATH；原生扩展的安装字节与重建 wheel 一致，SHA256 `f4bcdd47fc526270f739af608f270f4f1ae5a3b0bbc0319ae9cdab299469ca00`。过程、命令、原始日志和消费报告见 `artifacts/unified/stage175-final-sdist-attempt01/`，`result.json` SHA256 `7c5d1a6e6300cd2773730fffadb17b5966dedb19d67b1f58cf19cb4811470de5`。这是最终候选的源码包实际构建证据；不重复 Stage166 的五平台 wheel 安装审计。

2026-11-18 04:27 UTC，在同一冻结检出复查 crates.io 三个名称，均 HTTP 404。`artifacts/unified/stage175-registry-observation-attempt01/packages.json` SHA256 `40b7060a4249c0240d59fd847c5ad7fc0a87466a4b8f1cd92acffedf284a28e1`；未取得本机发布凭据，未上传。

## Stage176：交易所原始限价记录的取数清单 { #stage176-exchange-records }

2026-11-18，从交易所官方网站取得四份接口规范，核对 HTTP 状态、PDF 原件 SHA256 和有关字段的页码。以下清单可用于向获准的数据源索取 Stage164–165 同证券、同交易日的原始记录。

| 市场与样本（交易日 UTC+8） | 原始材料及核对字段 |
| --- | --- |
| 上交所：`600000` 2026-11-17，`688548` 2026-11-02 除息 | [IS124 3.70](https://www.sse.com.cn/services/tradingtech/data/c/10832592/files/98a374cfa623415181710783a1718c28.pdf) §2.8–2.9：同一交易日的 `cpxx0201MMDD.txt`、`cpxx0202MMDD.txt`，以及适用批次和记录更新时间。第二批可能更新第一批的价格。核对 20 前收盘价（除权除息时为调整后价）、21 价格档位、22 限制类型、23 上限、24 下限。按 22 的取值解释 23–24，不能直接把数值当作有效限价。 |
| 深交所：`301716` 2026-11-17 和 2026-09-29 上市首日 | [数据文件交换规范 1.43](https://www.szse.cn/marketServices/technicalservice/interface/P020260918541117849849.pdf) §3.1、§3.4：开市前第二遍 `securities_YYYYMMDD.xml` 的 `PrevClosePx`，以及 `cashauctionparams_YYYYMMDD.xml` 中对应阶段的 `PriceLimitSetting`。保留 `HasPriceLimit`、`ReferPriceType`、`LimitType`、价格档位和有效的百分比或绝对价格字段。百分比配置还要与[Binary 行情 1.17](https://www.szse.cn/marketServices/technicalservice/interface/P020250328368568358456.pdf) `300111` 原始快照中的 `PrevClosePx` 及 `xe`/`xf` 实际价格对证，保留采样时间和交易阶段。无价格限制的哨兵值按市场和品种解释。 |
| 北交所：`920117` 2026-11-17 | [行情接口优化说明](https://www.bse.cn/uploads/6/file/public/202606/20260610181355_8rv4age5hh.pdf) 确认 `NQXX.DBF` 的 `XXZQDM`、`XXJGDW`、`XXXJXZ`、`XXZTJG`、`XXDTJG`、`XXCQCX` 和 `XXGXSJ`。需同时索取当日适用版本中 `XXXJXZ` 的定义，以及同一证券的原始行情参考价记录；该附件未定义这两项。 |

取得记录后，保留来源、适用版本、交易日、批次或时点、证券代码、原始字节 SHA256，以及获准留存的范围。区分交易所原始标记、原始绝对价格、由规则复算的价格；深交所的申报有效范围 (`HasAuctionLimit`) 与日涨跌幅限制分别记。上述来源仅证明文件及字段定义，并未取得所列交易日的生产记录，不改变 `UnknownRule`。本轮原件、取件时间、页码和未命中的北交所旧链接记录见 `artifacts/unified/stage176-exchange-file-specs-attempt01/verified.json`，SHA256 `0e7182b1729d333867c707e6543b62c407997d4dd06e5fb0e5faea83da051a33`。

## Stage177：从公开索引重新解析第三方依赖 { #stage177-fresh-resolution }

从 macOS CI 归档报告确认 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的三个 `.crate` 并核对散列。在仓库外创建空 Cargo home 和独立消费者，不继承 Cargo 配置、缓存或工作区锁；仅把三个尚未发布的 ELTDX crate patch 到上述归档解包目录。Windows x64 上用 Cargo 1.89.0 从 crates.io 重新 `generate-lockfile`，确认 164 个第三方包均带 crates.io 来源和 checksum，随后 `cargo +1.89.0 check --locked --all-features` exit 0。新消费者锁 SHA256 `2738db59de7442f1199ede8e7d9bb70cd613faead4ff92915148e9b78e2d1b8f`。

这验证了当时公开索引的第三方依赖选择在 Windows 上没有阻断 Rust 1.89 全功能编译。三个候选 crate 仍来自本地归档，真实发布、无 patch 锁文件身份和业务场景仍按发布政策单独验收。脚本、消费者 manifest/lock 和日志见 `artifacts/unified/stage177-fresh-resolution-attempt01/`，`result.json` SHA256 `9b16a99c1fa6c7427b2c2ea015920287482c9a74b24df749722d2b2075917818`。

## Stage178：T17 ZIP 依赖选型验收 { #stage178-zip-decision }

在冻结候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 上，将 Stage177 从 crates.io 下载的 `zip 0.6.6`、`crc32fast 1.5.0` 归档 SHA256 与锁定值核对，检查归档内许可证与 manifest 的 MSRV 声明。Rust 1.89 的 `cargo tree --locked -p eltdx --no-default-features -e normal,build,features` 复核了 ZIP `deflate` 和 flate2 `rust_backend` 路径。两份原始归档、许可证文本和依赖树保存在 `artifacts/unified/stage178-t17-zip-attempt01/`。

Stage167 的同候选 Linux stable 原始日志和退出码已核对。`stats` 和 `financial` 的七条具名用例覆盖重复条目、加密、CRC、截断、压缩大小、伪报尺寸后的实际展开限制、精确边界及公开统计入口的非空解码。日志行号和 SHA256 见 `verified.json`（SHA256 `ec11414d332c383225de470b8189122070d53879fe6f688611ed4457a99238b3`）。据此完成 T17 的 ZIP 选型条目；没有重跑整套测试，也未扩大为全依赖审计或生产协议证明。

## Stage179：开发计划指定的默认 HQ、F10 和底层命令 { #stage179-plan-commands }

从干净的 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 检出，在 Windows x64、Rust 1.89.0 执行开发计划所列的窄范围命令。使用 `--locked --offline`，沿用 Stage174 的编译缓存；所有测试程序在本轮实际运行。执行前后锁文件 SHA256 均为 `214eecd8f24fd6c3a2bafc519087e608e0cb2df4fa9c409db33bfba19c475143`。

| 命令范围 | 通过数 | 证据 |
| --- | ---: | --- |
| 默认 SDK：配置、生命周期、操作、精度、元数据和单位、目录和报价、K 线和分钟、逐笔和竞价及资金流、订阅、复权和日历及限价、资源和统计及 HQ 回环 | 161 | T04、T07–T11、T13–T17，21 个目标 |
| 仅 F10：HTTP、结果及路由 | 56 | T19–T20，3 个目标 |
| runtime `pin`、runtime `deadline` 集成目标、protocol `context` | 50 | T05、T06、T09，分别 27、5、18 条；两个名字过滤器保留实际过滤数 |
| 默认 SDK 的 `cargo tree --edges normal,build` | 不适用 | T04，树中没有 Python 绑定或 F10 的 Hyper/Hickory/rustls |

原始日志及命令退出码见 `artifacts/unified/stage179-plan-commands-attempt01/result.json`（SHA256 `297e036010ca2090a2d9e4c47fc211d378ece12655f5f975e7ad0a2024330d36`）及 `artifacts/unified/stage179-lower-plan-attempt01/result.json`（SHA256 `9a05ff82ddd704e1f2b1333ad1bed01ed386ef7b876ad065e2aa11247db06d83`）。日志散列均已复算。Stage167 另保留同候选 Linux 的完整 runtime 136 条及同一组生命周期 3 条结果。订阅证据仅覆盖本地行为；真实 1000 证券在线观察单列，未在公开主站发起。

## Stage180：最终 Python wheel 的定向合同与语料字节修复 { #stage180-final-python-contracts }

从 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的 CI 产物离线安装 Windows abi3 wheel（SHA256 `c396d7b01c7daa97e6b88294a688855ae53d16297c18a187b14028b43bef09df`），在每个 CPython 3.12.6 测试进程确认导入本次安装的原生模块，SHA256 `5492674e1d16df87ed7f7db21856d5607c84aba6f21d0b245bf3f2653b0bdee6`。首轮 T01 通过 29 条，T02 为 106 通过、1 失败；`stage180-final-python-contracts-attempt01/result.json` SHA256 `681c8a8f850fc09287e2a9fe149da2735254617c1f23611e3f3e5f983ed99922`。

故障来自清单使用 Windows CRLF 字节计算了 37 份 `request.json` 和 37 份 `expected.json` 的散列，而 Git 和 CI 源码包中的原件是 LF。保留原始响应及预期文件字节，以 Git 中 LF 字节修正 74 条散列，明确 Git 属性和生成器的 LF 约定。隔离检出中用 `core.autocrlf=true` 复验，语料 JSON 仍为 LF。

第二轮在同一候选叠加上述四个测试维护文件，继续使用同一个 CI wheel。T01（测试计划和命令目录）29、T02（语料和黄金回归、生成器）148、T12（公开客户端及兼容桥）152、T23（F10 / helper / offline / financial 合同）367 条通过，合计 696，零失败、零错误或跳过。`artifacts/unified/stage180-final-python-contracts-attempt02/result.json` SHA256 `974cebff82035f3ff93fd3ae0b19da0f342ba5c826674d9f123bfc8a2e05dfa1`，同目录保留各 JUnit、原始日志和叠加文件散列。

同一隔离检出重新生成并检查本地 sdist，111 份旧版语料文件和 7 份补充语料均与新清单匹配，文件本身与 CI 原包逐字节一致；527 个 Rust/Python 产品和构建输入文件也逐字节一致。见 `artifacts/unified/stage180-final-python-contracts-attempt02/sdist/verified.json`，SHA256 `1cd7c138dcddd8e3b97bd5adf616337eb005c8a01695a7991e1c449b96175038`。这是语料和发行包内容验证；Stage175 保留原 CI sdist 的实际编译和消费证据。冻结的 Rust 发布候选及既有 wheel 未替换。

## Stage181：T19 F10 依赖选型与回环证据 { #stage181-f10-dependency-decision }

在干净的 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 冻结检出，用 Cargo 1.89.0 离线读取 Windows x64、Linux x64 与 macOS ARM64 的九份 locked 依赖树，覆盖默认生产、F10 生产及含测试依赖三种范围。核对 12 个由 `f10` 开启的直接依赖和 1 个仅用于测试的 `rcgen`：来自 crates.io 缓存的归档逐个与候选锁的 checksum 一致，归档 manifest 的版本、MSRV、许可声明和随包许可证原件已记录。默认 HQ 不引入 Hyper/Hickory/rustls，三个目标的 Rust 树都无 Python 绑定。平台根证书来源分别选择 `schannel`、`openssl-probe` 和 `security-framework`；选择正确后端只证明依赖配置。

原始日志按候选 SHA、命令退出码和散列复核：Stage179 Windows 1.89（仅 F10）、Stage167 Linux stable（full）、Stage166 macOS ARM64 1.89 和 stable（full）各命中源码中的 27 个具名 HTTP 用例，零失败或忽略。按具名断言闭合 T19 的回环、限额与编码条目，未重跑既有矩阵。Stage163 的默认 HTTP 生产查询另提供 Windows 系统 DNS 成功样本。三平台系统证书库实际加载、Linux/macOS 系统 DNS 和生产 IPv6 不由本次回环结果推定。

证据在 `artifacts/unified/stage181-t19-f10-attempt01/`，`verified.json` SHA256 `c57f63b18a588ec9004e9eb8dc529e4c0706ae9cbcb7cb125ae0813b0b3b7a09`。前两次证据提取失败来自日志识别：Windows 目标边界、Linux 父子进程输出交错。第三次在目标内按用例名和外层通过汇总核对成功，原测试日志未改。候选源码与锁未变。行情主站后续取证使用已验证可直连的国内网络；Stage172 的境外 Box 网络不可达，该次尝试无协议响应，也无法验证独立国内线路。

## Stage182：F10 默认系统 DNS 与证书库握手 { #stage182-system-tls-probe }

独立消费者仅启用 `f10`，直接依赖 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的源码，复用 Stage163 消费者锁进行 `--locked --offline` 构建。探针显式断言默认 `ResolverPolicy::Bounded` 和 `TlsPolicy::SystemRoots`，用 `F10Client::connect` 对 `https://index.crates.io/` 只做 DNS、TCP 和 TLS 握手，再关闭客户端。Windows x64/Rust 1.89 成功。Linux WSL2 x64/Rust 1.100 首次构建成功，但 Cargo 启动的进程检测到证书路径环境覆盖，在连接前退出 1；仅在复验子进程中去掉相应变量，直接运行同一次构建的二进制，握手与关闭成功。未修改操作系统证书或 DNS 设置。

原始命令、输入和两次 Linux 日志保存在 `artifacts/unified/stage182-system-tls-attempt01/`，`verified.json` SHA256 `42ab699515fd6b78620fbf61ab60d0607aaa6911996068d2238e84ac008e2d51`。本次为两种系统默认路径的实测，未发送 HTTP 业务请求，未验证 macOS、国内行情连通性、ELTDX 公开包消费或其他生产路由。

## Stage183：T21 离线读写和 T22 专业财报证据 { #stage183-offline-financial-evidence }

核对冻结候选 `6a6cd8bb57d03a03d554a9aee885baf91ef5e50e` 的具名用例、退出码和日志散列。Stage174 的 Windows/Rust 1.89 仅 `offline` 运行 55 条（行情文件 9、板块 6、行业 4、GBBQ 4、财报 32）。Stage167 的 Linux stable `full` 提供财报服务 8 条、板块 6 条和写入耐久策略单测；Stage178 已记录同一日志的 ZIP 流式实际展开和 CRC 用例。Stage180 最终 CI wheel 的 T23 JUnit 包含 80 条 `test_native_offline_contract` 具名实例，零失败/跳过。本次复核未重跑原套件。

| 条目 | 已核对的判据 |
| --- | --- |
| T21 原始记录与写入 | 四种物理布局逐字节往返，`.lc1/.lc5` 共用布局；EX 同槽整数与浮点保留。残尾读保留完整记录，追加拒绝后原字节不变。日线 Python 用例验证原末条阈值、逆序、重复、旧行和空输入对齐；Rust 写入策略单测验证 flush/sync 调用与错误反馈，不代表断电持久性。 |
| T21 解码、路径和目录 | 核对日期/系数/并列小数、GBBQ 独立模 `2^32` 解码向量、行业 GBK 和文件/字节入口。路径发现只读，板块拒绝越界文件名；实际及悬空链接断言采用 Linux 日志，Windows 用例可能因建链权限提前返回。 |
| T22 ZIP 与 DAT | 固定有限预检、真实展开边界、重复/加密/损坏、按精确名称选择；DAT 编码倍数、字段预算、偏移及重叠、空和短文件各有独立断言。 |
| T22 下载和完整性 | HQ `0x06B9` 列表与档案共用一条连接；达到配置的字节或分块数上限不等于 EOF。远端名单 hash 原样保留；测试刻意给出错误 size/hash，并验证真实来源与完成条件。 |

原始报告定位、散列、Rust 具名日志行及 Python JUnit 节点见 `artifacts/unified/stage183-offline-financial-attempt01/verified.json`，SHA256 `a3cf5e2e88690d54c9af3db239c57a6bbfc0feb46b006cbe88377d32f3222058`。首轮证据提取使用了错误的统计目标计数，第二轮改为引用 Stage178 已核对的具名 ZIP 证据；原始测试结果未变。T21/T22 的本地条目据此归档；不推定真实行情或财报服务器、无 patch 消费已验证。

## 2026-11-29 EX、MAC 与 MAC-EX 生产协议复验 { #live-protocol-2026-11-29 }

本轮在本地修复工作树执行真实主站取样、失败应答取样、回环回归和公开 Rust 客户端复验。EX 使用 `116.205.143.214:7727`，MAC 使用 `121.36.248.138:7709`。MAC-EX 在 `116.205.135.205:7727` 与 `116.205.143.214:7727` 各取得两次成功登录，在前一主站以全零和全 FF 的 80B 凭据分别取得拒绝应答。成功和失败解压 body 均为 299B，前两个字节同为 `[1, 0]`，偏移 246 的结果分别为 1 和 0。默认解析器据此检查响应命令、前缀、两字节标记、结构长度和结果字段，动态时间、负载及地址独立变化。

成功登录样本 `crates/eltdx/tests/fixtures/mac_login_accepted.bin` 与拒绝登录样本 `crates/eltdx/tests/fixtures/mac_login_rejected.bin`保留了用于判定的字节，客户端地址字段替换为 `192.0.2.1` 和 NUL 填充。偏移 244 的两字节只按观察到的结构标记校验，其正式字段名称及版本语义待协议证据确认。自定义 `LoginReplyRules` 继续支持完整应答精确匹配。

EX 单证券报价实见 300B，保留后 150B 未解释字段。EX 当日和历史逐笔实见方向原值 512，按既有 `% 10000` 公式无法取得合法秒数，现保留原值、将时间对齐该分钟并记录诊断。`second()` 返回 None 可区分未知精度与真实零秒，HK 投影保留这一状态。方向位含义及真实亚分钟时间仍待独立证据。MAC K 线实见 `33 + 700 * 36 + 120 = 25353B`，末 120B 符合既有行情快照布局。偏移目录实见 17508B，包含 8B 标量及 500 条 35B 目录记录，小请求也取得 8B 标量格式。完整边界校验覆盖这两种格式及截断反例。

MAC-EX 全目录本轮为 110752 条。字符字段预检改为栈缓冲，替换诊断仅按实际需要预留，保留原行与字符串预算以及默认 64MiB 限额。此前目录消费者因无效的最坏诊断累计预留而提前超限，修复后公开入口完成。

公开 Rust 探针共 19 项成功，包含 EX 报价、当日逐笔、历史逐笔，MAC K 线、偏移目录，以及下列 14 个 MAC-EX 入口。K 线另以显式 count=700 与 Python 同参数复验，返回日期和样本值相符。Rust 默认 count=800 也成功返回 800 条。宏观代码使用实际目录中的 `1_GDP`。

| MAC-EX 入口 | 本轮 Rust 结果 |
| --- | --- |
| connection | 登录、连接及关闭成功 |
| instruments | 600 条 |
| goods_count | 110752 |
| goods_list | 600 条 |
| quotes | 1 条 |
| goods_quotes_list | 80 条 |
| bars | 同参数 700 条，Rust 默认 800 条 |
| tick_chart | 330 个分时点 |
| chart_sampling | 84 条 |
| transactions | 2000 条 |
| all_transactions | 30287 条 |
| macro_indicators | 219 条 |
| macro_quotes | 1 条 |
| macro_bars | 1 条 |

14 个集成测试目标合计 218 条通过，EX 模块单元测试 12 条、MAC 模块单元测试 24 条通过，零失败。回归覆盖默认登录成功与真实拒绝、动态字段变化、未知标记或结果、错误命令身份、报价扩展保留、秒精度、K 线和偏移尾部完整性，以及目录分配预算。公开入口回环见 `crates/eltdx/tests/ex_session.rs`、`crates/eltdx/tests/mac_session.rs`，格式与预算断言见 `crates/eltdx/tests/ex_wire.rs`、`crates/eltdx/tests/mac_wire.rs`、`crates/eltdx/tests/extended_catalogs.rs`。主站结果仅覆盖本轮采样和上述方法，其他历史验收条目的证据范围沿用各自记录。
