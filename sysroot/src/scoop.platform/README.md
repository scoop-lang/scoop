# scoop.platform

跨平台的同步操作系统接口，提供文件、目录、进程、线程、锁、内存、时钟与网络。公共类型保留操作系统返回的错误信息和路径表示；平台特有扩展由 `scoop.os.*` 的独立 Cone 提供。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 文件与目录 | `scoop.platform.fs.Path`、`File`、`OpenOptions`、目录迭代 |
| 同步流和标准流 | `scoop.platform.io`、`ByteSource`、`ByteSink`、`standardOutput` |
| 网络 | `scoop.platform.net` 的地址、DNS、TCP／UDP |
| 线程与同步 | `scoop.platform.concurrent.Thread`、`ThreadAttributes`、`Mutex`、`ConditionVariable` |
| 进程和环境 | `scoop.platform.process`、`scoop.platform.env` |
| 原生内存和系统服务 | `NativeByteBuffer`、`NativeMemory`、系统时钟与随机源 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.1"
```

以下片段使用公开 API：

```scoop
import scoop.platform.fs.Path
import scoop.platform.fs.exists

fun main() {
    val path = Path.fromString(".")
    println(path.exists())
}
```

## 配置线程

`Thread.start { … }` 使用系统默认值。需要调整线程时，向 `Thread.start` 传入可复用的 `ThreadAttributes`。以下示例让系统为线程分配至少 2 MiB 的栈，并请求后台调度。

```scoop
import scoop.platform.concurrent.*

fun main() {
    val settings = threadAttributes {
        name = "indexer"
        stackSize = 2097152L
        priority = ThreadPriority.Background
        onStart { println(currentThreadId().value) }
    }
    Thread.start(settings) { println("ready") }.join()
}
```

- `stackSize` 单位为字节，0 沿用默认值。Windows 设置栈预留量。名称按 UTF-8 计算，Apple 最多 63 字节，Linux 最多 15 字节。过长会报错。
- `ThreadPriority.Default` 保留原生设置，`Normal` 显式请求普通优先级。提高优先级可能需要权限。
- `cpuAffinity = CpuSet.of(2, 3)` 将线程限制在指定的逻辑 CPU 上。应从当前环境允许的编号中选择。Windows 的编号为组号 × 64 加组内序号，每个集合只能包含同一组中的 CPU。Apple 不支持精确绑核，显式请求会抛出 `PlatformException`。
- `onStart` 在新线程上、正文之前运行。`start` 等它执行完才返回，因此回调不能等待创建者取得线程句柄。初始化失败会回收线程并从 `start` 抛出原异常，正文异常由 `join` 观察。

### 定制 POSIX 属性

在 POSIX 目标上，`scoop.platform.native.withPthreadAttributes` 返回带配置回调的新值。下面的函数将栈保护区设为 64 KiB。

```scoop
import scoop.platform.concurrent.ThreadAttributes
import scoop.platform.native.withPthreadAttributes

@Extern(name = "pthread_attr_setguardsize")
private fun setGuardSize(attributes: Ptr<Unit>, bytes: ULong): Int

fun guardedThread(): ThreadAttributes {
    @Unsafe {
        return ThreadAttributes().withPthreadAttributes { attributes ->
            @Unsafe {
                return@withPthreadAttributes setGuardSize(attributes, 65536uL)
            }
        }
    }
}
```

每次启动时，创建者应用常规创建属性后才调用回调，回调可覆盖这些值。指针仅在回调中有效。返回 0 表示成功，非零值按 POSIX 错误码处理。禁止保存、复制、销毁或重新初始化属性，禁止设置自有栈地址或 detached 状态。库负责销毁属性并维护 join 句柄。

## 使用约定

这些入口在调用线程上执行，等待文件、网络或进程时可能阻塞。协程中需要真正挂起的 I/O 时使用 `scoop.asyncio`；仅把同步函数放进挂起函数不会改变它的阻塞行为。

`Path` 与 `OsString` 保留平台路径的表示能力。只有确实需要展示文本时才做字符串转换，I/O 错误按原操作报告。文件、socket、线程和原生内存按各自关闭或等待合同使用。

桌面与移动目标的能力存在差异，具体入口以目标条件和声明为准。Unix、Linux、Windows、macOS 和 iOS 的扩展不能用跨平台接口的名称推测。

## 示例与参考

- [文件与线程示例](examples/README.md)
- [平台库规范](../../../docs/specs/SCOOP-PLATFORM-SPEC.md)
- [操作系统扩展规范](../../../docs/specs/SCOOP-OS-SPEC.md)
- [异步 I/O](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/README.md)
