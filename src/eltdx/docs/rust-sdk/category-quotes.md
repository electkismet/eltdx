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

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/services/struct.QuoteService.html#method.category)

## 行情时间

`Snapshot::event_time()` 返回已解码的日内时间。旧版行情和分类行情通过 `row.snapshot().event_time()` 读取，刷新结果通过 `update.snapshot().event_time()` 读取。`clock()` 返回时、分、秒，`microsecond()` 返回小数秒的微秒部分。例如原始值 `15329131` 对应 `(15, 32, 54)` 和 `786000` 微秒。刷新游标使用独立的 `HHMMSS` 编码。

该时间只有日内时刻，`date()` 返回 `None`。无效原始值保留为 `UnknownRaw`，此时 `clock()` 和 `microsecond()` 返回 `None`。原始时间仍可通过 `Snapshot::server_time_raw()` 查询。开启 `serde` 后，带小数秒的 `TimeOfDay` JSON 包含 `microsecond`。完整日期应由调用方根据行情所属交易日提供。
