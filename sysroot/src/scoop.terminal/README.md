# scoop.terminal

终端命令、样式、输入协议与同步平台集成库。提供光标和屏幕操作、颜色、属性、按键／鼠标事件、raw mode 与终端查询，兼容基线为 crossterm 0.29。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 输出命令 | `Command`、`Print`、`queue`、`execute` |
| 文字样式 | `scoop.terminal.style.ContentStyle`、`Color`、`Attribute` |
| 光标与屏幕 | 光标移动、清屏、备用屏幕与尺寸操作 |
| 输入协议 | `InputParser`、键盘／鼠标／粘贴事件 |
| 终端会话 | 同步 TTY、raw mode 和查询 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.0"
"scoop:scoop.terminal" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.platform.io.standardOutput
import scoop.terminal.*
import scoop.terminal.style.*

fun main() {
    val heading = ContentStyle(foregroundColor = Some(Color.Green)).withAttribute(Attribute.Bold)
    standardOutput.execute(heading.apply("Scoop terminal"), Print("\n"))
}
```

## 使用约定

命令输出和输入解析可分别使用；交互式 TTY 功能需要实际终端，重定向流不一定支持相同能力。应用按会话合同恢复 raw mode、屏幕和输入设置。

输入协议保留键、修饰键、鼠标和粘贴等事件，不把每个收到的字节直接视作文字。上游终端命令和协议的 MIT 许可随本库保留。

按键 parser 的 Uppercase 分类使用其固定 Unicode 17 数据；这与 `scoop.charset` 的 Unicode 18 文本分段和列宽用途不同。异步终端会话见 `scoop.terminal.asyncio`，完整行编辑见 `scoop.readline`。

## 示例与参考

- [样式与输入解析示例](examples/README.md)
- [终端规范](../../../docs/specs/SCOOP-TERMINAL-SPEC.md)
- [异步终端](../scoop.terminal.asyncio/README.md)
- [终端命令来源许可](LICENSE-crossterm)
