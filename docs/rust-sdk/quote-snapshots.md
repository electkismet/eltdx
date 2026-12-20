---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 批量行情快照

## 作用

按证券代码获取当前行情快照。一次可以传入多个证券，返回结果保留每个输入的顺序与状态。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, SecurityId, TdxClient};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.quotes().snapshots(&[id], &options);
    let closed = client.close();
    for item in result?.items() {
        match item.state() {
            eltdx::types::BatchItemState::Present(quote) => {
                println!("{} 最新价 {}", item.security(), quote.last().as_f64());
            }
            other => eprintln!("{}：{other:?}", item.security()),
        }
    }
    closed
}
```

### 其他调用

默认缺失策略是 `Error`。接受部分结果时使用 `MissingPolicy::AllowPartial`，再逐个检查状态。在关闭客户端前调用。

```rust
let batch = client.quotes().snapshots_with_policy(
    &[id], eltdx::types::MissingPolicy::AllowPartial, &options,
)?;
```

## 参数

| 参数 | 含义 |
| --- | --- |
| `ids: &[SecurityId]` | 要查询的证券列表。示例通过 `"sh600000".parse()` 创建上海证券身份。 |
| `options: &OperationOptions` | 本次操作的选项。 |
| `policy: MissingPolicy` | 仅 `snapshots_with_policy` 使用，用于指定遇到缺失数据时的处理方式。 |

## 返回

方法返回 `Result<SnapshotBatch>`。成功后用 `items()` 遍历，每项的 `security()` 是证券身份，`input_index()` 是输入位置，`state()` 表示行情存在或确认缺失。请根据状态处理缺失数据。

[查看快照方法和类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/services/struct.QuoteService.html#method.snapshots)

## 出错与关闭

网络、超时或参数错误会通过 `Result` 返回。示例先保存查询结果并关闭客户端，再用 `?` 检查查询结果。

## 行情时间

`Snapshot::event_time()` 返回已解码的日内时间。旧版行情和分类行情通过 `row.snapshot().event_time()` 读取，刷新结果通过 `update.snapshot().event_time()` 读取。`clock()` 返回时、分、秒，`microsecond()` 返回小数秒的微秒部分。例如原始值 `15329131` 对应 `(15, 32, 54)` 和 `786000` 微秒。刷新游标使用独立的 `HHMMSS` 编码。

该时间只有日内时刻，`date()` 返回 `None`。无效原始值保留为 `UnknownRaw`，此时 `clock()` 和 `microsecond()` 返回 `None`。原始时间仍可通过 `Snapshot::server_time_raw()` 查询。开启 `serde` 后，带小数秒的 `TimeOfDay` JSON 包含 `microsecond`。完整日期应由调用方根据行情所属交易日提供。
