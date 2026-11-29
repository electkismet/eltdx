---
hide:
  - navigation
---

[← 返回接口目录](../index.md){ .interface-detail-back }

# MAC 服务器文件元信息

查询远端文件的偏移、大小、标志和哈希信息。

| 客户端 | 端口 | 协议 / 实现 | 返回类型 |
| --- | --- | --- | --- |
| MacClient | 7709 | 0x02c5；其他连接沿用 0x1215 | `FileMeta` |

## 调用签名

```text
MacClient.get_file_meta(filename: str) -> FileMeta
```

## 参数

| 参数 | 类型 | 默认值 | 含义 |
| --- | --- | --- | --- |
| `filename` | `str` | 必填 | 服务器支持的远端文件名/路径，不是本地磁盘路径；示例文件名只演示调用方式。 |

## 使用示例

示例代码用于展示调用方式。

```python
from eltdx.mac import MacClient

with MacClient() as client:
    result = client.get_file_meta("tdxhy.cfg")
    print(result)
```

## 分页、单位与限制

filename 为服务器识别的路径，不是任意本地文件。示例文件名只示范参数，具体可用文件因服务器而异。hash 保留服务器文本，不承诺算法类型；元信息不包含文件内容。

## 返回字段

### FileMeta

| 字段 | Python 类型 | 含义与口径 |
| --- | --- | --- |
| `offset` | `int` | 文件偏移原值，单位字节。 |
| `size` | `int` | 文件大小，单位字节。 |
| `flag` | `int` | 原始标志位。 |
| `hash` | `str` | 服务器哈希文本，不承诺具体算法。 |


## 来源与相关文档

签名与行为依据当前仓库 `src/eltdx/mac/client.py` 及对应命令解析器；本页未标注实测的市场覆盖不作线上成功承诺。

- [完整接口索引](README.md)
- [枚举与字段位图](枚举与字段位图.md)
- [返回模型](返回模型.md)
- [主机能力与通道概览](../EXTENDED_MARKET.md)

## 联网验证范围

2026-11-29 已在默认 A 股 MAC 服务器取得有效文件。默认 7709 连接上的文件查询使用 `0x02c5`，分片使用 `0x06b9`。Python 和 Rust 均通过原有的 MAC 文件接口调用，应用无需自行切换客户端。

`zhb.zip` 样本为 1,345,416 字节，MD5 为 `87d1fe142c0d95de6f3f0af7e8e5f459`。下载后应检查大小与摘要，并验证 ZIP 内文件的 CRC。服务器文件会更新，业务代码应使用当次查询的元信息。

适用范围为 7709 端口、ASCII 文件名且长度最多 40 字节。其他端口或文件名沿用 MAC 文件命令 `0x1215`、`0x1217`。Rust 显式指定非零元信息偏移时也沿用原命令。该路径仍由服务器决定文件是否存在。空文件与不存在的文件都可能返回零长度，应用应按自己的文件要求判断。
