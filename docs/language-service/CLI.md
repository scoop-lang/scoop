# 语言服务命令行查询

`scoop-lsp query` 将一次查询交给同一可执行文件的 `--stdio` 服务器。它复用已有 workspace、前端、诊断与 LSP 结果，不构建应用、准备 sysroot 或创建另一套类型判断。原有无参数/`--stdio` 启动方式保持不变。

## 查询

在含 Cone.toml 的项目或 workspace 目录中运行，文件路径相对当前目录；`--project` 可选择另一个项目目录或 Cone.toml。所选工具链须具有配套 PM 和目标库。库查找相关路径选项相对当前目录；查询不把单文件模式的 `//! dep:` 当成 Cone 依赖。

```sh
scoop-lsp query hover src/main.scoop --line 8 --column 12
scoop-lsp query signature src/main.scoop --line 8 --column 20 --format json
scoop-lsp query completion src/main.scoop --line 9 --column 10 --purpose test --format json
scoop-lsp query definition src/main.scoop --line 8 --column 12
scoop-lsp query super-declarations src/main.scoop --line 8 --column 12
scoop-lsp query references src/main.scoop --line 8 --column 12
scoop-lsp query symbols src/main.scoop
scoop-lsp query workspace-symbols Greeting
scoop-lsp query diagnostics src/main.scoop --format json
scoop-lsp query code-actions src/main.scoop --line 8 --column 12 --format json
scoop-lsp query capabilities --format json
```

hover 包含当前位置可确定的类型、签名和文档；signature 针对调用参数位置。completion 使用实际接收者、可见性和约束。type-definition、implementation 分别查询类型定义和实现。super-declarations 从方法或属性的声明名称查询最近的上级声明。symbols 与 workspace-symbols 检索当前文档/工作区源码声明，不宣称已经检索全部已安装库；按名字发现尚未使用的库 API 由文档查询负责。

code-actions 查询该位置的 quickfix，返回已展开的普通 LSP WorkspaceEdit。目前包括已有的语法插入，以及诊断给出的 import 候选。导入来源是当前 Cone 和直接依赖的公开命名空间；接收者类型和约束使用前端已有求解器。多个合法路径分别返回，不替调用方选一个。缺少依赖、私有声明、歧义路径或会与已有绑定冲突的路径不生成导入编辑。候选不等于完整的 API 检索结果，也不保证加入 import 后其他类型错误自动消失。

共用选项为 `--project`、`--sysroot`、`--target`、`--purpose auto|production|test`、`--package-manager`、`--package-cache-dir`、`--cone-path`、`--lockfile`、`--position-encoding utf-8|utf-16|utf-32` 以及 `--format text|json`。默认 `auto` 加载各成员在当前目标下已有的锁定图，生产源码优先使用所属成员的生产图，测试源码使用测试图。capabilities 报告实际服务器能力，不加载项目。

文档查询可加 `--stdin`，将 stdin 的完整 UTF-8 正文作为该文件的编辑 buffer；文件名仍用于确定项目归属和位置，正文不写回磁盘。每次 CLI 调用建立新会话，使用当前磁盘/显式 buffer；不复用上一次 CLI 的旧快照。引用与定义继续通过原有 typed 实体和源码映射查询。

code-actions 的编辑附带本次 buffer 版本 1；它不是磁盘文件的持久版本号。CLI 返回编辑后就结束会话，不提供后续 resolve，也不应用修改。调用方先确认文件仍与查询正文相同，审阅编辑后按返回的位置编码应用，再执行 `scoop check`。长期 LSP 会话仍支持 codeAction/resolve：源码或分析上下文变化后，旧 import 动作返回 ContentModified。

## 公开函数与重载

生成绑定时，用消费项目的一个源文件确定 Cone 和锁图。文件可以只有包声明。指定直接依赖的精确坐标，使用生产目的和将要构建的目标。

```sh
scoop-lsp query exports glue/src/bridge.scoop --project glue --purpose production \
  --target aarch64-apple-darwin --provider dev.acme:scores:0.1.0 \
  --name dev.acme.scores.add --name dev.acme.scores.score --format json
```

- 每个 `--name` 是一个完整的公开导入路径，按原顺序返回，包括重复项。仅查值命名空间里的函数和泛型函数。无匹配、非公开或只有其他种类的实体时，该项的 `candidates` 为空。
- 省略所有 `--name` 时枚举该提供方各包直接公开的函数组，含重导出。可用 `--package dev.acme.scores` 限定一个包，不含子包。枚举不递归遍历类型的静态命名空间。路径的各段使用规范标识符。
- 服务器能力为 `capabilities.experimental.scoopExports.schema = 1`。请求方法为 `scoop/exports`，参数为 `textDocument: {uri}`、`provider`、可选字符串数组 `names` 或可选字符串 `package`。CLI 沿用外层 schema 2。直接读取 LSP 响应时从下面的 result 层开始。

