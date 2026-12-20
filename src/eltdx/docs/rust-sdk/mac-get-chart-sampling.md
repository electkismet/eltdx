---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC 分时缩略采样

## 作用

读取 A 股分时走势图采样，使用 0x0FD1。2026-11-29 在两台 MAC 服务器上实测均返回 61 个价格点。扩展市场使用 MacExClient 的 0x254D 接口。

## 示例

在 `Cargo.toml` 中启用 `eltdx = { version = "=3.4.0-beta.10", features = ["mac"] }`。示例接收已配置的 MAC 客户端和证券身份，调用方使用完毕后关闭客户端。

客户端的服务器地址与连接步骤见 [连接配置](mac-connection.md)。 A 股市场号使用 0 表示深圳、1 表示上海，代码保留六位及前导零。

```rust
use eltdx::{OperationOptions, Result};
use eltdx::mac::{MacClient, MacInstrumentId, ChartSamplingQuery};

fn query(client: &MacClient, id: MacInstrumentId) -> Result<()> {
    let query = ChartSamplingQuery::new(id);
    let result = client.chart_sampling(&query, &OperationOptions::default())?;
    println!("返回 {} 条", result.len());
    Ok(())
}
```

## 参数

传入 MAC 证券身份。`OperationOptions::default()` 使用默认操作选项。

## 返回

返回 `Vec<WireFloat>`。请求及参数错误通过 `Result` 返回。

返回采样序列，可用于绘制简短走势图。每项为保留原始浮点表示的 `WireFloat`。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/mac/struct.MacClient.html#method.chart_sampling)
