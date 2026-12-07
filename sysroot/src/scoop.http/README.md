# scoop.http

HTTP 内存协议库，提供 HTTP/1 编解码、HTTP/2 session，以及 SSE、WebSocket、AWS EventStream 和 NDJSON 等正文协议。调用者驱动字节输入、输出和事件读取，可在不同传输或应用层中复用。

HTTP/1 解码、HTTP/2 帧、HPACK 和流控使用普通 Scoop；增量暂存使用可复用的 unmanaged byte buffer，交付消息与正文时形成独立数组快照。应用不需要准备 llhttp 或 nghttp2。后端诊断名为 `Scoop HTTP/1` 与 `Scoop HTTP/2`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| HTTP/1 | `Http1Decoder.client`／`server`、`Http1Encoder` |
| HTTP/2 | `Http2Session.client`／`server` |
| 头部与请求目标 | `HttpField`、`HttpRequestHead`、`HttpResponseHead`、`HttpRequestTarget` |
| 协议选择与升级 | `selectHttpAlpn`、`HttpCleartextProbe`、h2c 工厂 |
| 流式正文协议 | SSE、`AwsEventStreamDecoder`、`NdjsonDecoder` |
| WebSocket | `WebSocketHandshake` 与帧／消息编解码 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.http" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.http.*

fun main() {
    Http1Encoder(HttpRole.Server)
        .use { encoder ->
            val head = HttpResponseHead(HttpVersion.Http11, 204U)
            print(String.fromUtf8(encoder.beginResponse(head, "GET".toByteArray())))
            print(String.fromUtf8(encoder.finish()))
        }
}
```

## 使用约定

本库处理协议数据，TCP、TLS 和异步等待由下层传输提供。codec 使用显式 receive／takeOutput／nextEvent 合同，调用者串行驱动同一实例并关闭资源。

HTTP/1 客户端先登记实际请求方法以关联响应；每次 begin 都需要 finish，包括空正文。定界、HEAD／CONNECT、信息响应和升级后缀按明确状态处理，不能仅凭 socket EOF 代替协议结束。

发送与接收接受任意合法 method token，保留大小写和标点；只有精确的 `HEAD` 与 `CONNECT` 使用相应响应定界上下文。`Http1Event.End` 的 Boolean 为 keep-alive，true 表示协议允许复用传输。

HTTP/2 允许短写和流控等待，应用实际读取或丢弃 DATA 后归还窗口。协议升级保留尚未消费的传输后缀。EventStream 与 SSE 使用不同 wire 格式；NDJSON 返回原始 UTF-8 记录，JSON 解释由上层负责。

## 示例与参考

- [HTTP/1 与 SSE 示例](examples/README.md)
- [HTTP 规范](../../../docs/specs/SCOOP-HTTP-SPEC.md)
- [EventStream 规范](../../../docs/specs/SCOOP-HTTP-EVENTSTREAM-SPEC.md)
- [NDJSON 规范](../../../docs/specs/SCOOP-HTTP-NDJSON-SPEC.md)
- [异步协议传输](../scoop.http.asyncio/README.md)
