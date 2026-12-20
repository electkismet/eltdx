---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 分类行情

## 作用

按分类和排序条件读取一页行情。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient};
use eltdx::types::{CategoryQuery};

fn main() -> Result<()> {
    let query = CategoryQuery::new();
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.quotes().category(&query, &options);
    let closed = client.close();
    let page = result?;
    println!("本页 {} 条，结束状态 {:?}", page.items().len(), page.end());
    closed
}
```

## 参数

`CategoryQuery::new()` 默认 A 股、按代码排序，从第 0 条开始，每页 80 条。使用 `with_category`、`with_sort`、`with_start`、`with_count` 和 `with_ascending` 调整，单页数量为 1 到 80。

`options` 是本次请求的操作选项。示例使用默认选项。

## 返回和方法

返回 `DataPage<CategoryQuote>`，结果包含本页数据和分页信息。 网络、超时和参数错误通过 `Result` 返回。

- `QuoteService::category(&self, query: &CategoryQuery, options: &OperationOptions)`，返回 `Result<DataPage<CategoryQuote>>`。

不同分类可使用的排序方式取决于服务端。需要连续读取时，检查 `end()` 后按起点请求下一页。

每条记录通过 `snapshot()` 读取价格、成交量和成交额。`rise_speed()`、`short_turnover()` 和 `opening_rush()` 返回已换算的比例值。需要核对服务器原值时，使用 `neg_price_raw()`、`rise_speed_raw()`、`short_turnover_raw()`、`opening_rush_raw()`、`extra_pair_raw()` 和 `extra_meta_raw()`，分别对应 Python 返回的同名字段。两个 `extra_..._raw()` 返回字节数组。

`snapshot().tail_raw()` 保留这条行情尾部的全部 56 个字节。以上字段默认保留，可以用来核对解析结果。整份响应的原始包由操作选项中的 `RawPolicy` 控制。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/services/struct.QuoteService.html#method.category)

## 行情时间

`Snapshot::event_time()` 返回已解码的日内时间。旧版行情和分类行情通过 `row.snapshot().event_time()` 读取，刷新结果通过 `update.snapshot().event_time()` 读取。`clock()` 返回时、分、秒，`microsecond()` 返回小数秒的微秒部分。例如原始值 `15329131` 对应 `(15, 32, 54)` 和 `786000` 微秒。刷新游标使用独立的 `HHMMSS` 编码。

该时间只有日内时刻，`date()` 返回 `None`。无效原始值保留为 `UnknownRaw`，此时 `clock()` 和 `microsecond()` 返回 `None`。原始时间仍可通过 `Snapshot::server_time_raw()` 查询。开启 `serde` 后，带小数秒的 `TimeOfDay` JSON 包含 `microsecond`。完整日期应由调用方根据行情所属交易日提供。
