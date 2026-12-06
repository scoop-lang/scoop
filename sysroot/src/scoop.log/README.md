# scoop.log

日志门面库，供普通库创建具名 Logger，由应用选择 LogProvider。默认 provider 丢弃记录，官方同步标准流实现由 `scoop.log.console` 提供。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 记录日志 | `Logger` 的 trace／debug／info／warn／error |
| 选择实现 | `Log.setProvider`、`Log.flush` |
| 自定义实现 | `LogProvider.isEnabled`、`emit`、`flush` |
| 记录数据 | `LogRecord`、`LogLevel`、`SourceLocation` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.log" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.log.*

private val log = Logger("app.worker")

fun process(id: Long) {
    log.debug { f"processing ${id}" }
    log.info("ready")
}
```

## 使用约定

消息闭包只在级别过滤通过后求值一次；字符串实参在调用前求值。入口保存业务调用处的位置，自定义包装应显式向下转发 SourceLocation。

闭包构造消息失败时记录保留 messageFailure；provider 失败时尝试写 stderr 的固定 fallback，不把输出异常抛回业务。直接调用 provider 方法时则由调用者处理其错误。

provider 可被并发调用，实现负责共享状态。setProvider 返回旧实现，不自动 flush、close 或等待它的在途调用；应用管理资源型 provider 的生命周期。

## 示例与参考

- [自定义 provider 与失败处理示例](examples/README.md)
- [日志规范](../../../docs/specs/SCOOP-LOG-SPEC.md)
- [标准流 provider](../scoop.log.console/README.md)
