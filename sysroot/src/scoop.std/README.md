# scoop.std

平台无关的标准基础库，提供集合、序列、文本和字节工具、比较器、随机源、UUID，以及日期与时间值。它通过普通 Scoop 代码实现，适合应用和其他库共用。package 按领域组织，例如 `scoop.collections`、`scoop.text`、`scoop.time` 和 `scoop.datetime`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 集合与排序 | `HashMap`、`LinkedHashMap`、集合扩展、`scoop.comparisons` |
| 惰性处理 | `scoop.sequences` |
| 文本与字节 | `scoop.text`、`scoop.bytes`、`scoop.io.encoding` |
| 结果与随机值 | `scoop.Result`、`scoop.random`、`scoop.uuid` |
| 时间和日历 | `Duration`、`Instant`、`LocalDate`、`LocalTime`、日期周期 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.std" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.collections.*
import scoop.time.Duration

fun main() {
    val scores = HashMap<String, Int>()
    scores["Ada"] = 42
    println(scores["Ada"] ?: 0)
    println(Duration.seconds(2L))
}
```

## 使用约定

Cone 名与 package 名分别表达依赖单位和源码命名空间。依赖 `scoop.std` 后，按需要导入具体领域；无需寻找名为 `scoop.time` 或 `scoop.collections` 的独立 Cone。

日期、时长与随机算法是普通内存计算。系统时钟、系统随机源、文件和网络由 `scoop.platform` 提供。需要密码学随机字节时使用 `scoop.crypto`，不要把可复现的普通 RNG 用于密码学用途。

集合和序列操作沿声明的快照、可变性和惰性求值规则工作；`Clock`／`TimeSource` 是抽象能力，系统取时实现见平台库。

## 示例与参考

- [集合、文本与日期示例](examples/README.md)
- [标准基础库规范](../../../docs/specs/SCOOP-STDLIB-SPEC.md)
- [平台库](../scoop.platform/README.md)
