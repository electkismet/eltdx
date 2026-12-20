---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 新闻 / 公告 / 路演

## 作用

返回新闻、公告和路演列表，包含标题、日期、来源、公告类型和附件地址。

## 示例

在 `Cargo.toml` 中启用 F10 功能。

```toml
eltdx = { version = "=3.4.0-beta.10", features = ["f10"] }
```

```rust
use eltdx::{OperationOptions, Result};
use eltdx::f10::{AshareCode, F10Client, F10MarketCode, CacheListQuery};

fn main() -> Result<()> {
    let code = AshareCode::new(F10MarketCode::new(1), "600000")?;
    let query = CacheListQuery::new(code.clone());
    let client = F10Client::builder().build()?;
    let options = OperationOptions::default();
    let result = client.cache_list(&query, &options);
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

同一功能的其他调用可以使用以下写法。把对应的调用放在关闭客户端之前。`client`、`code` 和 `options` 沿用上面的设置。

```rust
// 查新闻
let response = client.news(&eltdx::f10::NewsQuery::new(code.clone()), &options)?;
// 查公告
let response = client.announcements(&eltdx::f10::AnnouncementsQuery::new(code.clone()), &options)?;
// 查路演
let response = client.roadshows(&eltdx::f10::RoadshowsQuery::new(code.clone()), &options)?;
```

## 参数

| 参数 | 含义 |
| --- | --- |
| `query: &CacheListQuery` | 查询条件。示例使用上海股票 `600000`，代码和市场通过 `AshareCode` 指定。 |
| `options: &OperationOptions` | 本次请求的操作选项。 |

`CacheListQuery::with_kind` 可选服务端栏目。只需要一个栏目时，可以直接使用 `NewsQuery`、`AnnouncementsQuery` 或 `RoadshowsQuery`。

## 返回

- `cache_list`（通用缓存栏目） 返回 `Result<Response>`。
- `news`（新闻） 返回 `Result<Response>`。
- `announcements`（公告） 返回 `Result<Response>`。
- `roadshows`（路演） 返回 `Result<Response>`。

先用 `ok()` 检查服务端业务状态。服务端返回错误码时通过 `error_code()` 查看。`result_sets()` 可以遍历全部结果表，`first_table()` 取第一张表。表内的 `columns()`、`rows()` 分别提供列名和记录，`cells()` 逐个读取字段并保留重复列名。不同栏目可能返回不同的列或空表。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/f10/struct.F10Client.html#method.cache_list)

## 出错与关闭

请求失败时通过 `Result` 返回错误。示例先保存查询结果并关闭客户端，再检查查询结果。
