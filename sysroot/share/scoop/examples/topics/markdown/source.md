## 运行

保存完整 Cone 后运行：

```sh
scoop run --release .
scoop run --release . -- input.md expanded.md
```

不传应用参数时演示标题事务；传两个文件名时显式读取、展开 mdBook include 并写出派生文稿。文件操作由示例的 resolver 管理。

## 预期结果

默认程序先输出旧快照中的 `# Notes`，再输出分隔线和改名后的 `# Updated notes`，正文中的 Markdown 格式保持原样。之前取得的快照仍可读取。

## 关键说明

MarkdownPosition／MarkdownRange 使用源码 UTF-8 字节位置，端点须为 Unicode scalar 边界。文稿保留原字节；解析与结构编辑绑定不可变快照，准备的修改只向相应文稿发布。

库是普通系统依赖，`Cone.toml` 声明 `scoop:scoop.markdown = 0.1.0`，应用使用已准备的预编译库。持续处理文件时复用 MarkdownProcessingSession，保持实际文件和工具存在；版本未变时直接复用结果。

原生显示与编辑另依赖 scoop.ui.markdown。保持 editor、ViewState、parser 和字体稳定，使用 `markdownEditor(view, parser) { ... }` 配置可选参数，视图关闭自己的资源并借用模型。完整源码／预览／写作示例和生命周期说明位于该库的 README 与 examples。

## 常见误用

字符数和屏幕坐标不能代替源码字节位置。旧 ParsedMarkdown 的节点与范围不能直接用于修改新快照；只读视图也不会锁定调用方拥有的文稿。
