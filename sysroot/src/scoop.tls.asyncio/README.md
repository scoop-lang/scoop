# scoop.tls.asyncio

异步 TLS 适配库，将 `scoop.tls` 的握手和加密状态接到 `scoop.asyncio` 的传输与结构化任务。网络等待会挂起，关闭和取消等待真实 I/O 收尾。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 异步配置加载 | `openTlsClientContext` |
| 客户端／服务端握手 | `AsyncTlsStream.takeOwnershipAsClient`／`takeOwnershipAsServer` |
| 流式读写 | `AsyncByteStream` 的 TLS 实现 |
| 协议与关闭 | `connectionInfo`、`shutdownGracefully`、`close` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.asyncio" = "0.1.0"
"scoop:scoop.tls.asyncio" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.asyncio.*
import scoop.tls.asyncio.openTlsClientContext

fun main() {
    eventLoop().run { openTlsClientContext().use { context -> println("TLS context ready") } }
}
```

## 使用约定

context 的信任、证书和 ALPN 规则与同步 TLS 相同。context 本身使用同步 Closeable 生命周期，连接则使用 `useAsync` 或明确的异步 finally 关闭。

接管成功后的传输由 TLS 流负责，调用方不再单独关闭它。输入、输出与关闭遵守单连接的并发规则；取消不会在底层仍借用数据时提前释放资源。

需要 TCP 连接时另外声明并使用 `scoop.asyncio`，使用对端身份、证书或 TLS options 时声明 `scoop.tls`。

## 示例与参考

- [异步客户端、服务端与 CA 加载示例](examples/README.md)
- [TLS 规范](../../../docs/specs/SCOOP-TLS-SPEC.md)
- [异步 I/O](../scoop.asyncio/README.md)
