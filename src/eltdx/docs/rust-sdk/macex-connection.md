---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# MAC-EX 连接与主机管理

## 作用

创建 MAC-EX 客户端，管理连接并探测主机。默认登录解析器依据已采集的成功和失败应答判定结果。

## 示例

在 `Cargo.toml` 中添加 `eltdx = { version = "=3.4.0-beta.10", features = ["mac"] }`。示例函数接收服务器地址，由调用方提供。

```rust
use eltdx::{OperationOptions, Result};
use eltdx::ex::hosts::{DiscoveryOptions, Endpoint};
use eltdx::mac::MacExClient;

fn run(endpoint: Endpoint) -> Result<()> {
    let client = MacExClient::builder()
        .with_endpoints(vec![endpoint.clone()])
        .build()?;
    let options = OperationOptions::default();
    let operation = (|| -> Result<()> {
        for probe in client.probe_endpoints(&[endpoint], &DiscoveryOptions::default(), &options)? {
            println!("{} {:?}", probe.endpoint(), probe.status());
        }
        client.connect(&options)
    })();
    let closed = client.close();
    operation?;
    closed
}
```

## 参数和使用

`endpoint` 是实际服务器地址，可以用 `"IP:端口".parse()?` 创建。`builder` 创建客户端，`connect` 建立连接，完成后调用 `close`。`probe_endpoints` 可在连接前探测提供的服务器地址。默认探测会验证该协议的数据可用性，`data_ready()` 为真时表示探测通过。`latency()` 和 `error_kind()` 分别提供可用的耗时或错误类别。

默认规则验证登录响应的命令身份、最小 299 字节结构和已观察的标记，按偏移 246 的结果字段区分成功与拒绝，并允许时间、服务器负载和地址字段变化。其他服务器 profile 可通过 `eltdx::mac::handshake::LoginReplyRules::new(成功应答列表, 失败应答列表, 证据说明)` 构造完整应答精确匹配规则，再传给 builder 的 `with_login_reply_rules`。采样主机和边界见[协议复验记录](unified-validation.md#live-protocol-2026-11-29)。

## 返回

`connect` 和 `close` 成功时返回 `()`。主机探测返回 `Vec<HostProbe>`，可查看各主机探测结果。 网络和参数错误通过 `Result` 返回。

- `配置客户端` 调用 `MacExClient::builder()`，返回 `MacExClientBuilder`。
- `连接` 调用 `MacExClient::connect(&self, options: &OperationOptions)`，返回 `Result<()>`。
- `探测主机` 调用 `MacExClient::probe_endpoints(&self, endpoints: &[Endpoint], discovery: &DiscoveryOptions, options: &OperationOptions)`，返回 `Result<Vec<HostProbe>>`。
- `关闭` 调用 `MacExClient::close(&self)`，返回 `Result<()>`。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/mac/struct.MacExClient.html#method.builder)
