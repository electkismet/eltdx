---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC 服务器文件完整下载

## 作用

下载完整服务器文件。

## 示例

在 `Cargo.toml` 中启用 `eltdx = { version = "=3.4.0-beta.4", features = ["mac"] }`。示例函数接收已配置的 MAC 客户端。调用方使用结束后关闭客户端。

客户端的服务器地址与连接步骤见 [连接配置](mac-connection.md)。

```rust
use eltdx::{OperationOptions, Result};
use eltdx::mac::{MacClient, DownloadFileQuery, RemoteFileName};

fn query(client: &MacClient, filename: RemoteFileName) -> Result<()> {
    let query = DownloadFileQuery::new(filename);
    let result = client.download_file(&query, &OperationOptions::default())?;
    println!("{result:?}");
    Ok(())
}
```

### 其他调用

`download_file` 返回 `DownloadResult`，通过 `data`、`completion` 和 `next_offset` 获取字节、完成状态和后续偏移。`download_complete` 要求从偏移 0 读取，确认完整后返回 `Bytes`。在关闭客户端前调用。

```rust
let options = OperationOptions::default();
let bytes = client.download_complete(&query, &options)?;
println!("完整文件 {} 字节", bytes.len());
```

## 参数

传入服务器文件名，可用 `with_options` 传入 `DownloadOptions`，设置最大字节数、分块大小、最大块数、期望大小或起始偏移。示例使用默认操作选项。标识和文件名应使用目标服务器支持的值。

## 返回

`download_file` 返回完成状态和已读字节。`download_complete` 遇到截断或结果不完整时返回错误。

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.4/eltdx/mac/struct.MacClient.html#method.download_file)


## 联网验证范围

2026-11-29 对三台 A 股 MAC 主机和两台 MAC-EX 主机进行了复测。`StockInfo.dat`、`tdxhy.cfg`、`zhb.zip` 等文件名均返回零长度元信息和空分片。另在一台 MAC 主机及一台 MAC-EX 主机上逐一查询了标准行情 `zhb.zip` 内的 47 个文件名，也均返回零长度元信息。故意不存在的文件名返回相同结果，尚无有效非空文件下载样本。

分片响应中，零长度头部后的单个零字节属于空片终止填充，客户端返回空内容。完整下载返回零字节时，应记录为没有取得文件内容。当前数据无法区分文件不存在、服务器路径规则或服务端访问限制。

需要获取 `zhb.zip` 时，已验证可用的路径是标准行情客户端的 resources 文件接口。MAC 文件接口的非空下载仍需实际服务器样本验证。
