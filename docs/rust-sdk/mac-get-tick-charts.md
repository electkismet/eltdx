---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC 多日分时

## 作用

读取证券多日分时。

## 示例

在 `Cargo.toml` 中启用 `eltdx = { version = "=3.4.2", features = ["mac"] }`。示例接收已配置的 MAC 客户端和证券身份，调用方使用完毕后关闭客户端。

客户端的服务器地址与连接步骤见 [连接配置](mac-connection.md)。 证券身份应取自同一服务器的市场和代码。[查看 MAC 商品目录](mac-get-goods-list.md)。

```rust
use eltdx::{OperationOptions, Result};
use eltdx::mac::{MacClient, MacInstrumentId, TickChartsQuery};

fn query(client: &MacClient, id: MacInstrumentId) -> Result<()> {
    let query = TickChartsQuery::new(id);
    let result = client.tick_charts(&query, &OperationOptions::default())?;
    for day in result.days() {
        println!("{:?} 共 {} 条", day.date(), day.ticks().len());
    }
    Ok(())
}
```

## 参数

默认查询 5 日，`with_days` 支持 1 到 5 日，`with_date` 可指定日期。`OperationOptions::default()` 使用默认操作选项。

`with_days` 设置天数，`with_date` 设置可选交易日。返回中的实际日期以 `days()` 给出的日期为准。

## 返回

返回 `MultiTickChart`。请求及参数错误通过 `Result` 返回。

通过 `days()` 遍历日期，每天的 `date()` 与 `ticks()` 分别给出交易日和该日分时点。

多日分时回包没有 `momentum` 字段。Rust 的 `tick.momentum()` 返回 `None`，Python 的 `tick.momentum` 使用默认值 `0.0`。

通过 `tick.vol().value()` 读取完整 32 位无符号整数，与单日分时的同日期、同时刻记录一致。联网交叉核对中，普通股票样本按手计。上证指数、深证成指、沪深 300 的分时值对应金额除以 100，无法据此得到真实分钟成交量。`tick.reserved()` 兼容保留该原值的高 16 位。

实测请求历史曲线时，`snapshot()` 仍可能属于最新交易日，通过 `snapshot().date_raw()` 核对其日期。各日曲线按 `days()` 中的 `date()`、`ticks()` 读取，指定日期的整日成交量通过日 K 线查询。普通股票的曲线求和可能与包含盘后固定价格成交的整日汇总存在差额。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.2/eltdx/mac/struct.MacClient.html#method.tick_charts)
