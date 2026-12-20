---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 近期分时

## 作用

读取服务端近期窗口内的证券分时数据，窗口范围由服务端决定。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.2"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient, SecurityId};
use eltdx::types::{MinuteQuery};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let query = MinuteQuery::new();
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.minutes().recent(&id, &query, &options);
    let closed = client.close();
    let series = result?;
    println!("返回 {} 个分时点", series.points().len());
    closed
}
```

### 其他调用

`recent` 查一只证券。`recent_many` 用相同查询条件批量查询，读取 `items()` 查看每只证券的结果。在关闭客户端前调用。

```rust
let batch = client.minutes().recent_many(&[id], &query, &options)?;
```

## 参数

`MinuteQuery::new()` 使用当前日期。`with_date(MarketDateChoice::Date(date))` 可以指定交易日期。

`options` 是本次请求的操作选项。示例使用默认选项。

## 返回和方法

返回 `MinuteSeries`，通过 `points()` 读取分时点，单点提供时间、价格、成交量和可选均价。 网络、超时和参数错误通过 `Result` 返回。

- `MinuteService::recent(&self, id: &SecurityId, query: &MinuteQuery, options: &OperationOptions)`，返回 `Result<MinuteSeries>`。
- `MinuteService::recent_many(&self, ids: &[SecurityId], query: &MinuteQuery, options: &OperationOptions)`，返回 `Result<BatchOutcome<MinuteSeries>>`。

用 `points()` 访问数据点。每个点对应服务器返回的一段时间。

### 分时点字段

| Rust 方法 | Python 字段 | 含义 |
| --- | --- | --- |
| `price().as_f64()` | `price` | 按证券价格精度换算后的成交价。 |
| `average()` | `avg_price` | 可选均价，使用 `map(|price| price.as_f64())` 读取数值。 |
| `volume_lots()` | `volume` | 可选的本点成交量，单位手；指数为 `None`。 |
| `price_field()` | `price_field` | 本点编码的价格整数，第一点为初始值，后续点为相对第一点的增量。 |
| `avg_field()` | `avg_field` | 本点编码的均价整数，第一点为初始值，后续点为相对第一点的增量。 |
| `price_raw()` | `price_raw` | 还原后的价格整数，尚未按证券精度换算。 |
| `avg_raw()` | `avg_raw` | 还原后的均价整数，尚未按证券精度换算。 |
| `price_delta_raw()`、`aux_delta_raw()` | 同名字段 | 近期分时返回 `None`，历史分时使用这两个字段。 |

原始整数字段返回 `Option<i64>`，可以直接与 Python 的同名字段核对。读取这些字段无需开启完整回包保留。

```rust
for point in series.points().iter().take(5) {
    println!("价格 {}，原始价格 {:?}，原始均价 {:?}",
        point.price().as_f64(), point.price_raw(), point.avg_raw());
}
```

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.2/eltdx/services/struct.MinuteService.html#method.recent)

指数分时的 `volume_lots()` 返回 `None`。`volume()`、`volume_sum()` 保留原始值，单位为 `QuantityUnit::Unknown`。Python 的 `volume_raw` 保留对应原值，`volume`、`volume_sum` 为 `None`。
