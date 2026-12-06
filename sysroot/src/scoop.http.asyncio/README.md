# scoop.http.asyncio

异步 HTTP 与 WebSocket 传输库，接管已有的 `AsyncByteStream`，用调用方的 CoroutineScope 驱动协议 I/O。提供 HTTP/1 连接、HTTP/2 多路流和可增量消费的正文。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| HTTP/1 连接 | `AsyncHttp1Connection`、消息 writer、`AsyncHttp1Body` |
| HTTP/2 连接与流 | `AsyncHttp2Connection`、`AsyncHttp2Stream` |
| 升级和后缀移交 | `takeTransport`、`HttpTransport`、upgraded 工厂 |
| WebSocket 会话 | `AsyncWebSocketSession`、`WebSocketMessageWriter` |
| 正文记录流 | `AwsEventStreamSource`、`NdjsonSource` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.http" = "0.1.0"
"scoop:scoop.http.asyncio" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.http.HttpRequestHead
import scoop.http.asyncio.AsyncHttp1Connection

suspend fun sendEmptyRequest(connection: AsyncHttp1Connection, head: HttpRequestHead) {
    connection.sendRequest(head).finish()
}
```

## 使用约定

调用者先建立 TCP／TLS、完成 ALPN 选择，再使用 `takeOwnershipAsClient`／`takeOwnershipAsServer` 交付传输和负责生命周期的 scope。参数检查失败时所有权仍归调用者，接管后的失败由连接收尾。

每个方向的操作按合同串行，正文只能增量消费一次。HTTP/1 提前关闭未完成正文会结束连接；HTTP/2 的单流取消只重置该流，连接关闭或所属 scope 取消才结束共享连接。

HTTP/1 接受升级后可移交含剩余后缀的 transport。WebSocket 正常消息、流式 writer、压缩、Ping／Pong 和 Close 各有明确边界；flush 不补 FIN，finish 才结束消息。本库不建立连接池、自动重试或应用路由。

## 示例与参考

- [TCP 请求与响应示例](examples/README.md)
- [HTTP 规范](../../../docs/specs/SCOOP-HTTP-SPEC.md)
- [异步 WebSocket 规范](../../../docs/specs/SCOOP-HTTP-WEBSOCKET-ASYNC-SPEC.md)
- [应用客户端](../scoop.http.client/README.md)
- [应用服务端](../scoop.http.server/README.md)
