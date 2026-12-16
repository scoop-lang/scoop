# Scoop 配套工具

[scoop-example](scoop-example/README.md) 是独立的 `scoop example` 阅读器，按主题提供完整程序与说明，使用自己的 Cargo 项目和测试。[scoop-programming](scoop-programming/SKILL.md) 是面向 AI 的 Scoop 编程 skill，组合示例、库文档及 CLI 完成程序开发与验证。

Windows 主驱动使用 `sco.exe`，下文的 `scoop ...` 在 Windows 上对应 `sco ...`。例如 `sco example` 仍运行 `scoop-example.exe`；编辑器继续使用 `scoop-lsp.exe`。macOS／Linux 的命令名保持不变。

[`scoop pgo`](scoop-pgo/README.md) 提供 profiling 训练与反馈构建入口：`instrument` 构建并运行带计数的程序，`optimize` 复用训练设置和数据生成无探针 binary。使用前单独安装所选目标的 profiling 系统库组件；训练数据缺省为 cwd 下的 `target/pgo`。

## Scoop 编程 skill

`scoop-programming/` 包含 `SKILL.md`、`agents/openai.yaml` 和按需阅读的 `references/`，用于编写、修改、调试和测试 Scoop 程序，不用于同名 Windows 包管理器。内容覆盖示例查询与文件还原、语言差异、库 API 查找、Cone 依赖、格式化、检查、构建、测试及运行；完整示例仍由配套 `scoop example` 提供，不在 skill 中另存副本。

skill 独立于发行版维护。可向 AI 提供 `SKILL.md`，或按所用工具的方式添加整个目录，保留相对引用。

维护 skill 时同步核对当前 CLI 帮助、示例和库声明，在临时工作目录用配套工具实际编译、运行涉及的写法。修改 Python 后先按 [scripts 说明](../scripts/README.md) 执行格式化与 lint。

编译器、内置库或配套工具变更后的同步步骤见[标准更新工作流](../docs/scoop-programming/UPDATE-WORKFLOW.md)；面向 AI 的设计指导、示例、API 查询、诊断及语言服务接入改进见[改进计划](../docs/scoop-programming/PLAN.md)。计划中的新增命令与主题在完成实现后才进入 skill 的正式用法。

## iOS 应用

在 macOS 上，`scoop ios new counter --group dev.example` 创建可从 Xcode 直接运行的应用。`scoop ios generate` 更新工程，`scoop ios build` 与 `scoop ios run` 使用同一个共享 scheme。[scoop-ios 使用说明](scoop-ios/README.md)

## API 查询

[`scoop api search/show`](../docs/scoop-doc/API.md) 通过 `compiler/api` 的独立命令读取 `scoop doc` 发布的 JSON，提供完整声明、receiver、约束、访问器、导入路径、文档与源码位置。安装根与应用目标必须对应；查询不构建或安装资源。开发安装见 [scripts](../scripts/README.md)。

## 编辑器工具

终端和 AI Agent 可用 [`scoop-lsp query`](../docs/language-service/CLI.md) 查询当前项目的类型、补全、签名、定义、引用与诊断；`code-actions` 返回可审阅的语法/import 编辑。它们复用同一 LSP 服务器并支持 JSON；编辑应用前须确认查询正文未变。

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
