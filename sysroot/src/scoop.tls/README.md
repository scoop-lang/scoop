# scoop.tls

同步 TLS 传输库，复用已有字节流并提供客户端／服务端握手、证书验证、ALPN 和加密读写。context 可复用，连接通过显式的所有权接管入口创建。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 客户端配置 | `TlsClientContext`、`TlsTrustSource`、`fromCaFile` |
| 服务端配置 | `TlsServerContext`、`TlsIdentity` |
| 连接与握手 | `TlsStream.takeOwnershipAsClient`／`takeOwnershipAsServer` |
| 协议选项与结果 | `TlsOptions`、`TlsPeerName`、`TlsConnectionInfo` |
| 结束连接 | `shutdownGracefully`、`close` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.tls" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.tls.*

fun main() {
    TlsClientContext().use { context -> val peer = TlsPeerName.Dns("example.com") }
}
```

## 使用约定

默认客户端 context 使用系统信任。期望对端名称必须显式提供：DNS 名和 IP 身份使用各自类型，不能用 SNI 或连接地址替代身份验证。自定义 CA 使用 TrustStore 或 CA 文件入口。

`TlsStream` 在创建时接管底层传输，读写是同步操作，可能阻塞。正常关闭握手使用 `shutdownGracefully`，本地资源收尾使用 `close`；ALPN 返回实际协商字节，应用据此选择协议。

系统信任与目标平台有关，移动端由所属宿主和库合同提供。需要挂起握手、读写或 CA 文件加载时使用 `scoop.tls.asyncio`。

## 示例与参考

- [本机 TLS 服务端与客户端示例](examples/README.md)
- [TLS 规范](../../../docs/specs/SCOOP-TLS-SPEC.md)
- [异步 TLS](../scoop.tls.asyncio/README.md)
