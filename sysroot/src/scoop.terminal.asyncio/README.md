# scoop.terminal.asyncio

异步终端会话库，在 `scoop.asyncio.EventLoop` 上接入真实 TTY，提供可挂起的输入、查询、输出与 raw mode 作用域。适合终端交互与定时或网络任务同时运行的程序。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 打开会话 | `AsyncTerminalSession.open` |
| 输入与查询 | 异步事件读取、`cursorPosition`、`deviceAttributes` |
| raw mode | `withRawMode` |
| 异步命令输出 | `AsyncByteSink.queue`、`execute` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.asyncio" = "0.1.0"
"scoop:scoop.terminal.asyncio" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.asyncio.*
import scoop.terminal.asyncio.*

fun main() {
    val loop = eventLoop()
    loop
        .run {
            AsyncTerminalSession
                .open(loop)
                .useAsync suspend { session ->
                    session.withRawMode suspend { println("Terminal session ready") }
                }
        }
}
```

## 使用约定

打开会话需要真实 TTY，以及所属 EventLoop 的活动 Job。Escape 等待时间是显式配置，影响独立 Escape 与多字节终端序列的区分。

raw mode 的恢复由作用域处理，正常、异常与取消出口都必须收尾。关闭等待在途 I/O，不把重定向 stdin 当作可交互终端。

本库处理终端事件，历史、补全、Vi 编辑和多行验证由 `scoop.readline` 提供。

## 示例与参考

- [按键与倒计时示例](examples/README.md)
- [终端规范](../../../docs/specs/SCOOP-TERMINAL-SPEC.md)
- [异步 I/O](../scoop.asyncio/README.md)
