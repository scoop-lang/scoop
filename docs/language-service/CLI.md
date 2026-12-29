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

hover 包含当前位置可确定的类型、签名和文档；signature 针对调用参数位置。completion 使用实际接收者、可见性和约束。type-definition、implementation 分别查询类型定义和实现。super-declarations 从方法或属性的声明名称查询最近的上级声明。symbols 与 workspace-symbols 检索当前文档/工作区源码声明，不宣称已经检索全部已安装库；按公开路径发现依赖 API 可用 exports 和 members，跨库文档检索可用文档查询。

当前源码的函数悬浮提示保留 `using` 前缀、效应行参数和显式行，调用参数提示显示该函数的显式行后缀。导入函数的悬浮提示在签名下方显示 HIR 发布的契约。`Published call` 表示立即调用的效应，`argument 1` 和 `result` 分别表示参数和返回值的潜在调用效应。`E1` 等编号在同一契约内指代相同行参数，`Ω` 表示没有更窄的上界。编辑中的局部声明可能还没有完整正文推导结果。另见[静态效应与任务绑定](../specs/SCOOP-SPEC.md#83-静态效应与任务绑定)。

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
| `typeParameters`、`contextParameters` | 泛型形参的 `name`、零基 `index`、是否属于宿主的 `owner`、表示种类 `kind`。`using` 参数含可空名称与效应应用类型 |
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

## 公开类型与成员

`scoop/members` 从消费文件的锁定依赖中查询类型。可用 `--name` 查公开路径，也可将 `exports` 或 `members` 返回的具名类型传给 `--type`，从函数结果、回调接收者、成员参数、属性或枚举载荷继续查询。下面的例子使用[回归项目](../../tests/fixtures/lsp/exports/project)，在它的副本目录下运行。

```sh
scoop-lsp query members facade/src/api.scoop --project facade --format json \
  --provider test:scores:1.0.0 --name test.model.Options --name test.model.Event

receiver=$(scoop-lsp query exports facade/src/api.scoop --project facade --format json \
  --provider test:scores:1.0.0 --name test.model.configure |
  jq -ce 'select(.status == "ok") | .result.items[0].candidates[0].parameters[0].type.receiver')

scoop-lsp query members facade/src/api.scoop --project facade --format json \
  --provider test:scores:1.0.0 --type "$receiver" --include-extensions
```

第二次成员查询的接收者为 `Options<Int>`。`selected` 同时有一个可写属性和两个方法重载。继承的 `map<R>` 的回调参数是 `(Pair<Int>) -> R`，`R` 仍由方法绑定。`count` 具有私有 setter，对消费方只读。`Options` 的内部构造器不会出现在结果中。

### 请求

检查 `capabilities.experimental.scoopMembers.schema` 是否为 1。CLI 外层 schema 为 2。LSP 方法 `scoop/members` 使用下面的参数。

| LSP 参数 | CLI | 含义 |
| --- | --- | --- |
| `textDocument`、`provider` | 文件、`--provider` | 与 `exports` 相同的消费文件和锁定直接依赖坐标 |
| `names` | `--name` | 完整的公开类型路径数组，包括嵌套类型和别名 |
| `types` | `--type` | 数组元素可用完整的 `nominal` 对象或其 `declaration`。CLI 也接受 `type:ID` 和 `genericType:ID` |
| `package` | `--package` | 精确枚举一个包。空串代表根包。与 `names` 和 `types` 互斥。三项均省略时枚举提供方公开包下的类型 |
| `memberNames` | `--member` | 精确筛选成员名称，保留同名异种成员和全部重载。用 `constructor` 选择构造器。筛选无匹配时保留已找到的类型 |
| `includeExtensions` | `--include-extensions` | 按接收者约束筛选同一提供方的公开扩展，默认关闭 |

数组参数对应的 CLI 选项可重复。`items` 先按 `names` 顺序、再按 `types` 顺序返回。按路径的项有 `path`，按身份的项有 `declaration`。每项包含 `candidates`。未导出、不可见、无关或已过期的身份没有候选。全空时 CLI 返回 `empty`。无效的 ID 格式、实参数量或请求组合会报参数错误。依赖或语义分析失败沿用 `exports` 的诊断和错误约定。

查身份时仅沿选定提供方的公开绑定和公开签名继续，包括重导出和传递类型。类型实参还可引用消费方能直接导入的其他公开类型。只使用 `kind` 和持久 ID 解析声明，展示路径、来源坐标和类型名称不参与查找。仅传 `declaration` 或省略 `arguments` 时查询原声明。传 `arguments` 时，按前述递归类型结构实例化。若实参仍引用外层自由形参，`typeParameters[].inputIndex` 指回输入签名的序号，返回类型中的 `index` 使用本次结果的局部序号。直接传入类型对象无法还原外层作用域的全部约束，生成的调用仍需交给普通编译流程检查。

### 类型候选

| 字段 | 含义 |
| --- | --- |
| `type`、`typeParameters`、`declaration` | 展开的类型、当前可用形参与具名声明身份。形参包括种类、上界、排除接口和是否需要伴生对象 |
| `routes`、`alias` | 按路径查询时保留重导出链。按身份查询不推断导入路径。别名单列身份和来源，函数等非具名别名仍可读取展开类型 |
| `modality`、`supertypes`、`companion`、`nestedTypes` | 继承属性、直接父类型、公开伴生对象的实际类型、公开嵌套类型名及身份 |
| `properties` | 类型、`readable`、`writable`、getter 和可见的 setter。不可写时 `setter` 为 null。计算属性与存储属性均可查询 |
| `methods` | 方法的源码调用签名，沿用 `exports` 的参数、上下文、挂起和安全字段。`releaseCallability.requiredTypes` 在 noTransition 时给出替换后的类型 |
| `constructors` | 此类型公开的主、次和变体构造器。保留参数调用方式、构造结果及变体身份 |
| `fields` | 直接声明的数据字段。排除属性背后的存储、委托和编译器合成字段 |
| `variants`、`integralType` | 变体按声明顺序给出身份、名称、形式、关联字段和整数值。整数值为十进制字符串，避免 JavaScript 丢失精度 |
| `extensions` | 显式开启时返回可导入的扩展函数和扩展属性。`path` 可用于导入，保留原声明的泛型签名。候选不代表已经导入或最终重载决议 |
| `declaringCone`、`location`、`documentation`、`annotations` | 原声明方、位置、Markdown 文档和声明注解。无源码时位置和文档可为 null。注解使用接口中保留的静态值，含默认参数 |

方法和属性按正常接收者查找，`owner` 指向实际声明类型，`inherited` 标记继承。被覆盖的实现不会因为遍历父类型再次出现。以声明种类和 ID 区分重载，递归遍历时还要考虑实际类型参数并处理循环引用。不同请求之间可能发生编辑或目标切换，批量查询可共享一次快照。

**生成器建议复用一个 `scoop-lsp --stdio` 进程。** 单次 CLI 会启动新进程并重新分析项目。连续生成时，在同一会话内先请求 `scoop/exports`，再将每一轮新发现的具名类型合并为一个 `scoop/members` 请求。切换目标、锁图或消费源码版本后，重新确认入口签名。

## 位置、结果与失败

- `--line` 与 `--column` 从 1 开始，默认列以 Unicode 标量计数（utf-32），不是字节或字素簇；LF、CRLF、CR 的分行沿用 LSP。编辑器提供 UTF-16 位置时显式选择 utf-16 并将其零基行列各加 1。
- JSON 为 `schema: 2, kind: "query"`，包含 query、status、positionEncoding、rangeBase、result、diagnostics 和 messages。result 保留原 LSP 数据，rangeBase 为 0；diagnostics 保留 URI、版本及对应诊断；code 使用统一规则编号，data 保留递归原因、附注、建议及导入修复路径。文本格式显示声明/文档与一基位置。
- status 为 ok 时取得正常结果；empty 表示没有匹配；partial 表示本次工作区或正文存在错误诊断，或服务器报告了分析问题，仍返回已确定的信息。普通源码 warning 不将结果标记为 partial。不要仅因退出码 0 就假定源码能够完整编译。
- 查询成功（包括 empty/partial）退出 0。无法读取输入、启动/通信失败或 LSP 请求失败退出 1，用法错误退出 2；失败不发布部分 stdout，stderr 按所选格式报告错误。实际构建/编译验收继续使用 `scoop check/build/test`。

客户端发送 initialize/initialized，必要时发送 didOpen，再执行查询。diagnostics 使用已有 publishDiagnostics；文档查询等待同一版本的诊断，防止将缺失项目误报为“没有类型”。读取服务器通知和响应使用已有 lsp-server 协议实现。结束时发送 shutdown/exit 并回收自己启动的子进程，异常路径也释放管道与进程。

缺少 lock 时由现有 PM 解析入口初始化，`auto` 初始化生产图。已有 lock 时离线取得已锁定的依赖 metadata，需补充测试图时可运行 `scoop pm resolve --purpose test`。缺失源码、目标库或无效配置会以实际诊断说明。

以父 Cone 作为 `--project` 查询 `[[examples]]` 或 `[[test-cones]]` 内的文件时，`auto` 会按打开文件的角色补齐该子项目缺少的生产或测试图。
