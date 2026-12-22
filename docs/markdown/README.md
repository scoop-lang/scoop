# Markdown API 导航

Markdown 是普通内置 Scoop 库。文档处理依赖 `scoop:scoop.markdown:0.1.0`，窗口显示与编辑另依赖 `scoop:scoop.ui.markdown:0.1.0`；普通应用使用已准备的系统库。

| 任务 | 入口与材料 |
| --- | --- |
| 解析与源码映射 | `MarkdownDocument`、`MarkdownSnapshot`、`MarkdownSyntax`；[文档库说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/README.md) |
| 编辑事务与生成 | `MarkdownChange`、行内／跨块内容和结构 DSL；[无 UI 示例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/examples/source/README.md) |
| HTML 导入／输出 | `importMarkdownHtml`、`ParsedMarkdown.toHtml`／`writeHtmlTo`；文档库 API 注释与示例 |
| 窗口显示与编辑 | [编辑器 API、交互验证和性能记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/markdown/README.md) |

所有位置使用原文稿的 UTF-8 字节坐标。

公开声明、参数、所有权及行为边界通过 `scoop doc` 生成，并由 `scoop api` 查询。示例和测试继续使用真实源码与工具；不通过隐藏输入来验证缓存复用。
