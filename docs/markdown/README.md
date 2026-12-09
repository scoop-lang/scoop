# Markdown API 导航

Markdown 是普通内置 Scoop 库。文档处理依赖 `scoop:scoop.markdown:0.1.0`，窗口显示与编辑另依赖 `scoop:scoop.ui.markdown:0.1.0`；普通应用使用已准备的系统库。

| 任务 | 入口与材料 |
| --- | --- |
| 解析与源码映射 | `MarkdownDocument`、`MarkdownSnapshot`、`MarkdownSyntax`；[文档库说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/README.md) |
| 编辑事务与生成 | `MarkdownChange`、行内／跨块内容和结构 DSL；[无 UI 示例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/examples/source/README.md) |
| HTML 导入／输出 | `importMarkdownHtml`、`ParsedMarkdown.toHtml`／`writeHtmlTo`；文档库 API 注释与示例 |
| 源码、预览、富文本与双栏 | `markdownSourceEditor`、`markdownPreview`、`markdownRichEditor`、`markdownEditor`；[组件配置与生命周期](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.markdown/README.md) |
| 主题与输入资格 | 视图配置 DSL、`markdownSourceStyle`／`markdownPreviewStyle`、`enabled`／`readOnly`、`ComponentSemantics`；组件文档 |
| 独立工具与自建 UI | 查找、导航、大纲、折叠、格式与块工具 View；`MarkdownEditorViewState` 的公开命令与稳定焦点 |
| 扩展与图像 | `MarkdownExtensionPresenter`、`MarkdownImageRenderer`、`MarkdownImageController`；[图像与扩展说明](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.markdown/IMAGES.md) |
| 自绘 Element | `MarkdownSourceHost`、`MarkdownPreviewHost`、`MarkdownRichHost`；`update` 返回失效类型，调用方管理 measurement／LayoutResult 所有权 |
| 写作应用 | [Markdown editor](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.markdown/examples/editor/README.md)，使用居中正文、按需大纲与格式工具 |
| 正确性与性能 | [UI 规范](../specs/SCOOP-UI-MARKDOWN-SPEC.md)、[交互验证](../ui/markdown/INTERACTIONS.md)、[性能记录](../ui/markdown/PERFORMANCE.md) |

所有位置使用原文稿的 UTF-8 字节坐标。保持 editor、ViewState、parser 和其他控制器稳定，用显式 ViewKey 标识会移动的正文子树。视图借用模型；自绘宿主管理自身资源。配置块只创建描述，挂载才启动后台解析与原生输入。

公开声明、参数、所有权及行为边界通过 `scoop doc` 生成，并由 `scoop api` 查询。示例和测试继续使用真实源码与工具；不通过隐藏输入来验证缓存复用。
