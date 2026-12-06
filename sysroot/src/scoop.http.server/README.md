# scoop.http.server

应用层 HTTP 服务端，用普通函数、不可变路由表和结构化任务组织请求。支持 HTTP/1.x、HTTP/2、TLS／ALPN、middleware、文件、SSE、multipart 和 HTTP/1.1 WebSocket。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 路由与应用 | `routing`、`HttpApplication`、分组与 handler |
| 监听与关闭 | `HttpServer.listen`、`takeOwnership`、`shutdownGracefully` |
| 请求与结果 | `HttpContext`、`HttpMiddleware`、`HttpResult` |
| 已有 H1 连接 | `HttpApplication.executeHttp1`、`HttpRequestOptions` |
| 数据提取 | JSON、form、query DTO、静态 extractor |
| 文件与流式响应 | `file`、`staticFiles`、`sse`、`webSocket` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.asyncio" = "0.1.0"
"scoop:scoop.http.server" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.asyncio.*
import scoop.http.server.*

fun main() {
    eventLoop()
        .run {
            HttpServer
                .listen(this, port = 8080) {
                    get("/", suspend { _ -> text("Hello") })
                    group("/api") { get("/status", suspend { _ -> text("ok") }) }
                }
                .useAsync suspend { server -> server.awaitTermination() }
        }
}
```

## 使用约定

listen 默认绑定回环地址，端口 0 可让系统分配端口，实际地址通过 localAddress 读取。调用方提供事件循环与父 scope；正常退出可排空请求，close 取消并等待实际清理。

请求 body 和 multipart part 都按单次消费处理。普通流式响应在 middleware 的资源作用域内执行；WebSocket 在 HTTP 清理后启动独立会话，所需业务数据应先复制。

staticFiles 使用普通操作系统路径，条件请求、Range 与读取使用实际文件。SPA fallback 显式指定，并优先注册更具体的 API／资源路由。已有 H1 连接可以 executeHttp1 复用管线，调用方继续管理连接与接收循环。

## 示例与参考

- [启动、路由、SSE 与 SPA 示例](examples/README.md)
- [服务端规范](../../../docs/specs/SCOOP-HTTP-SERVER-SPEC.md)
- [异步协议层](../scoop.http.asyncio/README.md)
