# scoop.concurrent

协程与线程之间的并发工具库，提供 channel、异步锁、多线程执行器和阻塞任务池。它把 core 的结构化任务模型连接到真实工作线程，适合需要并行计算或跨任务通信的程序。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 任务通信 | `Channel<T>`、`TrySendResult`、`TryReceiveResult<T>` |
| 挂起同步 | `AsyncMutex`、`AsyncMutexGuard`、`AsyncCondition` |
| 多线程调度 | `MultiThreadExecutor`、`multiThreadExecutor`、`ExecutorBuilder` |
| 阻塞计算 | `BlockingTaskPool`、执行器的 `blocking` 配置 |
| 工作线程驱动 | `CoroutineWorkerDriver` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.concurrent" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.concurrent.Channel

suspend fun reportReady(channel: Channel<String>) {
    channel.send("ready")
}

suspend fun waitForReady(channel: Channel<String>): String = channel.receive()
```

## 使用约定

`send`／`receive` 在需要等待时挂起；`trySend`／`tryReceive` 立即返回状态。channel 关闭、取消和缓冲中的剩余元素有各自的明确语义，使用者应处理正常结束与失败。

`AsyncMutex.withLock` 在成功和异常出口归还 guard，适合保护挂起任务共享的数据。多线程执行器会让任务在不同工作线程恢复；应用仍负责共享可变状态的同步。

线程并行与异步 I/O 是不同能力。网络和文件事件循环由 `scoop.asyncio` 提供，UI 状态与原生窗口仍必须回到其 owner 线程操作。

## 示例与参考

- [并发库规范](../../../docs/specs/SCOOP-CONCURRENT-SPEC.md)
- [channel 实现与声明](src/channel.scoop)
- [异步 I/O](../scoop.asyncio/README.md)
