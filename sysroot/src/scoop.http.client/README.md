# scoop.http.client

应用层 HTTP/1.x／HTTP/2 客户端，提供请求、响应、连接池、认证、缓存、下载、SSE 和 HTTP/1.1 WebSocket。底层协议、TLS、URL、字符集和压缩由各自的系统库提供。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 客户端作用域 | `withHttpClient`、`HttpClient.open` |
| 请求与响应 | `httpRequest`、`RequestBody`、`execute`、`withResponse` |
| 消费正文 | `bytes`、`text`、JSON、`readInto`、`copyTo` |
| 连接和策略 | `httpClientConfig` 的 pool、timeouts、redirects、retries、authentication、proxy |
| 持续或文件传输 | `download`、`resumeDownload`、SSE、WebSocket |
| 观测 | 请求 observer、`response.metrics` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.asyncio" = "0.1.0"
"scoop:scoop.url" = "0.1.0"
"scoop:scoop.http.client" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.asyncio.*
import scoop.http.client.*
import scoop.url.Url

fun main() {
    eventLoop()
        .run {
            withHttpClient { client ->
                val request = httpRequest(Url.parse("https://example.com/"))
                client
                    .withResponse(request) { response ->
                        response.requireSuccess()
                        println(response.body.text(1_048_576L))
                    }
            }
        }
}
```

## 使用约定

在长期运行的应用中复用 client，并在所属 CoroutineScope 结束前关闭。`withResponse` 关闭响应；直接 execute 得到的结果由调用者负责。非 2xx 仍是可消费响应，`requireSuccess` 才把它转换为状态异常。

正文只有一个消费位置。缓冲读取显式提供 maxBytes，大正文用流式复制；自动解码支持 gzip、deflate、Brotli、zstd，原响应字段和线上 Content-Length 保留。

HTTPS 默认系统信任，并按 ALPN 选择 H2 或 H1；明文默认 H1，prior knowledge／h2c 显式配置。重试同时检查方法语义和 body 可重放性。取消等待 I/O、来源任务及 finally 完成，H2 单请求失败不终止其他共享流。

URL／IDNA 的 profile 和 Unicode 基线由对应库定义，当前 IDNA 为 Unicode 18。HTTP/3 与 HTTP/2 WebSocket 不在当前客户端范围。

## 示例与参考

- [GET 与类型化 JSON 示例](examples/README.md)
- [客户端规范](../../../docs/specs/SCOOP-HTTP-CLIENT-SPEC.md)
- [URL](../scoop.url/README.md)
- [IDNA](../scoop.idna/README.md)
- [压缩](../scoop.compression/README.md)