| result 字段 | 含义 |
| --- | --- |
| `schema`、`consumer`、`provider`、`target` | 结果版本 1、消费方与提供方的完整坐标、实际目标 triple |
| `items[]` | `path` 是公开路径，`candidates[]` 为按实体身份去重的重载组 |
| 候选的 `kind`、`id`、`name`、`declaringCone` | `function` 或 `genericFunction`、持久 ID、原声明名、原声明方。使用种类与 ID 识别实体 |
| `owner`、`routes`、`location` | 归属种类为 `topLevel`、`extension` 或带声明身份的 `nominal`。每条路径按从提供方到声明方的顺序列出各跳的 `cone`、绑定 `id`、`package` 和 `name`。无可定位源码时位置为 null |
| `suspend`、`receiver`、`parameters`、`result` | 源码挂起效果、可空的接收者字段、顺序参数和返回类型。参数有 `name`、`type` 和 `calling`，后者为 `required`、`default` 或 `vararg`。变长参数另有 `elementType` 和 `omission`（emptyArray 或 default） |
| `typeParameters`、`contextParameters` | 泛型形参的 `name`、零基 `index`、是否属于宿主的 `owner`、表示种类 `kind`。上下文参数含可空名称与类型 |
| `safety`、`releaseCallability` | safe 或 unsafe。后者表示 Release 调用契约，种类为 unavailable 或 noTransition，noTransition 的 requirements 引用泛型参数序号 |

类型按 `kind` 递归描述。别名展开，`Int?` 体现为 core 的 `Option<Int>`。普通和挂起回调都用 `function`，每一层各自给出挂起效果。

| kind | 额外字段 |
| --- | --- |
| `unit`、`any` | 无 |
| `nominal` | `declaration: {kind, id}`（type 或 genericType）、`cone`、`core`、`category`、可用的源码路径段 `path`、`arguments` |
| `tuple`、`pointer` | 分别为 `elements`、`pointee` |
| `function`、`nativeFunctionPointer`、`gcLeafNativeFunctionPointer` | `suspend`、`receiver`、参数类型数组 `parameters`、`result` |
| `parameter`、`companion` | 所引用形参或宿主形参的 `index` 与 `name` |

全部零候选时 CLI 状态为 `empty`，仍保留显式请求的各组。存在错误诊断的 `partial` 响应不可直接用于生成。提供方未锁为直接依赖、项目不可用或签名无法还原时请求失败，CLI 退出 1，JSON 错误写到 stderr。有项目诊断时 `error.diagnostics` 附带原编号和位置。客户端仍需用普通编译流程检查生成的具体调用。

## 位置、结果与失败

- `--line` 与 `--column` 从 1 开始，默认列以 Unicode 标量计数（utf-32），不是字节或字素簇；LF、CRLF、CR 的分行沿用 LSP。编辑器提供 UTF-16 位置时显式选择 utf-16 并将其零基行列各加 1。
- JSON 为 `schema: 2, kind: "query"`，包含 query、status、positionEncoding、rangeBase、result、diagnostics 和 messages。result 保留原 LSP 数据，rangeBase 为 0；diagnostics 保留 URI、版本及对应诊断；code 使用统一规则编号，data 保留递归原因、附注、建议及导入修复路径。文本格式显示声明/文档与一基位置。
- status 为 ok 时取得正常结果；empty 表示没有匹配；partial 表示本次工作区或正文存在错误诊断，或服务器报告了分析问题，仍返回已确定的信息。普通源码 warning 不将结果标记为 partial。不要仅因退出码 0 就假定源码能够完整编译。
- 查询成功（包括 empty/partial）退出 0。无法读取输入、启动/通信失败或 LSP 请求失败退出 1，用法错误退出 2；失败不发布部分 stdout，stderr 按所选格式报告错误。实际构建/编译验收继续使用 `scoop check/build/test`。

客户端发送 initialize/initialized，必要时发送 didOpen，再执行查询。diagnostics 使用已有 publishDiagnostics；文档查询等待同一版本的诊断，防止将缺失项目误报为“没有类型”。读取服务器通知和响应使用已有 lsp-server 协议实现。结束时发送 shutdown/exit 并回收自己启动的子进程，异常路径也释放管道与进程。

缺少 lock 时由现有 PM 解析入口初始化，`auto` 初始化生产图。已有 lock 时离线取得已锁定的依赖 metadata，需补充测试图时可运行 `scoop pm resolve --purpose test`。缺失源码、目标库或无效配置会以实际诊断说明。

以父 Cone 作为 `--project` 查询 `[[examples]]` 或 `[[test-cones]]` 内的文件时，`auto` 会按打开文件的角色补齐该子项目缺少的生产或测试图。
