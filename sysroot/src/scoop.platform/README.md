# scoop.platform

跨平台的同步操作系统接口，提供文件、目录、进程、线程、锁、内存、时钟与网络。公共类型保留操作系统返回的错误信息和路径表示；平台特有扩展由 `scoop.os.*` 的独立 Cone 提供。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 文件与目录 | `scoop.platform.fs.Path`、`File`、`OpenOptions`、目录迭代 |
| 同步流和标准流 | `scoop.platform.io`、`ByteSource`、`ByteSink`、`standardOutput` |
| 网络 | `scoop.platform.net` 的地址、DNS、TCP／UDP |
| 线程与同步 | `scoop.platform.concurrent.Thread`、`Mutex`、`Condition` |
| 进程和环境 | `scoop.platform.process`、`scoop.platform.env` |
| 原生内存和系统服务 | `NativeByteBuffer`、`NativeMemory`、系统时钟与随机源 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.0"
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

## 使用约定

这些入口在调用线程上执行，等待文件、网络或进程时可能阻塞。协程中需要真正挂起的 I/O 时使用 `scoop.asyncio`；仅把同步函数放进挂起函数不会改变它的阻塞行为。

`Path` 与 `OsString` 保留平台路径的表示能力。只有确实需要展示文本时才做字符串转换，I/O 错误按原操作报告。文件、socket、线程和原生内存按各自关闭或等待合同使用。

桌面与移动目标的能力存在差异，具体入口以目标条件和声明为准。Unix、Linux、Windows、macOS 和 iOS 的扩展不能用跨平台接口的名称推测。

## 示例与参考

- [文件与线程示例](examples/README.md)
- [平台库规范](../../../docs/specs/SCOOP-PLATFORM-SPEC.md)
- [操作系统扩展规范](../../../docs/specs/SCOOP-OS-SPEC.md)
- [异步 I/O](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/README.md)
