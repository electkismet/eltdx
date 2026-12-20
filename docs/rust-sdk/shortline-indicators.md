---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 短线指标

## 作用

按交易日安全对齐统计资源、实时行情、近 5 日 K 线和财务快照，返回竞价、开盘量比、流通股本、封单和连板字段。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient, SecurityId};
use eltdx::types::{ShortlineQuery};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let query = ShortlineQuery::new(vec![id])?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.helpers().shortline_indicators(&query, &options);
    let closed = client.close();
    let table = result?;
    for row in table.rows().iter().take(5) {
        println!("统计日期 {:?}，连板梯队 {:?}", row.stats_date(), row.ladder_level());
    }
    closed
}
```

## 参数

传入非空证券列表。`with_stats` 设置统计文件，`with_refresh_stats(true)?` 刷新统计数据。

`options` 控制本次操作，示例使用默认值。查询对象的 `with_...` 方法返回错误时，使用 `?` 将错误交给调用方处理。

## 返回

结果包含竞价、量比、流通股本、封单和连板等字段，并保留来源及日期对齐情况。请求失败时通过 `Result` 返回错误。



交易日和统计日期可能不同。读取带 `Option` 的字段时保留缺失值。

涨跌停状态和连板判断使用对应交易日的 A 股规则，并结合财务上市日期识别新股免限价期间。当前沪深主板为 10%，创业板和科创板为 20%，北交所为 30%。未知规则或缺少参考价时，相关字段会保留缺失值，诊断信息说明原因。日期生效范围、最小价格单位和上市日期缺失时的处理见[每日涨跌停价](daily-price-limits.md)。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/helpers/struct.HelperService.html#method.shortline_indicators)

计算 A 股封单额与成交额之比时，HQ 快照未标明币种的成交额按协议人民币口径参与计算，结果元信息包含 `shortline.amount_unit` 诊断。明确标为其他币种的成交额继续保留原单位。


完全相同的原始重复行会去重并记录告警，证券数据继续可用。相同市场和代码出现不同原始行时，该证券在对应统计表中的日期和指标保留为 `None`，并提供包含文件名和证券代码的诊断。其他证券以及另一张统计表的独立数据继续返回。依赖缺失字段计算的指标也保留为 `None`。

原始行按字节比较，包含未使用的列和无法解码的字节。冲突行不参与主日期覆盖率计算。某张表全部冲突时，可用另一张表确认统计日期，两张表的指标仍各自取值。损坏的压缩包、缺失必要文件或无法确认有效统计日期仍会报错。

统计行通过 `diagnostic()` 查看冲突原因。短线指标和每日股本行通过 `meta().diagnostics()` 查看诊断。
