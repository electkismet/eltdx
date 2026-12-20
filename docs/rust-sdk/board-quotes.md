---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 板块行情

## 作用

按 BoardQuery 选择板块类别并取得板块行情。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient};
use eltdx::types::{BoardQuery};

fn main() -> Result<()> {
    let query = BoardQuery::new();
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default();
    let result = client.helpers().board_quotes(&query, &options);
    let closed = client.close();
    let table = result?;
    println!("准备日期 {:?}", table.prepared_date());
    println!("返回 {} 条板块行情", table.rows().len());
    closed
}
```

## 参数

默认概念板块。`with_category` 选择板块类别，`with_refresh` 控制刷新，`with_data_dir`、`with_definitions_dir` 和 `with_file` 指定本地数据来源。

`options` 控制本次操作，示例使用默认值。查询对象的 `with_...` 方法返回错误时，使用 `?` 将错误交给调用方处理。

如果 Python 使用了通达信本机的 `tdxzs.cfg` 和 `tdxzs3.cfg`，可以通过 `with_definitions_dir` 给 Rust 指定同一个目录。直接使用服务器提供的板块目录时，部分板块会显示简称。

## 返回

使用 `rows()` 获取板块行情列表，结果也包含来源信息。请求失败时通过 `Result` 返回错误。

`prepared_date()` 返回 `Option<TradingDate>`，对应 Python 的 `prepared_date`。成功查询返回服务器用于准备板块数据的市场日期。本地定义文件的新旧需查看来源信息。



需要展开成分时，把选中的板块编号交给 [板块成分股行情](board-member-quotes.md)。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/helpers/struct.HelperService.html#method.board_quotes)

## 行情时间

`Snapshot::event_time()` 返回已解码的日内时间。旧版行情和分类行情通过 `row.snapshot().event_time()` 读取，刷新结果通过 `update.snapshot().event_time()` 读取。`clock()` 返回时、分、秒，`microsecond()` 返回小数秒的微秒部分。例如原始值 `15329131` 对应 `(15, 32, 54)` 和 `786000` 微秒。刷新游标使用独立的 `HHMMSS` 编码。

该时间只有日内时刻，`date()` 返回 `None`。无效原始值保留为 `UnknownRaw`，此时 `clock()` 和 `microsecond()` 返回 `None`。原始时间仍可通过 `Snapshot::server_time_raw()` 查询。开启 `serde` 后，带小数秒的 `TimeOfDay` JSON 包含 `microsecond`。完整日期应由调用方根据行情所属交易日提供。
