---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 每日股本（盘前）

## 作用

合并财务快照与服务器统计资源，返回总股本、流通股本和自由流通股本。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient};
use eltdx::types::{DailySharesQuery};

fn main() -> Result<()> {
    let query = DailySharesQuery::new();
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.helpers().daily_share_capital(&query, &options);
    let closed = client.close();
    for row in result?.rows().iter().take(5) {
        println!("{}，总股本 {:?}，流通 {:?}，自由流通 {:?}", row.id(), row.total(), row.circulating(), row.free_float());
    }
    closed
}
```

## 参数

默认查询全部 A 股。`with_selection(SecuritySelection::Explicit(ids))?` 可指定证券，`with_stats` 设置统计文件，`with_refresh_stats(true)?` 刷新统计数据。

`options` 控制本次操作，示例使用默认值。查询对象的 `with_...` 方法返回错误时，使用 `?` 将错误交给调用方处理。

## 返回

每行的 `id()`、`total()`、`circulating()`、`free_float()` 分别提供证券、总股本、流通股本和自由流通股本。部分数据可能缺失，返回 `Option`。请求失败时通过 `Result` 返回错误。



`trade_date()` 返回通过校验的统计文件日期，与 Python 的 `trade_date` 一致。`target_trade_date()` 返回行情服务器的交易日。统计文件可能来自前一个交易日。

自由流通股本是独立字段。来源没有给数值时保持 `None`，用 `sources()` 和 `meta()` 核对来源。

统计文件通过整体日期校验后，个别证券可能仍保留较早日期的记录。`free_float()` 保留该记录的原始股本值，与 Python 一致。`meta()` 的 `daily_shares.stats_row` 记录该证券的实际日期和来源行号，读取时可据此判断数据新旧。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/helpers/struct.HelperService.html#method.daily_share_capital)


完全相同的原始重复行会去重并记录告警，证券数据继续可用。相同市场和代码出现不同原始行时，该证券在对应统计表中的日期和指标保留为 `None`，并提供包含文件名和证券代码的诊断。其他证券以及另一张统计表的独立数据继续返回。依赖缺失字段计算的指标也保留为 `None`。

原始行按字节比较，包含未使用的列和无法解码的字节。冲突行不参与主日期覆盖率计算。某张表全部冲突时，可用另一张表确认统计日期，两张表的指标仍各自取值。损坏的压缩包、缺失必要文件或无法确认有效统计日期仍会报错。

统计行通过 `diagnostic()` 查看冲突原因。短线指标和每日股本行通过 `meta().diagnostics()` 查看诊断。
