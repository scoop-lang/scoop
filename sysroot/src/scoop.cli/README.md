# scoop.cli

类型化命令行参数库，将参数声明、解析结果和帮助文本连接到普通 Scoop 类型。支持位置参数、具名选项、flag、重复选项与自定义值解析，适合 executable Cone 的 `main(args)`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 描述参数 | `CliArgument`、`CliOption`、`CliFlag`、`CliArguments<T>` |
| 解析与帮助 | `CliParser<T>`、`CliConfig`、`CliResult<T>` |
| 错误处理 | `CliParseException` |
| 扩展值类型 | 值解析协议和参数 schema |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.cli" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.cli.*

struct Options(@CliArgument(position = 0L, help = "Name") val name: String) {
    @GenerateWith("scoop.cli", ["CliArguments<Options>"])
    companion object : CliArguments<Options>
}

fun main(args: Array<String>) {
    val parser = CliParser(CliConfig("greet", "Print a greeting"), Options.Companion)
    when (parser.parseCommandLine(args)) {
        case CliResult.HelpRequested -> print(parser.help())
        case CliResult.Parsed(val options) -> println(f"Hello, ${options.name}")
    }
}
```

## 使用约定

`parseCommandLine` 接受 `main` 的完整参数数组，按其约定处理程序名。帮助请求是正常的 `CliResult` 分支；非法参数抛 `CliParseException`，应用决定消息写到哪个流以及退出码。

参数能力由显式 companion 和 `@GenerateWith` 声明。默认文本、必填规则、枚举或重复选项按参数 schema 校验，不依靠运行时反射猜测字段。

本库只解析命令行数据。读取进程环境、写标准错误或启动子命令时，另外声明 `scoop.platform` 依赖。

## 示例与参考

- [问候与重复选项示例](examples/README.md)
- [命令行参数规范](../../../docs/specs/SCOOP-SPEC.md#127-独立命令行参数库)
