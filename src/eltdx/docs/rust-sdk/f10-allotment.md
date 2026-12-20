---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 增发获配

## 作用

先取增发日期，再按日期查询获配机构、数量、金额和锁定期明细。

## 示例

在 `Cargo.toml` 中启用 F10 功能。

```toml
eltdx = { version = "=3.4.0-beta.10", features = ["f10"] }
```

```rust
use eltdx::{OperationOptions, Result};
use eltdx::f10::{AshareCode, F10Client, F10MarketCode, AllotmentDatesQuery};

fn main() -> Result<()> {
    let code = AshareCode::new(F10MarketCode::new(1), "600000")?;
    let query = AllotmentDatesQuery::new(code.clone());
    let client = F10Client::builder().build()?;
    let options = OperationOptions::default();
    let result = client.allotment_dates(&query, &options);
    let closed = client.close();
    let response = result?;
    if !response.ok() {
        eprintln!("服务端错误码：{:?}", response.error_code());
    } else if let Some(table) = response.first_table() {
        println!("列：{:?}", table.columns());
        for row in table.rows().iter().take(3) {
            for cell in row.cells() {
                println!("{} = {:?}", cell.name(), cell.value());
            }
        }
    }
    closed
}
```

同一功能的其他调用可以使用以下写法。把对应的调用放在关闭客户端之前。`client`、`code` 和 `options` 沿用上面的设置。`date` 使用增发日期列表中的实际日期。

```rust
// 按上一步得到的日期查增发获配明细
let response = client.allotment_details(&eltdx::f10::AllotmentDetailsQuery::new(code.clone(), date), &options)?;
```

## 参数

| 参数 | 含义 |
| --- | --- |
| `query: &AllotmentDatesQuery` | 查询条件。示例使用上海股票 `600000`，代码和市场通过 `AshareCode` 指定。 |
| `options: &OperationOptions` | 本次请求的操作选项。 |

先用 `AllotmentDatesQuery::new(code)` 查可用日期，再把其中一个报告日期传给 `AllotmentDetailsQuery::new(code, date)` 读取明细。

明细查询的 `date` 使用 `TradingDate`，例如 `TradingDate::new(2017, 9, 6)?`。请求发送的日期为 `2017-09-06`，与日期列表中的格式相同。

## 返回

- `allotment_dates`（增发日期） 返回 `Result<Response>`。
- `allotment_details`（获配明细） 返回 `Result<Response>`。

先用 `ok()` 检查服务端业务状态。服务端返回错误码时通过 `error_code()` 查看。`result_sets()` 可以遍历全部结果表，`first_table()` 取第一张表。表内的 `columns()`、`rows()` 分别提供列名和记录，`cells()` 逐个读取字段并保留重复列名。不同栏目可能返回不同的列或空表。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/f10/struct.F10Client.html#method.allotment_dates)

## 出错与关闭

请求失败时通过 `Result` 返回错误。示例先保存查询结果并关闭客户端，再检查查询结果。
