---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 当日分时

## 作用

查询一只证券当日的分钟走势。服务端返回的序列可能受交易时间和主站数据情况影响。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.2"`。

```rust
use eltdx::{OperationOptions, Result, SecurityId, TdxClient};

fn main() -> Result<()> {
    let id: SecurityId = "sh600000".parse()?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.minutes().today(&id, &options);
    let closed = client.close();
    let series = result?;
    println!("返回 {} 个分时点", series.points().len());
    closed
}
```

### 其他调用

`today` 查一只证券。`today_many` 用相同操作选项批量查询，读取 `items()` 查看每只证券的结果。在关闭客户端前调用。

```rust
let batch = client.minutes().today_many(&[id], &options)?;
```

## 参数

| 参数 | 含义 |
| --- | --- |
| `id: &SecurityId` | 要查询的证券，示例使用上海的 `600000`。 |
| `options: &OperationOptions` | 本次请求的操作选项。 |

## 返回

`today` 返回 `Result<MinuteSeries>`，成功时为分钟走势序列。`today_many` 接受证券列表，返回 `Result<BatchOutcome<MinuteSeries>>`，每个证券的结果需要分别检查。

用 `points()` 访问数据点。每个点对应服务器返回的一段时间。

### 分时点字段

| Rust 方法 | Python 字段 | 含义 |
| --- | --- | --- |
| `price().as_f64()` | `price` | 按证券价格精度换算后的成交价。 |
| `average()` | `avg_price` | 可选均价，使用 `map(|price| price.as_f64())` 读取数值。 |
| `volume_lots()` | `volume` | 可选的本点成交量，单位手；指数为 `None`。 |
| `price_field()` | `price_field` | 回包中编码的价格整数，第一点为初始值，后续点为相对第一点的增量。 |
| `avg_field()` | `avg_field` | 回包中编码的均价整数，第一点为初始值，后续点为相对第一点的增量。 |
| `price_raw()` | `price_raw` | 还原后的价格整数，尚未按证券精度换算。 |
| `avg_raw()` | `avg_raw` | 还原后的均价整数，尚未按证券精度换算。 |
| `price_delta_raw()` | `price_delta_raw` | 当日分时返回 `None`，历史分时使用这个字段。 |
| `aux_delta_raw()` | `aux_delta_raw` | 当日分时返回 `None`，历史分时使用这个字段。 |

原始整数字段返回 `Option<i64>`，可以直接与 Python 的同名字段核对。读取这些字段无需开启完整回包保留。

```rust
for point in series.points().iter().take(5) {
    println!("价格 {}，原始整数 {:?}，本点编码 {:?}",
        point.price().as_f64(), point.price_raw(), point.price_field());
}
```

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.2/eltdx/services/struct.MinuteService.html#method.today)

## 成交量口径

`point.volume_lots()` 返回 `Option<f64>`，单位手。指数分时返回 `None`，其 `volume()` 和 `volume_sum()` 保留原始数值，单位为 `QuantityUnit::Unknown`。这些原值可能是金额口径。Python 对应的 `volume`、`volume_sum` 返回 `None`，`volume_raw` 保留服务端原值。

## 出错与关闭

请求失败时通过 `Result` 返回错误。示例先保存查询结果并关闭客户端，再检查查询结果。

## 当前交易日期

当日请求优先使用响应连接在握手中提供的交易日期。周末返回周五行情时，日期仍标为周五。握手没有有效交易日期时使用客户端时钟日期。显式历史日期按查询参数保留。
