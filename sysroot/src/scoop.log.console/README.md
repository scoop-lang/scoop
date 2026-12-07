# scoop.log.console

同步标准流日志 provider，默认向 stderr 输出 Info 及以上记录。应用可以选择流、级别、时钟和格式，依赖库继续只使用 `scoop.log` 门面。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 创建 provider | `ConsoleLogProvider` |
| 输出与过滤 | `ConsoleStream`、`LogLevel` |
| 自定义格式 | `format(LogRecord, Instant)` 回调 |
| 发布与刷新 | `Log.setProvider`、`Log.flush` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.log" = "0.1.0"
"scoop:scoop.log.console" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.log.*
import scoop.log.console.*

fun main() {
    Log.setProvider(ConsoleLogProvider(minLevel = LogLevel.Debug))
    val log = Logger("app")
    log.info { "ready" }
    Log.flush()
}
```

## 使用约定

默认格式包含 UTC 时间、级别、分类和正文；有业务异常时追加摘要。format 返回正文，provider 统一补一个 LF，并保留正文自身的换行和 Unicode。

取时与格式回调在输出锁外执行，可被多个线程同时调用。多个本库 provider 写同一流时，锁覆盖完整记录与短写循环。

输出借用 stdout／stderr，不关闭描述符。慢输出会阻塞调用线程；通过日志门面调用时，取时、格式和写出失败进入门面的 fallback 处理。

## 示例与参考

- [级别、格式与配置示例](examples/README.md)
- [日志规范](../../../docs/specs/SCOOP-LOG-SPEC.md)
- [日志门面](../scoop.log/README.md)
