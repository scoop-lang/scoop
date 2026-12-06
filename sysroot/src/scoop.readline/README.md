# scoop.readline

交互式行编辑库，提供 Emacs／Vi 编辑、历史、补全、提示、语法高亮和多行验证。编辑器移植自 rustyline 19，公开接口使用 Scoop 的资源、异常和 Unicode 索引约定。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 读取与编辑 | `Editor.readLine`、`Editor.start`、`EditingSession` |
| 配置 | `readlineConfig`、`EditMode`、`CompletionType` |
| 历史 | `MemoryHistory`、`FileHistory`、`History`、`PersistentHistory` |
| 扩展回调 | `Completer`、`Hinter`、`Highlighter`、`Validator` |
| 并行输出 | `createExternalPrinter` |
| 输入结束 | `ReadlineEofException`、`ReadlineInterruptedException` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.readline" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.readline.*

fun main() {
    val editor = Editor()
    try {
        println(editor.readLine("> "))
    } catch (end: ReadlineEofException) {
        println("EOF")
    } catch (interrupted: ReadlineInterruptedException) {
        println("Interrupted")
    }
}
```

## 使用约定

公开 cursor 位置按 Unicode 标量计数，移动与删除按完整字素簇执行。文本、分段和终端列宽复用 `scoop.charset` 的固定 Unicode 18 数据。

历史存储和持久化是独立能力：临时历史用 MemoryHistory，文件历史由 FileHistory 显式 load／append／save。文件格式读取 rustyline V1／V2，写出 V2 并保留多行条目。

补全、提示、高亮和验证可独立实现。模糊补全使用同一编辑器；外部 printer 为编辑期间的线程安全输出提供入口。实际交互需要终端，重定向输入使用相应读取合同；终端模式在中断和错误出口恢复。

## 示例与参考

- [历史、Vi、多行与补全示例](examples/README.md)
- [行编辑规范](../../../docs/specs/SCOOP-READLINE-SPEC.md)
- [上游 MIT 许可](LICENSE-rustyline)
