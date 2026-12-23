# 为 Scoop 外部命令提供补全

用户在 [Shell 中加载一次补全脚本](../../README.md#shell-补全)，驱动就能发现已安装的 `scoop-*` 命令。下面的 `scoop demo` 让同一个选项声明负责帮助、解析和补全。输入 `scoop demo --mode=T` 后按 Tab，会补成 `scoop demo --mode=Thorough`。

## 准备项目

在空目录中创建 `Cone.toml`。安装时，`subcommand` 让生成的程序进入 `$SCOOP_HOME/commands`，默认位于 `~/.scoop/commands`。

```toml
schema = 1

[cone]
group = "demo"
name = "scoop-demo"
version = "0.1.0"
kind = "executable"

[tool.install]
subcommand = "demo"

[dependencies]
"scoop:scoop.cli" = "0.1.4"
"scoop:scoop.std" = "0.1.0"

[build-dependencies]
"scoop:scoop-cli-generator" = "0.1.0"
```

将下面的代码写入 `src/main.scoop`。Scoop 的 `main` 在 `args[0L]` 收到程序名。先识别补全请求，再进入普通命令路径。这个例子的候选只有固定的选项名和枚举名，可以逐行输出。

```scoop
package demo

import scoop.cli.*
import scoop.text.startsWith

private enum Mode {
    Fast, Thorough
}

private struct Options(val mode: Mode = Mode.Fast) {
    @GenerateWith("scoop.cli", ["CliArguments<Options>"])
    companion object : CliArguments<Options>
}

fun main(args: Array<String>): Int {
    val parser = CliParser(CliConfig("scoop demo"), Options.Companion)
    if (args.size > 1L && args[1L] == "--_complete") {
        if (args.size < 5L || args[2L] != "v1") return 2
        if (!args[3L].startsWith("p") || !args[4L].startsWith("s")) return 2
        for (i in 5L until args.size)
            if (!args[i].startsWith("w")) return 2
        val before = Array<String>(args.size - 5L) { i ->
            val word = args[i + 5L]
            word.slice(1L, word.charLength)
        }
        val prefix = args[3L].slice(1L, args[3L].charLength)
        val suffix = args[4L].slice(1L, args[4L].charLength)
        val result = parser.completions().complete(CliCompletionRequest(before, prefix, suffix))
        println("v1")
        for (item in result.items)
            println(result.keep + item.text)
        return 0
    }
    when (parser.parseCommandLine(args)) {
        case CliResult.HelpRequested -> print(parser.help())
        case CliResult.Parsed(val options) ->
            println(if (options.mode == Mode.Fast) "fast" else "thorough")
    }
    return 0
}
```

## 验证

在项目目录执行以下命令，Windows 将 `scoop` 换成 `sco`。

```sh
scoop install --path .
scoop --_complete v1 p--mode=T s wdemo
scoop --_complete v1 pT sugh wdemo w--mode
scoop demo --mode=Thorough
```

两次查询的第一行都是 `v1`，下一行分别以 `--mode=Thorough` 和 `Thorough` 开头。第二次查询模拟光标左边是 `T`、右边是 `ugh` 的情况。最后一条命令走普通参数解析，输出 `thorough`。试用后可用 `scoop uninstall demo:scoop-demo` 移除这个示例。

## 其他语言和动态候选

驱动只在命令名已经输入完整后启动对应工具，并去掉自己的选项和命令名。例如第一条查询实际调用 `scoop-demo --_complete v1 p--mode=T s`。每个字段是单独的参数，空前缀、空后缀和空的已提交参数分别写作 `p`、`s`、`w`。

响应使用 UTF-8。候选写出完整的替换词，可在制表符后附一行说明。动态候选需过滤控制字符，保留路径中的空格，目录名以路径分隔符结尾。由 Shell 处理引号与转义。无候选时只输出 `v1`。遇到不支持的版本或字段错误，返回非零退出码。详见[驱动协议](../specs/SCOOP-IMPL-SPEC.md#27-scoop-与-single-cone-scoopc)和 [scoop.cli 补全接口](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.cli#参数补全)。
