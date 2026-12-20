---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC 服务器文件完整下载

## 作用

下载完整服务器文件。

## 示例

在 `Cargo.toml` 中启用 `eltdx = { version = "=3.4.0-beta.10", features = ["mac"] }`。示例函数接收已配置的 MAC 客户端。调用方使用结束后关闭客户端。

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

[查看方法与类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/mac/struct.MacClient.html#method.download_file)

## 联网验证范围

2026-11-29 已在默认 A 股 MAC 服务器取得有效文件。默认 7709 连接上的文件查询使用 `0x02c5`，分片使用 `0x06b9`。Python 和 Rust 均通过原有的 MAC 文件接口调用，应用无需自行切换客户端。

`zhb.zip` 样本为 1,345,416 字节，MD5 为 `87d1fe142c0d95de6f3f0af7e8e5f459`。下载后应检查大小与摘要，并验证 ZIP 内文件的 CRC。服务器文件会更新，业务代码应使用当次查询的元信息。

适用范围为 7709 端口、ASCII 文件名且长度最多 40 字节。其他端口或文件名沿用 MAC 文件命令 `0x1215`、`0x1217`。Rust 显式指定非零元信息偏移时也沿用原命令。该路径仍由服务器决定文件是否存在。空文件与不存在的文件都可能返回零长度，应用应按自己的文件要求判断。
