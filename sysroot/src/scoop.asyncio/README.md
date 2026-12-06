# scoop.asyncio

异步文件、网络、计时与进程 I/O 库。`EventLoop` 在所属线程上驱动 core 的结构化协程，读写和定时等待会真正挂起。独立宿主可以通过 `scoop.asyncio.host` 接入已有事件循环。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 运行任务 | `eventLoop`、`EventLoop.run`、`currentEventLoop` |
| 定时等待 | `EventLoop.sleep` |
| 异步字节流 | `AsyncByteSource`、`AsyncByteSink`、`AsyncByteStream` |
| 文件与目录 | `openFile`、异步 metadata、目录迭代与文件传输 |
| 网络 | 异步 DNS、TCP listener／stream、UDP、连接配置与 SOCKS5 |
| 资源与宿主 | `AsyncCloseable`、`useAsync`、`EventLoop.attach` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.asyncio" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.asyncio.*
import scoop.time.Duration

fun main() {
    val loop = eventLoop()
    loop
        .run {
            loop.sleep(Duration.milliseconds(20L))
            println("ready")
        }
}
```

## 使用约定

任务由调用方的 `CoroutineScope` 管理，取消与退出会等待实际 I/O 和子任务收尾。异步资源使用 `useAsync` 或明确的 `try`／`finally` 关闭。

读写允许短操作；buffer 的位置表示实际接受或交付的字节数。原生借用不能跨挂起保存，关闭过程须等在途操作归还资源。

`EventLoop.run` 适合本库拥有主循环的程序。已有 GUI 或移动宿主使用 attach 合同；窗口程序优先使用 `scoop.window.asyncio`，使任务恢复与 UI 更新共享 owner。

## 示例与参考

- [任务、TCP 与 PTY 示例](examples/README.md)
- [异步 I/O 规范](../../../docs/specs/SCOOP-ASYNCIO-SPEC.md)
- [窗口异步桥](../scoop.window.asyncio/README.md)
