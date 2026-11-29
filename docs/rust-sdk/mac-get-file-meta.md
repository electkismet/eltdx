---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC 服务器文件元信息

## 作用

读取服务器文件元信息。

## 示例

在 `Cargo.toml` 中启用 `eltdx = { version = "=3.4.0-beta.4", features = ["mac"] }`。示例函数接收已配置的 MAC 客户端。调用方使用结束后关闭客户端。

客户端的服务器地址与连接步骤见 [连接配置](mac-connection.md)。

```rust
use eltdx::{OperationOptions, Result};
use eltdx::mac::{MacClient, FileMetaQuery, RemoteFileName};

fn query(client: &MacClient, filename: RemoteFileName) -> Result<()> {
    let query = FileMetaQuery::new(filename);
    let result = client.file_meta(&query, &OperationOptions::default())?;
    println!("大小 {} 字节，摘要 {}", result.size(), result.hash());
    Ok(())
}
```

## 参数

传入服务器文件名。示例使用默认操作选项。标识和文件名应使用目标服务器支持的值。

`FileMetaQuery` 接收服务器文件名。用 `with_offset` 修改请求偏移。

## 返回

返回 `Result<FileMeta>`。请求和参数错误通过 `Result` 返回。分页结果应检查行数据与分页状态。

使用 `size()`、`offset()`、`hash()` 读取文件大小、偏移和服务端提供的摘要。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.4/eltdx/mac/struct.MacClient.html#method.file_meta)


## 联网验证范围

2026-11-29 对三台 A 股 MAC 主机和两台 MAC-EX 主机进行了复测。`StockInfo.dat`、`tdxhy.cfg`、`zhb.zip` 等文件名均返回零长度元信息和空分片。另在一台 MAC 主机及一台 MAC-EX 主机上逐一查询了标准行情 `zhb.zip` 内的 47 个文件名，也均返回零长度元信息。故意不存在的文件名返回相同结果，尚无有效非空文件下载样本。

分片响应中，零长度头部后的单个零字节属于空片终止填充，客户端返回空内容。完整下载返回零字节时，应记录为没有取得文件内容。当前数据无法区分文件不存在、服务器路径规则或服务端访问限制。

需要获取 `zhb.zip` 时，已验证可用的路径是标准行情客户端的 resources 文件接口。MAC 文件接口的非空下载仍需实际服务器样本验证。
