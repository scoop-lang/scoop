# Scoop 配套工具

[scoop-example](https://github.com/scoop-lang/scoop-example) 是用 Scoop 编写的离线示例阅读器。使用 `scoop install scoop:scoop-example` 安装后，运行 `scoop example --list` 浏览主题。

Windows 主驱动使用 `sco.exe`，下文的 `scoop ...` 在 Windows 上对应 `sco ...`。例如 `sco pgo` 运行 `scoop-pgo.exe`，编辑器使用 `scoop-lsp.exe`。macOS／Linux 的命令名保持不变。

[`scoop pgo`](scoop-pgo/README.md) 提供 profiling 训练与反馈构建入口：`instrument` 构建并运行带计数的程序，`optimize` 复用训练设置和数据生成无探针 binary。使用前单独安装所选目标的 profiling 系统库组件；训练数据缺省为 cwd 下的 `target/pgo`。

## Scoop 编程 skill

[scoop-programming](https://github.com/scoop-lang/scoop-programming-skill) 在独立仓库维护，帮助 AI 助手结合 `scoop example`、库声明和 CLI 编写、调试与测试 Scoop 程序。在目标项目中运行以下命令，按提示选择 AI 助手。

```sh
npx skills add scoop-lang/scoop-programming-skill
```

编译器、内置库或配套工具变更后的同步步骤见[标准更新工作流](../docs/scoop-programming/UPDATE-WORKFLOW.md)；面向 AI 的设计指导、示例、API 查询、诊断及语言服务接入改进见[改进计划](../docs/scoop-programming/PLAN.md)。计划中的新增命令与主题在完成实现后才进入 skill 的正式用法。

## 桌面应用打包

[scoop-bundle](https://github.com/scoop-lang/scoop-bundle) 提供 macOS、Linux 和 Windows 的应用打包命令。运行 `scoop install scoop:scoop-bundle` 后，在有 `[tool.bundle]` 配置的项目中执行 `scoop bundle .`。0.1.0 需要先安装 `scoop:scoop-cli-generator`。

## 移动应用

工程工具由独立的 Scoop 仓库维护，模板随可执行文件交付。目标 SDK 和运行时仍由工具链管理。

- [scoop-ios](https://github.com/scoop-lang/scoop-ios) 在 macOS 上通过 `scoop install scoop:scoop-ios` 安装。`scoop ios new counter --group dev.example` 创建可从 Xcode 直接运行的应用。`scoop ios generate` 更新工程，`scoop ios build` 与 `scoop ios run` 使用同一个共享 scheme。
- [scoop-hmos](https://github.com/scoop-lang/scoop-hmos) 通过 `scoop install scoop:scoop-hmos` 安装。`scoop hmos new counter --group dev.example` 创建 ArkTS 计数器，追加 `--template ui` 可选用 Scoop UI。Windows 使用 `sco install` 和 `sco hmos`。

## API 查询

[scoop-api](https://github.com/scoop-lang/scoop-api) 在独立仓库维护。安装 0.1.0 时先运行 `scoop install scoop:scoop-codec-generator`，再运行 `scoop install scoop:scoop-api`。安装后用 `scoop api search` 查找声明，用 `scoop api show` 查看重载、导入路径和源码位置。阅读器直接读取 `scoop doc` 发布的 [JSON 数据](../docs/scoop-doc/API.md)。

## 编辑器工具

终端和 AI Agent 可用 [`scoop-lsp query`](../docs/language-service/CLI.md) 查询当前项目的类型、补全、签名、定义、引用与诊断；`code-actions` 返回可审阅的语法/import 编辑。用 `exports` 获取直接依赖的公开重载，再把返回的具名类型交给 [`members`](../docs/language-service/CLI.md#公开类型与成员) 查询属性、方法及枚举载荷。它们复用同一 LSP 服务器并支持 JSON；编辑应用前须确认查询正文未变。

[Tree-sitter 语法包](tree-sitter-scoop/README.md) 提供 Scoop grammar、高亮、折叠与缩进查询，按[语言规范](../docs/specs/SCOOP-SPEC.md)维护。[VS Code 扩展](https://github.com/scoop-lang/scoop-vscode-extension) 在独立仓库开发、测试和发布。宿主工具链自带 `scoop-lsp`、`scoop-lldb-dap` 和 [LLDB 格式化器](lldb/scoop_lldb.py)。

## 功能约定

编辑器 parser 产生可恢复、可增量更新的语法树。类型检查、名称解析和正式编译诊断
由编译器负责；这份 grammar 不作为编译 pipeline 的输入。未完成的源码仍可使用
已识别部分的高亮、折叠和缩进。LSP 提供诊断、补全、签名、导航、符号、引用、
重命名、选择范围和快速修复，不自动构建项目或准备 sysroot。

高亮查询覆盖声明、类型、参数、成员访问、关键字、运算符、字面量、注解和注释。
普通字符串中的 `$` 保持文本；只有 f-string 中的 `${...}` 解析成表达式。

折叠来自实际的块、列表、跨行字符串和块注释；相邻 import 与行注释可以折叠。
缩进查询标出增加缩进的语法结构、闭合分隔符和需要保持原样的字符串／注释文本。

## 开发

依赖 Node.js 22.18 或更新版本和 C 编译器。Tree-sitter 0.27 的 `build --wasm`
使用 WASI SDK 和 Binaryen，首次构建会自动下载配套版本；也可以用
`TREE_SITTER_WASI_SDK_PATH`、`TREE_SITTER_BINARYEN_PATH` 选择本机安装的工具链。
Tree-sitter CLI、Web runtime 和其他 npm 工具由 lockfile 固定。
`.npmrc` 允许安装固定版本的 Tree-sitter CLI。生成的 C parser、节点描述和 WASM 均为构建产物。

```sh
cd tooling
npm ci
npm run format
npm run lint
npm run build
npm test
```
