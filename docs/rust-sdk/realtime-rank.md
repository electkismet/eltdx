---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 实时榜单

## 作用

基于分类行情分页获取排行，整理名称和排名。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient};
use eltdx::types::{RankQuery};

fn main() -> Result<()> {
    let query = RankQuery::new();
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.helpers().realtime_rank(&query, &options);
    let closed = client.close();
    for row in result?.rows().iter().take(5) {
        println!("{} {} {:?}", row.rank(), row.id(), row.name());
    }
    closed
}
```

## 参数

默认 A 股按涨幅降序取前 80 条。`with_category`、`with_sort`、`with_ascending`、`with_count` 和 `with_pages` 可调整范围、排序和分页。

`options` 控制本次操作，示例使用默认值。查询对象的 `with_...` 方法返回错误时，使用 `?` 将错误交给调用方处理。

## 返回

每行的 `rank()`、`id()`、`name()` 和 `quote()` 分别提供排名、证券、名称和行情。请求失败时通过 `Result` 返回错误。

`quote()` 返回分类行情 `CategoryQuote`。用 `row.quote().snapshot()` 读取价格、成交量和成交额，用 `row.quote().rise_speed_raw()` 等同名方法读取 Python 榜单中的原始字段。可读取的原始字段包括 `neg_price_raw`、`rise_speed_raw`、`short_turnover_raw`、`opening_rush_raw`、`extra_pair_raw` 和 `extra_meta_raw`。其中两个字节字段返回字节数组，`row.quote().snapshot().tail_raw()` 返回这条行情尾部的完整 56 个字节。

`with_count(None)?` 会按预算扫描，把 `end()` 与结果一起检查。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/helpers/struct.HelperService.html#method.realtime_rank)

## 行情时间

`Snapshot::event_time()` 返回已解码的日内时间。旧版行情和分类行情通过 `row.snapshot().event_time()` 读取，刷新结果通过 `update.snapshot().event_time()` 读取。`clock()` 返回时、分、秒，`microsecond()` 返回小数秒的微秒部分。例如原始值 `15329131` 对应 `(15, 32, 54)` 和 `786000` 微秒。刷新游标使用独立的 `HHMMSS` 编码。

该时间只有日内时刻，`date()` 返回 `None`。无效原始值保留为 `UnknownRaw`，此时 `clock()` 和 `microsecond()` 返回 `None`。原始时间仍可通过 `Snapshot::server_time_raw()` 查询。开启 `serde` 后，带小数秒的 `TimeOfDay` JSON 包含 `microsecond`。完整日期应由调用方根据行情所属交易日提供。
