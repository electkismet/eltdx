# Rust SDK 与原生工具

本指南适用于 `v3.4.3`。Rust SDK 提供同步 API，可直接用 Cargo 安装。原生 CLI、HTTP/WebSocket 网关和 MCP 服务可从该版本的源码构建，运行时无需 Python。[发布说明](https://github.com/electkismet/eltdx/releases/tag/v3.4.3)

## 安装 SDK

使用 Rust 1.89 或更新版本。在应用的 `Cargo.toml` 中添加以下依赖。

```toml
[dependencies]
eltdx = "=3.4.3"
```

默认支持 7709 行情，包括证券目录、快照、K 线、分时、成交、竞价和订阅。需要其他数据时，在依赖声明中添加相应的 Cargo feature。

| Feature | 能力 |
| --- | --- |
| `f10` | 7615 公司资料、财务、资讯和历史资金流 |
| `offline` | 本地行情文件、股本和专业财报 |
| `ex` | EX 扩展行情 |
| `mac` | MAC 与 MAC-EX，包含 `ex` |
| `serde` | 支持 Serde 的数据类型 |
| `full` | 启用以上全部 feature |

## 查询行情快照

```rust
use std::time::Duration;

use eltdx::{OperationOptions, Result, SecurityId, TdxClient};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(8));

    let result = client.quotes().snapshots(&[id], &options);
    let closed = client.close();

    for item in result?.items() {
        println!("{} {:?}", item.security(), item.state());
    }
    closed
}
```

`build()` 创建客户端配置，行情查询时才建立所需连接。`snapshots()` 按输入返回批量结果，使用 `state()` 检查每项状态。需要在部分证券无数据时仍取得其他结果，可调用 `snapshots_with_policy()`。[行情接口](https://electkismet.github.io/eltdx/rust-api/3.4.3/eltdx/services/struct.QuoteService.html)

## API 参考

### 与 Python 返回字段的对应关系

Python 的平铺字段在 Rust 中可能位于结构化对象内。对比时同时检查数值、单位和数据日期。

| Python 字段或操作 | Rust 读取方式与含义 |
| --- | --- |
| 行情价格、成交额、成交量 | 从结果记录读取 `Price`、`Amount`、`Quantity`，用 `value()` 取数值，同时检查 `unit()`。 |
| 财务原始字段 | `FinanceRecord` 按 `FinanceField` 读取，股数和金额已标明单位。Python 部分字段使用万股或千元。 |
| 分时成交量对比 | `AuxValues::Volumes` 的 `previous`、`current` 为两日各自累计量，`cumulative` 为两者之和。 |
| 当日数据的日期与时刻 | 结果的 `trading_date()` 和记录的时间分别读取。当前分时、成交、竞价优先使用服务端交易日期。 |
| `record_hex`、`tail_raw`、价格差分等原始字段 | 查询时开启 `RawPolicy::RetainPayload`，通过结果元信息 `meta().raw()` 的 `payloads()`、`row_ranges()` 定位报文。EX 记录还可通过 `record_raw()` 读取。 |
| F10 表格与原始单元格 | `result_sets()` 遍历表，`columns()`、`rows()`、`cells()` 读取列和单元格。列序号可区分重复列名。 |
| 文件完整下载 | `DownloadResult.data` 为内容，`completion` 表示完整性，`next_offset` 为续读位置。只接受完整文件时使用 `download_complete()`。 |

保留原始报文的查询方式如下。`RetainWire` 还会保留压缩帧和帧头，适用于协议排查。

```rust
let options = OperationOptions::default().with_raw(eltdx::RawPolicy::RetainPayload);
let quotes = client.quotes().snapshots(&[id], &options)?;
if let Some(raw) = quotes.meta().raw() {
    println!("报文数 {}，记录范围 {:?}", raw.payloads().len(), raw.row_ranges());
}
```

服务端未提供的值在 Rust 中可能为 `None`。例如 MAC 分时的动量、部分资金流入流出项，以及缺少有效统计日期的自由流通股本。Python 兼容字段可能保留 `0` 或旧值。计算前应检查缺失值及 `meta().diagnostics()`。

组合五档盘口成功时，`open_amount()` 与 `open_amount_raw()` 都取自 `0x0547` 补充盘口，和 Python 一致。`depth_source()` 标明补充来源。五档不足时使用 `0x054c` 主快照里的原始值。

F10 排名和服务端时间会随请求变化。比较两次联网结果时，记录请求时刻、证券代码和列名，按同一条记录对应比较。

- 读取本地日线、分钟线、板块、股本权息或专业财报。[本地行情文件和专业财报](local-files-and-reports.md)

- 按功能或协议搜索 Rust 方法、参数和返回类型。[Rust 接口目录](../index.md?lang=rust)
- 查看服务入口、类型、方法签名和 Cargo feature。[完整 Rust API 参考](https://electkismet.github.io/eltdx/rust-api/3.4.3/eltdx/)
- 查看客户端配置、服务入口和会话生命周期。[`TdxClient`](https://electkismet.github.io/eltdx/rust-api/3.4.3/eltdx/struct.TdxClient.html)
- 查看 HQ、F10、EX、MAC 和离线读取的逐服务示例。[Rust 使用指南与示例](https://github.com/electkismet/eltdx/blob/v3.4.3/docs/rust-sdk/service-examples.md)

## 自定义连接布局

SDK、HQ 命令行、HTTP 和 MCP 均支持多服务器连接配置。连接数可自定义为符合容量约束的正整数。例如 SDK 的 `.server_count(3).connections_per_server(5)` 表示三个有效服务器各五条，总容量为 15。只设 `.server_count(3).pool_size(7)` 时，正常分配为 3、2、2。

Rust HQ 命令行支持 `--host` 或逗号分隔的 `--hosts`，HTTP 和 MCP 对应使用 `--tdx-host` 或 `--tdx-hosts`。各入口均可通过 `--server-count`、`--connections-per-server`、`--pool-size`、`--runtime-workers` 及建连并发、单台上限参数调整布局。默认 SDK、HQ 命令行和 HTTP 行情池为 1，MCP 每个缓存行情客户端为 4，F10 独立默认 4。配置示例、专用池与故障切换规则见 [并发与速度配置](../concurrency.md#custom-connection-layout)。

## 构建原生工具

```sh
git clone --branch v3.4.3 https://github.com/electkismet/eltdx.git
cd eltdx
cargo build --locked --release -p eltdx-tools --bins
```

| 工具 | 用法 |
| --- | --- |
| CLI | 运行 `./target/release/eltdx --help` 查看子命令。 |
| HTTP/WebSocket | 运行 `./target/release/eltdx-http --host 127.0.0.1 --port 8000`，打开 `/docs` 查看 HTTP 接口，连接 `/ws` 后调用 `quotes.subscribe` 订阅行情。 |
| MCP | 在 MCP 客户端中配置 `target/release/eltdx-mcp` 的绝对路径，通过 stdio 启动。 |

Windows 的可执行文件带 `.exe` 后缀。Rust 网关的部分原始响应字段与 Python 网关有差异。MAC-EX、联网场外基金和 MCP 宏观工具需设置 `ELTDX_MAC_EX_LOGIN_RULES`。[登录规则配置说明](https://github.com/electkismet/eltdx/tree/v3.4.3#从源码构建-rust-工具)
