---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 指定日期历史分时

## 作用

查询一只证券在指定交易日的分钟走势。可用日期范围取决于主站提供的数据。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.2"`。

```rust
use eltdx::{OperationOptions, Result, SecurityId, TdxClient, TradingDate};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let date = TradingDate::new(2025, 1, 2)?;
    let result = client.minutes().history(&id, date, &options);
    let closed = client.close();
    let series = result?;
    println!("返回 {} 个分时点", series.points().len());
    closed
}
```

### 其他调用

`history` 查一只证券。`history_many` 用相同交易日批量查询，读取 `items()` 查看每只证券的结果。在关闭客户端前调用。

```rust
let batch = client.minutes().history_many(&[id], date, &options)?;
```

## 参数

| 参数 | 含义 |
| --- | --- |
| `id: &SecurityId` | 要查询的证券。 |
| `date: TradingDate` | 查询日期，使用 `TradingDate::new(年, 月, 日)` 创建。 |
| `options: &OperationOptions` | 本次请求的操作选项。 |

## 返回

`history` 返回 `Result<MinuteSeries>`。`history_many` 可对多只证券查询同一天，返回 `Result<BatchOutcome<MinuteSeries>>`，每项结果需要分别检查。

用 `points()` 访问数据点。每个点对应服务器返回的一段时间。

### 分时点字段

| Rust 方法 | Python 字段 | 含义 |
| --- | --- | --- |
| `price().as_f64()` | `price` | 按证券价格精度换算后的成交价。 |
| `volume_lots()` | `volume` | 可选的本点成交量，单位手；指数为 `None`。 |
| `average()` | `avg_price` | 历史回包没有确认的均价字段，返回 `None`。 |
| `price_raw()` | `price_raw` | 累加后的价格整数，尚未按证券精度换算。 |
| `price_delta_raw()` | `price_delta_raw` | 本点的原始价格增量。 |
| `aux_delta_raw()` | `aux_delta_raw` | 本点的原始辅助增量，业务含义尚未确认。 |
| `price_field()`、`avg_field()`、`avg_raw()` | 同名字段 | 历史回包没有这些字段，返回 `None`。 |

原始整数字段返回 `Option<i64>`，可以直接与 Python 的同名字段核对。读取这些字段无需开启完整回包保留。

```rust
for point in series.points().iter().take(5) {
    println!("价格 {}，价格增量 {:?}，辅助增量 {:?}",
        point.price().as_f64(), point.price_delta_raw(), point.aux_delta_raw());
}
```

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.2/eltdx/services/struct.MinuteService.html#method.history)

## 成交量口径

`point.volume_lots()` 返回 `Option<f64>`，单位手。指数分时返回 `None`，其 `volume()` 和 `volume_sum()` 保留原始数值，单位为 `QuantityUnit::Unknown`。这些原值可能是金额口径。Python 对应的 `volume`、`volume_sum` 返回 `None`，`volume_raw` 保留服务端原值。

## 出错与关闭

请求失败时通过 `Result` 返回错误。示例先保存查询结果并关闭客户端，再检查查询结果。
