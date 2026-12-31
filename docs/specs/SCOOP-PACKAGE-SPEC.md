# Scoop 包管理规范

M63 的本地包管理和静态 registry 消费已完成。2026-12-09 的格式 2 扩展支持源码打包、按 triple 分发静态库和增量发布。完成范围见[实施记录](../package-manager/PROGRESS.md)。Swift 原生库第一阶段的实现及目标验收见 [Swift 实施记录](../swift-libraries/PROGRESS.md)。

本规范规定独立 `scoop-pm` 的 workspace、依赖来源、版本解析、`Cone.lock`、源码 registry 及其与构建 driver 的接口。实现步骤与设计取舍见[包管理设计](../package-manager/DESIGN.md)，调度、编译和链接继续遵守[编译器与产物规范 2.7～2.8](SCOOP-IMPL-SPEC.md#27-scoop-与-single-cone-scoopc)。

Scoop 尚未发布。本次直接重定义 `Cone.toml` 的初始 schema，与仓库内清单、工具和测试一起实施，不提供旧清单兼容层。以下给出本轮消费合同及明确标注的下一阶段发布设计。

本轮交付 workspace、path/Git/sysroot/artifact 依赖、版本与 lock、本地清单编辑、构建与 LSP 接入、配套工具发行，以及第 8 节静态 registry 的索引读取和归档下载消费。第 9 节定义源码打包、按目标分发静态库及本地发布。第 10.1 节定义可执行工具、子命令和生成器的安装。

第 8 节定义格式 2 的 registry 索引。Cone 的目标范围、静态库分发与获取合同见[第 9.1 节](#91-按目标分发随包静态库)。

当前可用的手工打包、静态目录组织和部署方法见[如何组织和发布 registry](https://scoop-lang.org/guides/registry.html)。

Swift 生产声明、两套锁文件的职责、driver 交接与失效规则分别见 2.4、6.3、7.3、11.3；完整设计见 [Swift 原生库](../swift-libraries/DESIGN.md)。这些条目不表示当前 PM 协议或 CLI 已支持 Swift 构建。

## 1. 职责与交付边界

`wasm32-unknown-wasmgc` 按[语言规范 §12.2.2](SCOOP-SPEC.md) 的 `wasm32 / none / wasmgc` 条件选择源码、依赖与目标资源。仍使用常规的依赖解析和锁文件，按目标消费预编译 core 与 test。该目标按语言规范 §12.2 选择 C/C++ 源、目标静态库和 SDK 目标默认库。目标默认库由 SDK 在应用链接时按声明的逻辑库名解析，无需附带归档。前端检查不枚举 SDK 可用的库。未命中的条件不要求准备原生依赖。运行 provider 由执行命令选择，不参与目标库解析或编译缓存键。

| 组件 | 负责的输入与输出 |
| --- | --- |
| `scoop-pm` | 读取 manifest/workspace；选择根；解析版本；获取 Git/registry 源码；维护 `Cone.lock`；提供精确图与本地输入；源码打包、本地发布及静态 registry 维护 |
| `scoop` | 将 `scoop pm …` 转发给配套 PM；构建命令取得已锁定的图后，判断构建更新、调度单 Cone 编译、链接与运行 |
| `scoopc` | 只接收 `scoop` 传入的单 Cone 编译配置、源码与精确 direct/support `.slib`；完成编译，不读取包声明或 lock |
| `scoop-link` / runtime | 消费既有精确产物闭包；不解释版本范围、workspace、Git 或 registry |

`scoop-pm` 是独立可执行程序和可独立测试的 Rust crate，不依赖 LLVM 或编译 stage 实现。driver 不链接 resolver、Git 或 HTTP 客户端。共享代码限于 manifest 数据、精确图/请求的数据格式和已有产物 reader；不另建任务 DSL、通用插件系统或服务进程。

`driver` 库的源码 Cone 入口同样只接受已通过 PM 协议边界检查的精确图，不保留从原始 manifest 查找来源的旁路。其单 Cone 配置通过展开字段组装，不重新解析文本；包图的版本、来源及闭合性沿 PM 结果复用，driver 只建立实际构建顺序与 direct/support 投影。单文件入口读取自己的精确依赖头，按 §4.1 准备额外依赖。

`scoop pm <command> …` 等价于 `scoop-pm <command> …`，转发剩余 argv、退出状态及标准流。默认使用 `scoop` 同目录的配套程序，允许 `--package-manager <path>` 显式选择。`pm` 是明确的配套入口，优先于现有 `<SYSROOT>/commands/` 外部命令查找；该既有机制保持，不增加新的插件框架。

包管理分发单位仍是 Cone，语言中的 `package` 仍只是 namespace。首版 registry 分发源码，不分发跨工具链通用的预编译包；现有显式 `.slib` 与 sysroot 消费继续保留。

## 2. Manifest 与版本要求

### 2.1 Cone 声明

`schema = 1` 必需。包含 `[cone]` 的清单定义一个 Cone，`group`、`name`、`version`、`kind` 必需，kind 为 `library`、`dynamic-library`、`executable` 或 `native-app`。生产和测试依赖接受 library 和 dynamic-library。后者保留精确坐标和编译期 .slib，最终构建另生成对应的动态库。executable 也可作为 §2.5 的宿主构建根；native-app 入口与共享库合同见语言规范 12.4 和编译器规范 2.8。坐标语法和完整 `ConeIdentity` 仍由[语言规范 12.2](SCOOP-SPEC.md#122-cone-identity与conetoml)定义；Cone 自己的 version 必须是精确 SemVer。

```toml
schema = 1

[cone]
group = "dev.example"
name = "server"
version = "0.1.0"
kind = "executable"
license = "MIT"
repository = "https://github.com/example/server"
description = "HTTP 应用服务器"
categories = ["network"]
keywords = ["web", "HTTP", "服务器"]
authors = [{ name = "Example Team", url = "https://example.org" }]
homepage = "https://example.org"
documentation = "https://example.org/docs"
readme = "README.md"

[registry]
default = "https://packages.example.org/"

[dependencies]
"org.example:json" = "1.4.0"
"dev.example:model" = { path = "../model", version = "0.3.0" }
"org.example:http" = { github = "example/http", tag = "v1.2.0", subdir = "cones/http", version = "1.2.0" }
"org.vendor:codec" = { version = "=2.0.1", artifact = "../artifacts/codec.slib" }

[test-dependencies]
"scoop:scoop.test" = "=0.1.0"
```

发布与文档元数据均可省略。description 是单行短介绍，供结果列表与搜索使用。long-description 是可含 Markdown 的独立长介绍，仅用于详情。未声明长介绍时优先使用 readme 指定的 UTF-8 文件，再使用归档根下可选的 README.md。readme 是相对路径，显式文件缺失在打包或生成文档时报错。文档仍使用 README，资源链接以文件所在目录为基准。普通解析无需读取 README。

categories 和 keywords 分别为分类、关键词字符串数组，支持 Unicode，每项非空。authors 为对象数组，每项的 name 必填，可提供 email 和 url。license 是 SPDX 表达式文本。homepage、documentation 和作者 url 是 HTTP(S) 地址，repository 是绝对仓库 URL。提供的文本不得为空白。数组和作者对象在展开清单、PM 协议及详情中保持结构。元数据不改变 ConeIdentity、版本选择、ABI、lock 或编译缓存键。错误类型和未知字段报清单错误。

可选的 `[cone].supported-targets` 列出本版本支持的 canonical triple，省略表示可选任一目标。显式数组必须非空，目标取自 Scoop 目标目录且不得重复。PM 按根、用途和请求目标选择兼容的版本，工作区成员、path 和 Git Cone 由各自的清单提供目标范围。

### 2.2 版本语义

依赖 key 是完整 `group:name`，不支持 alias。版本要求采用以下闭合语法，数值部分必须完整写出 `major.minor.patch`：

| 声明 | 允许范围 |
| --- | --- |
| `"1.4.0"` 或 `"^1.4.0"` | `>=1.4.0, <2.0.0` |
| `"0.3.2"` 或 `"^0.3.2"` | `>=0.3.2, <0.4.0` |
| `"0.0.3"` 或 `"^0.0.3"` | `>=0.0.3, <0.0.4` |
| `"~1.4.2"` | `>=1.4.2, <1.5.0` |
| `"=1.4.2"` | 只有该完整版本 |
| `">=1.4.0, <1.8.0"` | 逗号分隔比较项的交集 |

比较项支持 `>`、`>=`、`<`、`<=`、`=`。首版没有 `latest`、通配符、部分版本、逻辑或及任意版本表达式。非精确范围按 SemVer precedence 比较。pre-release 候选只有在同一要求中显式出现相同 major/minor/patch 的 pre-release 比较项时才可选；例如 `^1.4.0-rc.1` 可接受 `1.4.0-rc.2`、`1.4.0` 和兼容稳定版，不接受 `1.5.0-rc.1`。

合法 build metadata 继续参与 ConeIdentity。带 build metadata 的版本要求只允许 `=`，按完整文本匹配；不含 metadata 的 `=1.4.2` 也只匹配该完整版本。其他范围比较忽略候选的 metadata；同 precedence 的多个候选在锁定版本之后按完整版本 UTF-8 升序选择，确保行为确定，不赋予 metadata 新的版本高低语义。

`[test]` 可设置布尔值 `isolate = true`，让每个选中的测试用例在新进程运行，适用于进程独占的原生窗口或其他进程级状态。省略时为 false。该字段属于测试根的运行配置，详见[实现规范 2.7](SCOOP-IMPL-SPEC.md)。

`[dependencies]` 是生产依赖。`[test-dependencies]` 仅加入所选测试根，依赖本身仍以 Production 构建。同一 manifest 两张表不得重复声明同一 key。普通 build/run/check/doc 不解析或获取测试依赖，不因只改变测试配置而更新生产解析或构建结果。构建依赖见 §2.5。不提供 optional dependency、feature 或安装脚本。

这两张表中的依赖声明支持可选 `when`，例如 `{ version = "=1.2.0", when = { os = "linux", env = "gnu" } }`。各项声明先检查格式并展开 workspace 继承，再按请求的用途和 canonical target 选择边。只有选中的边参与来源覆盖、定位、获取和求解。谓词使用语言规范 12.2.2 的 `arch`、`os`、`env`，字符串简写仍表示无条件版本要求。依赖 key 的唯一性按声明检查。筛选后按原规则补齐生产依赖 core。完整示例、缓存与诊断见[条件依赖设计](../conditional-dependencies-and-test-processes/DESIGN.md#条件依赖)。

### 2.3 外部工具配置

含 `[cone]` 的成员可以声明任意名称的 `[tool.<名称>]` TOML 表，例如 `[tool.bundle]` 和 `[tool.ios]`。名称是 `tool` 表的直接子键，每个值都必须是表，字段和子表由对应的工具定义。PM 接受未安装工具的配置。各成员独立声明工具表，virtual workspace 只负责成员组织。

`scoop pm members --json` 的每个成员都有 `tool` 对象，以工具名为键，缺省为空对象。每项的 `toml` 字符串是该子表内容的独立 TOML 文档，根直接包含工具字段，保留日期、浮点数等 TOML 类型。`span` 标出工具名称在成员 `manifest` 中的字节范围，供工具定位诊断。普通编译和依赖求解忽略工具字段。工具配置本身不进入 ConeIdentity、编译配置或 `.slib`，只改工具配置时普通编译复用原结果。

例如 `[tool.bundle]` 可以内嵌打包配置，也可以用 `config = "packaging/Bundle.toml"` 引用外部文件。只有运行 `scoop bundle` 时才会解释这些字段或读取外部文件。[打包配置](https://github.com/scoop-lang/scoop-bundle#打包项目)

### 2.4 Swift 生产声明

普通 Cone 可使用语言规范 12.2.5 的 `[[native.swift]]` 声明本地 Swift package 的一个显式 static/dynamic library product，选择普通库或 framework 交付，并提供附加 `inputs`／`env`。PM 解析字段、目标条件与诊断位置，按 Cone 根展开普通 native 路径，保留生产配置；不执行 Package.swift、不读取 Swift 源码、不查找 Swift 工具或解析其依赖。未匹配目标条件的条目不访问包目录。

Swift package 不是 Cone dependency，不取得 ConeIdentity；其版本要求由 Package.swift 表达，不加入 Scoop `[dependencies]` 或 registry 索引。virtual workspace、workspace 字段继承与单文件模式不增加 Swift 生产入口。只有选中 product 投影的逻辑 native library requirement 交给 Scoop 语言编译，完整配方留在 driver。

### 2.5 生成器构建依赖

使用 `@GenerateWith` 的 Cone 可以直接声明需要的生成器。下例在构建时提供 `scoop.cli`。

```toml
[build-dependencies]
"scoop:scoop-cli-generator" = "0.1.0"
```

键、版本要求、workspace 继承、path、Git、registry 和根覆盖沿用普通依赖规则。`when` 按声明方本次编译目标求值。生效的条目必须指向带有合法 `[tool.install].generator` 名称的可执行源码 Cone。预编译库不能提供生成器。同一 Cone 的两个生效条目提供同名生成器、构建依赖形成循环时，解析失败并指出声明位置。

PM 将每个工具作为独立的宿主 production 根，按宿主默认 triple 选择其支持平台、库、条件依赖和原生归档。工具可以有自己的构建依赖。每个闭包独立求解，工具的依赖不参与应用的版本选择、import 或链接。每个源码 Cone 仅使用自己声明的生成器，包含作为依赖使用的库。发布时展开这些声明并保留在包内 `Cone.toml`，registry 的普通依赖列表仍只含生产库。

格式 2 的 `Cone.lock` 在声明方节点的 `build-dependencies` 表中按生成器名记录宿主 triple、精确工具根及其独立解析图。锁定、离线、获取、更新和失败不发布的规则同普通依赖。无此类边时省略该表。PM 解析与获取不执行工具。驱动构建时使用宿主 release 缓存，无需全局安装。选择顺序见[实现规范 §2.7](SCOOP-IMPL-SPEC.md)。

## 3. Workspace

### 3.1 成员与命令根

```toml
schema = 1

[workspace]
members = ["apps/server", "apps/cli", "libs/model"]
default-members = ["apps/server"]

[workspace.cone]
group = "dev.example"
version = "0.1.0"
license = "MIT"

[workspace.dependencies]
"dev.example:model" = { path = "libs/model", version = "0.1.0" }
"org.example:json" = { version = "1.4.0", registry = "https://packages.example.org/" }
```

成员清单：

```toml
schema = 1

[cone]
group = { workspace = true }
name = "server"
version = { workspace = true }
license = { workspace = true }
kind = "executable"

[dependencies]
"dev.example:model" = { workspace = true }
"org.example:json" = { workspace = true }
```

`[workspace]` 可与 `[cone]` 共存；根 Cone 自动成为成员。没有 `[cone]` 的 workspace 是 virtual workspace，不能直接编译。members 是相对根目录的显式成员目录列表，首版不支持 glob、隐式遍历或目录外成员；普通 symlink 仍按实际 I/O 使用，不审计物理来源。重复成员或同 workspace 中重复 `group:name` 报错。嵌套 workspace 独立，不能同时成为外层成员。

default-members 必须是成员子集；省略时，有根 Cone 则选根 Cone，virtual workspace 则选全部成员。从成员内部调用默认只选该成员，从 workspace 根调用使用 default-members。`--workspace` 选全部成员，重复 `-p group:name` 选指定成员；两者互斥。显式目录或 `Cone.toml` 使用该位置；省略输入时从 cwd 向上定位最近清单，再查找显式列出该成员的最近 workspace。仅位于workspace目录树中不自动获得成员身份；未列出的Cone独立处理，要求继承时则报未加入workspace。遇到独立 workspace 边界即停止，不把不同 workspace 的配置叠加。

`run` 必须最终选中唯一 executable，native-app 和 dynamic-library 报告需要宿主；多个根的 build/test/check/doc 共用调度并分别报告结果。单一 `-o` 不接受多个根。成员的默认输出放在 `target/<target>/<profile>/<group>/<name>/` 下，测试位于其 `tests/` 子目录，避免不同 group 的同名 Cone 覆盖。源码依赖构建结果仍使用共享 Cone cache。

文档也保留各根的实际绑定。同身份源码在不同根中绑定不同依赖时，按根建立独立页面和搜索范围，由共同首页连接；输入相容时保留共同站点。文档编译按完整输入键共享，页面范围不进入语言身份，详见编译器与产物规范 2.7 的文档合同。

### 3.2 显式继承

可继承的 Cone 字段仅为 group、version、license、repository、homepage、documentation、authors，成员用 `{ workspace = true }` 引用整个值。name、kind、源码/native 清单不继承。依赖的 `{ workspace = true }` 引用 `[workspace.dependencies]` 同 key 的完整版本与来源声明。成员可按 2.2 附加 `when`，版本与来源仍由共享声明完整给出。`when` 属于实际依赖边，只能写在 Cone 自己的生产、测试或构建依赖上。`[workspace.dependencies]` 不自动添加依赖，也不覆盖传递依赖。成员间依赖仍须显式选择 path（可经共享依赖声明），同名 registry 依赖不自动变成本地成员。

继承值中的相对路径以定义该值的清单为基准；成员自己的相对路径以成员为基准。PM 展开配置时保留定义和引用位置，用于诊断。成员要求继承但未找到所属 workspace 或对应键时直接报错。Git 仓库内的成员使用其所属远端 workspace 展开，不采用消费者的 workspace 字段。

### 3.3 解析隔离

解析单位是 `(root member, purpose, target)`。每个单位产生完整依赖闭包，同一闭包中每个 `group:name` 只能有一个版本和一个实际来源。不同 executable、native-app、dynamic-library 或独立 library 根可以使用不同版本；一次 `--workspace` 不把这些闭包强制合并。

例如 server → json 1.x，cli → json 2.x 可以同时存在；若 server 同时依赖两个分别要求 json 1.x 和 2.x 的库，则解析失败。生产和测试根分别锁定，测试闭包必须整体满足生产与测试约束，不强制复用另一个生产闭包的版本。profile 不改变求解结果。target 决定 sysroot/prebuilt 选择，也是 2.2 中每层条件依赖的求值目标。`Cone.lock` 只记录对该解析单位生效的精确边。

### 3.4 示例与独立测试子项目

普通 Cone 通过 `[[examples]]` 和 `[[test-cones]]` 登记自带 Cone.toml 的子项目。每项必需 `path`，按声明目录解析为 Cone 内的子目录；可选 `name` 是命令选择名，默认取归一化路径末段，可选 `when` 使用 §2.2 的目标条件。选择名为非空的单个路径段。同一父 Cone 中每个目录只能登记一次，同一角色内名称唯一。可以登记深层入口，例如 `examples/metal/app`；辅助 library 由入口的普通依赖带入。virtual workspace 的成员可以各自登记子项目。

```toml
[[examples]]
name = "metal"
path = "examples/metal/app"
when = { os = "darwin" }

[[test-cones]]
path = "tests-cones/input"
```

子项目以自身清单定义坐标、kind、生产与测试输入。登记只提供归属与选择；依赖父库源码时照常声明 path，消费预编译库时照常声明版本。子项目与父 Cone 使用同一 workspace 根、根覆盖、锁文件和 target 目录；解析记录以完整 workspace 相对目录、purpose 和 target 区分。父库可以是普通 workspace 成员，直接以子目录为输入仍选该子项目。默认成员与 `--workspace` 的普通生产根保持 §3.1 的语义。父项目的正常构建与依赖消费只解析选中的根，不打开未选择子项目的清单或获取其依赖。

`--example <name>`、`--test-cone <name>` 选择单项，`--examples`、`--test-cones` 分别选择一类。这四种选择互斥，基于默认父成员、`-p` 或 `--workspace` 展开。具名选择要求唯一匹配，批量构建按目标筛选，显式选择无匹配时报告选择错误。相同 workspace 内实际加载的成员沿用原有坐标唯一性规则。项目列表可在无 lock 时读取父成员的子项目角色、路径、名称及条件；普通构建请求复用成员选择和精确图协议。

## 4. 依赖来源

### 4.1 来源选择

声明在 workspace 展开后恰好属于以下一种来源：

| 来源 | 声明与行为 |
| --- | --- |
| Path | `{ path = "../lib", version = "1.2.0" }`；version 可省略，版本由所选本地 Cone 确定；有要求则必须满足 |
| Git | `{ git = "https://host/repo.git", … }` 或 `{ github = "owner/repo", … }`；见 4.2 |
| Registry | 显式指定 `{ version = "1.2.0", registry = "https://host/index/" }`；version 必需 |
| Artifact | `{ artifact = "../lib.slib", version = "=1.2.0" }`；必须为精确要求，消费现有 `.slib` |
| 默认来源 | 字符串要求或只指定版本的依赖。优先使用目标工具链中的匹配产物，未找到时使用默认 registry |

path、git/github、registry、artifact 互斥。registry 使用规范化的 HTTP(S) base URL：统一 scheme/host 大小写、默认端口与结尾 `/`，不接受 query/fragment 或内嵌凭据，不按重定向猜测其他 registry 等价性。另有保留值 `local`，直接使用本机文件系统，见 §8.1。

未显式指定 registry 的普通依赖依次使用声明所在 Cone 的 `[registry].default`、所属 workspace 根的该字段、调用者配置文件中的默认值。用户配置位置为平台配置目录的 `scoop/config.toml`，使用同一 `[registry] default` 字段。未配置时使用 `https://registry.scoop-lang.org/`。为保证远端清单可移植，Git Cone 的普通 registry 依赖使用自身或所属 workspace 的 URL，缺省使用同一官方地址；远端已发布包的裸依赖缺省使用该包所在的 registry，本地发布见 §8.1。用户配置不改写已明确的来源。

所有裸依赖先查显式 artifact search roots，再查 `<sysroot>/lib/<target>/<name>.slib`，按完整 group、name 和版本要求选择目标兼容的 library。同名但 group 或版本不匹配的工具链产物不遮蔽 registry 包。已找到的产物损坏或不兼容时报告实际错误。按整个依赖图的版本约束选择来源。某条边能使用本地产物，但另一条边需要同一 registry 中的其他版本时，裸依赖可共同选用满足全部约束的 registry 版本。仅用本地产物就能满足的依赖无需查询 registry。同坐标的多个不同内容产物报歧义。显式来源失败不切换其他来源。普通 resolve 可更新来源，锁定模式要求与现有记录一致。

隐式 core 固定为 `scoop:scoop.core:0.1.0`，全图复用已选显式 core，否则使用工具链产物。artifact-only 链接和已有 `.slib` 的产物依赖按精确 coordinate 搜索，不下载源码。

单文件 build、run、check 的唯一隐式依赖是 core。每条 `//! dep: group:name:version` 指定精确版本，不限制 group 或包名。显式 `--cone-path` 的精确产物优先，再查目标 sysroot，仍无匹配时使用用户配置的缺省 registry，未配置时使用官方 registry。传递依赖按包中声明的来源与版本要求求解。单文件不读取邻近 workspace 或其锁。额外依赖复用包缓存、按目标锁定、离线与冻结选项，缺省锁在包缓存中按单文件路径区分，可用 `--lockfile` 指定。未声明其他依赖时无需访问 registry 或启动 PM。

### 4.2 Git 与 GitHub

`github = "owner/repo"` 展开为 `https://github.com/owner/repo.git`，其他 Git 能力相同。`git` 接受系统 Git 支持的远端 URL；需要本地源码开发时使用 path，测试可使用本地 Git URL。tag、branch、rev 三选一；均省略时首次解析采用远端默认分支 HEAD。rev 接受 Git 可解析的 commit 标识，lock 一律写完整 object ID，不能假设所有仓库固定使用 40 位 SHA-1。

`subdir` 默认为 `.`，是仓库内相对 Cone 目录；禁止空路径、绝对路径或词法越出仓库的 `..`，不自动猜测同名包。选中目录必须有匹配 key 的 Cone.toml。可选 version 只检查该 commit 的 manifest version 是否满足要求，**不据此枚举或猜测版本 tag**。首次 resolve 和 update 解析 ref；日常构建使用 lock 的 commit，不刷新 branch/tag。

PM 调用系统 Git，复用 SSH、credential helper 和用户 Git 配置；不要求 GitHub API 或另建登录体系。获取选中 commit 及构建需要的 submodules；submodule 的内容由该 commit 的 gitlink 固定，不跟随分支。Git LFS 不作为首版附加协议，缺少实际构建文件按普通输入错误报告。

仓库中 path 依赖按声明位置展开；只要词法仍在同一 Git checkout 内，lock 将其记为相同 repository/commit 加不同 subdir。远端包不能通过 path 引用 checkout 外的本机目录。一个仓库可以提供多个 Cone，共用获取结果；同一闭包中，同 key 的不同 commit/subdir/来源仍是冲突，不能用相同版本号掩盖。Git URL 仅合并可明确规范化的同写法，不把 SSH/HTTPS、fork 或重定向自动判断为同源；需要替换时用 4.3。

### 4.3 根覆盖与预编译依赖

workspace 根（独立 Cone 即自身）的 `[overrides]` 允许按 key 指定一个 path、Git、registry 或 artifact 来源，来源字段规则与依赖一致。覆盖只替换来源，所有原有显式版本要求继续成立；override的version可省略（artifact仍要求精确版本），给出时进一步收紧约束。原path/Git声明未写version时不另外从被替换源推导一个版本要求。仅选中的根workspace的overrides生效，远端依赖自身的overrides和lock不影响消费者。覆盖在求解前一致应用于整个选中闭包，不按发现顺序覆盖。

```toml
[overrides]
"org.example:json" = { path = "../json-fix", version = "1.4.0" }
```

没有覆盖时，同 key 的不同显式来源是来源冲突，即使版本相同也不能静默选一个。裸依赖选中了工具链产物时，若图中另有依赖明确要求从该裸依赖的默认 registry 获取相同版本，可以共用这一份 registry 包。仅有匹配的工具链产物时无需查询 registry。锁定模式按已记录的来源加载。来源不进入 ConeIdentity，但进入 lock 和构建更新输入。

`.slib` 内已绑定的 dependency coordinate、semantic fingerprint 和 ABI 要求保持精确；不能因新 manifest 范围允许而将其依赖换绑到另一个版本或语义不同的产物。PM 可用现有 reader 提取精确依赖以参与求解；实际产物加载/链接继续完成既有兼容性检查，复用已读结果。若新选择需要重建上游，必须存在明确的源码来源；不能假装仅更新 lock 就使旧 `.slib` 兼容。

## 5. 版本解析与诊断

求解变量是当前解析单位内的 `group:name`，取值为一个版本及实际来源。边携带要求与清单位置。path、Git ref 和 artifact 通常只提供一个候选；registry 提供已知可用版本。最终图必须无环，全部非根节点为 library 或 dynamic-library，并满足所有版本和精确产物约束。诊断区分被误用为依赖的 executable 和 native-app。

优先级为：有效 lock 中仍可用的选择优先；需要新选时，稳定版本按 SemVer 降序尝试；显式允许的 pre-release 参与对应排序。同级候选按 2.2 确定顺序。变量选择和输出排序必须确定；求解器可使用成熟的 PubGrub 或等价冲突回溯实现，算法不进入产物 ABI。

“最新兼容”指全图约束下偏好较新候选，不是先对每个包取最大值后遇到冲突就结束，也不承诺同时最大化互相制约的每个包。为使全图可解必须回溯。例如 app 要求 A `^1.0.0` 与 B `^1.0.0`；A 1.2.0 要求 B 2.x，A 1.1.0 要求 B 1.x，应选 A 1.1.0，不能强制 B 2.x 或立即报错。

`update` 忽略所选包的旧版本偏好并尝试更新；其他选择尽量保持，必要的传递变化允许发生并显示原因。`--precise` 临时固定一个 registry 精确版本或 Git 完整 commit，仅写 lock，不改变 manifest 约束。新版本仍必须满足原图要求；不存在解时保留旧 lock。

失败诊断至少包含冲突 key、两条根到依赖的路径、各要求和声明位置、已知候选为何不满足；来源冲突同时显示来源。`deps --why group:name` 可解释成功选择受哪些边约束。不要提供 nearest-wins、无条件 highest-wins 或忽略要求的 force 模式。

## 6. Cone.lock

### 6.1 存储与结构

workspace 在根目录共享一个 `Cone.lock`；独立 Cone 放在自身目录。建议应用和库仓库都提交，库被其他项目消费时忽略其 lock。文件记录每个解析单位的完整精确图；可同时包含不同程序的不同版本，也可只包含已请求的根/用途/target，不预先求解全部成员或测试依赖。

以下是一个完整的小型解析记录示例；源码和边的顺序均按 canonical coordinate 排列：

```toml
format = 2

[[resolutions]]
root = "apps/server"
purpose = "production"
target = "aarch64-apple-darwin"
root-coordinate = "dev.example:server:0.1.0"

[[resolutions.nodes]]
coordinate = "dev.example:server:0.1.0"
kind = "executable"
source = { kind = "path", path = "apps/server" }
dependencies = ["org.example:json:1.4.3", "scoop:scoop.core:0.1.0"]
test-dependencies = []

[[resolutions.nodes]]
coordinate = "org.example:json:1.4.3"
kind = "library"
source = { kind = "registry", registry = "https://packages.example.org/", archive = "archives/org.example/json/1.4.3.tar.zst", sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" }
dependencies = ["scoop:scoop.core:0.1.0"]
test-dependencies = []

[[resolutions.nodes]]
coordinate = "scoop:scoop.core:0.1.0"
kind = "library"
source = { kind = "sysroot", name = "scoop.core" }
dependencies = []
test-dependencies = []
```

每个解析记录包含 root、purpose（production/test）、canonical target、root-coordinate 和闭合 nodes；同 key 只能一条记录。root是相对workspace根（独立Cone即自身）的成员目录，根Cone用`.`。每个 node 必需 coordinate、原 manifest kind、source、dependencies、test-dependencies。test-dependencies 仅在 Test 根允许非空；effective executable kind 由用途决定。每个边值必须引用本记录中唯一节点，不能跨解析单位借用节点；不能有多余不可达节点。implicit core 也显式记入 dependencies，core 本身不依赖自己。

source是带kind的封闭记录，各分支必需字段如下，不接收其他分支字段：

| kind | 字段 |
| --- | --- |
| `path` | `path`，相对lock所在目录的Cone路径 |
| `git` | `git`，规范化仓库URL；`commit`，完整object ID；`subdir`，仓库内Cone目录；`references`，本闭包指向该节点的已解析 Git selector 列表 |
| `registry` | `registry`，base URL；`archive`，归档URL（可相对base）；`sha256` |
| `artifact` | `path`，相对lock所在目录的`.slib`路径 |
| `sysroot` | `name`，所选target下的逻辑系统库名 |

registry 节点在本目标有原生归档时额外保存 `native = { archive, sha256 }`，其余目标的下载项留在索引中。

具体版本由coordinate唯一提供。Git的实际选择使用commit；references保留对应的声明意图，元素为`default`、`branch:<name>`、`tag:<name>`或`rev:<value>`，去重并排序。同仓库内path边不增加selector，因此列表可以为空。日常使用lock必须匹配当前声明的selector；从branch改成tag或其他branch时不能继续冒用旧commit。多个selector解析到同一个repository/commit/subdir可以共存，selector本身不成为新的实际来源身份。显式`--lockfile`只改变锁文件位置，不改变workspace发现和root标识；path/artifact字段按实际lock目录重新表达。

不把下载 cache 的绝对路径、工具位置、mtime、编译结果、成功收据或机器凭据写入 lock。用户显式使用的本机绝对 path/artifact 可记录但不具有可移植性；相对路径可以含 `..`。path 源码内容不被 lock 冻结，正常源码更新由构建缓存处理。lock 固定依赖选择，不承诺不同工具链产生相同二进制。

### 6.2 使用与更新

| 模式 | 解析与获取行为 |
| --- | --- |
| 默认 | 优先使用现有选择；相关要求改变或缺少记录时求解并更新；已满足时不主动查询新版本 |
| `--locked` | 必须有满足本次请求的记录；不改变图/来源/版本；可下载其中已锁定但本机缺少的源码 |
| `--offline` | 不访问网络；可用现有 lock、本地 Git objects、已缓存索引和归档求解；本地信息不足则明确失败 |
| `--frozen` | `--locked --offline` |

当前 `Cone.lock` 的顶层 `format` 为 2。对语法有效、标明旧格式 1 的文件，默认 resolve、update、fetch 和自动 prepare 从清单重新求解本次所选的根、用途和 triple，不按当前结构反序列化旧节点。只有求解和所需下载全部成功后才原子替换旧文件。普通 fetch 仍要求已有 lock，只有旧格式需要重新求解。显式 `--locked`、`--frozen` 和只读查询不改写文件，`--offline` 重建时只用本地输入。未来格式、缺失或非法的格式号、损坏的 TOML 和当前格式的无效图均报告诊断并保留原文件。

读取 lock 时只做必要的格式、坐标和图结构检查。对源清单的约束匹配、workspace 展开与来源选择由 PM 负责；driver 不再做第二次求解。PM 使用普通本地解析记录按 manifest/lock/config/工具的路径、mtime、大小判断更新；命中不重读清单正文、Git checkout 内容或归档摘要。输入发生变化后只更新受影响的解析单位；仅测试配置变化不使生产结果失效。

默认构建的有效 lock 不进行网络 freshness 请求。首次解析、增加 registry 来源或明确 update 时，联网模式刷新相关包索引；共享源码缓存仍直接复用同一版本。旧选择/缓存 metadata 不能满足已改变的全图要求时，只刷新冲突涉及的来源后重试；`--locked` 不走这条更新路径。离线解析只能使用本机索引和 Git 对象，可能选不到联网时的新版本，诊断应说明信息来源，不冒充已检查远端最新状态。

求解、选中来源获取及必要 manifest 匹配成功后，才发布该批解析结果；失败保留旧 lock。后续编译失败可以保留已正确生成的 lock，但不能发布构建成功记录。普通文件锁和原子替换协调写入，在锁内重查输入并保留本次未选择的解析记录；不把两个并发命令的更新互相覆盖。已删除的成员记录在下一次写入时移除。lock 冲突不可通过任选一侧静默解决，应重新 resolve。

### 6.3 Swift 依赖选择与锁文件

`Cone.lock` 继续固定 Cone 图，Swift 构建根的 `Package.resolved` 由 SwiftPM 管理，固定其远端依赖版本／revision。两者不互相复制图或本机缓存路径。作为 SwiftPM 传递依赖的包是否采用自己的 lock，遵循 SwiftPM 的根规则；`native.swift.package` 指定的目录则是一次独立 Swift 构建的根。

| 模式 | Swift 生产节点的行为 |
| --- | --- |
| 默认 | 优先使用有效 Package.resolved；首次选择或相关清单要求变化时才解析；不因远端出现新版本使构建失效 |
| `--locked` | 不改变已有 Swift 选择；所需选择缺失或不满足请求时失败；没有需要锁定的远端依赖时允许无 Package.resolved |
| `--offline` | 命中直接复用；首期 Swift 生产未命中时报错，不启动可能获取依赖的 SwiftPM |
| `--frozen` | 同时满足 locked 与 offline |

命中使用已完成生产的输入记录，不重新执行 SwiftPM 判断“最新”。lock 新增、删除或更新是正常输入变化；实际修改后需重新读取与判断，格式错误或 locked 不满足不能被旧二进制遮蔽。本地 path／editable 依赖不被 lock 冻结，必须通过 Cone.toml 的 inputs 显式纳入缓存。

未命中后的 locked 调用使用 SwiftPM 的只消费 resolved 选择模式。`--skip-update` 仅抑制更新，不能保证不下载缺失来源；不得把它等同 offline。选定 SwiftPM 无可保证仅使用本地输入的调用路径时，在启动可能获取依赖的步骤前报告离线构建不支持，而不是放行网络。该限制也适用于 frozen；首期不分析清单来猜测“只有本地依赖”，因此 Swift 生产未命中时统一报告不支持离线构建，命中可离线复用。不为此引入网络代理或新的隔离框架。

本地工作区／path Cone 的 Swift 构建根可由 SwiftPM 正常更新 Package.resolved；显式 `swift package update` 更新后，下一次 Scoop build 观察变化。`scoop pm update` 仍只更新 Cone 图。Swift 解析成功、随后编译失败时，可保留正确生成的 lock，但不能发布生产成功记录。

第 11.1 节的 PM 共享源码不因 Swift 生产而成为可写工作区：Git／registry 取得的 Cone 中，Swift 根有远端依赖时须随源码提供有效 Package.resolved，并以只消费该选择的模式构建；不足时要求作者在本地修正并发布，不在共享源码内补写 lock。纯本地依赖可无 lock。Swift scratch、下载和产物写入正常构建缓存，不能写回共享源码；此规则依据 PM 已知的来源种类，不检查文件 owner、权限或来源可信性。

## 7. PM 与构建 driver 的接口

### 7.1 便携 lock 与本地准备结果

driver 消费的是 lock 的精确图和本次已准备好的本地输入。portable source 不能直接当作本机文件路径，因此 PM 将 lock 投影为 `PreparedWorkspace` 返回；这份投影不是第二份 lock，不接受独立编辑，不记录另一套版本选择，也不是构建结果收据。

`scoop-pm prepare` 是唯一自动构建接口。请求/响应采用与配套 `PACKAGE_PROTOCOL_VERSION` 一致的 UTF-8 JSON，展开 native 配置包含独立的 `objc_flags` 和 Swift 原生库生产声明；一次进程从 stdin 读取一个请求至 EOF，处理本次选中的全部根，成功后将完整响应写入 stdout。driver 并发写入请求和读取 stdout／stderr，只消费正常退出进程的完整响应；失败不提供部分成功结果。不为 IPC 创建请求／响应文件或临时目录，不保留旧的文件参数入口；PM 的正常包源码缓存和解析复用不受影响。

人类可读的 driver 可按 §10 请求 PM 实时转发下载进度。进度与请求、成功响应、失败诊断分离，不参与准备缓存的键。直接调用 prepare 默认不发送进度。

失败诊断默认写 stderr 的单个 JSON 记录，字段为 `version` 和 `diagnostic`，后者复用 `StructuredDiagnosticV1` 的 canonical CBOR 字节表示，保存实现规范 §2.11 的规则编号与递归原因、附注和建议；清单主位置及相关声明保留为 host path/span，driver 直接交给现有诊断展示。其他面向人的 PM 命令默认输出文本诊断。全局 `--diagnostic-format human|json` 可独立选择 stderr 的诊断格式，不改变成功的数据输出；例如打包器用 `--diagnostic-format human members --json` 取得结构化成员信息并直接展示失败原因。未知协议版本明确失败，不在 driver 中降级成旧解析器。

消息中的 host path 保存平台编码标签与标准 Base64 字节字符串，无损表示 Unix 字节和 Windows WTF-16LE；不使用整数数组或有损 UTF-8 转换。源码节点除解析后的实际 Cone 根外保留输入定位目录 `input_root`，供编译期 include 的路径范围判断；这一定位不改变 Cone 身份。

请求的必需信息是：协议版本、cwd/显式 root、成员选择、purpose、canonical target、sysroot、artifact search roots、PM cache 位置和 locked/offline 策略；可选指定 lock 路径。profile、编译参数、native 工具位置和输出调度不参与求解。响应的必需信息是：协议版本、workspace/lock 位置、所选解析单位，以及每个单位的完整精确节点和边。节点分为 `SingleFile`、`SourceCone` 和 `PrebuiltCone`。

- SingleFile 仅作为根，保留脚本路径、头部依赖和各条声明的位置。
- SourceCone：完整 coordinate、kind、本地 Cone 根、已展开的 manifest 生产配置、所选根需要的测试配置、manifest 诊断来源，以及已绑定的精确 direct 边和测试边。配置含现有源码选择、native 声明、Windows executable 的 subsystem／RC 设置和文档元数据，不含源码正文或完整输入镜像。Windows 设置按语言规范 12.2 解析，保留到单 Cone 编译配置；PM 不读取 RC 内容或发现资源工具。
- PrebuiltCone：完整 coordinate、本地 `.slib` 位置和精确依赖记录；sysroot 和 artifact 来源均落实为该形式。PM 提取过的必要摘要可随结果交付，但不能作为跳过实际 reader 所需格式/ABI 检查的授权凭据。

版本 19 的共享数据类型位于 `scoop-protocol`，不依赖 PM 的求解或获取实现。请求字段为 `version/cwd/input/members/subprojects/purpose/require_native/target/sysroot/rebuild_cones/system_library_root/artifact_roots/package_cache/lockfile/locked/offline`；`members` 区分 `default`、`all`、`packages`、`single_file`、`install_path` 和 `install`。安装请求按 §10.1 选择唯一本机 production 根，前者携带路径和可选成员，后者携带包名、可选精确版本与来源。安装响应另含该根的 `install` 入口声明，不把安装配置传入编译器。单文件请求携带已解析的依赖及原始 span，目标为 production，不选择子项目。可选的 `subprojects` 指定角色和单项名称或该角色的全部项目。purpose 为 `production/test`。`require_native` 区分需要原生交付的 build/run/test 与仅需前端输入的 check/doc/metadata。check/doc 仍需构建宿主生成器并获取它的原生交付。离线 metadata 只读取已有源码。缓存键区分宿主、是否需要目标原生交付以及仅使用本地源码的 metadata，避免后者被复用为可构建的宿主工具。响应使用 `version/workspace/lockfile/resolutions` 和安装专用的可选 `install` 字段，每个 resolution 包含根相对路径、根 coordinate、purpose、target 和 nodes。节点包含 `cone`、精确 `dependencies`、`test_dependencies` 和可选的 `build_dependencies`（生成器名到宿主 production resolution 的映射）；`cone.input` 区分 `single_file/source/prebuilt`。source 携带 `shared_source`：PM 已选的 Git／registry 来源为 true，普通 workspace／path 来源为 false；driver 据此约束 Swift 根 lock 的写入，不检查文件系统来源。source 的配置以 `static_libraries` 提供所选目标的逻辑库名到本地文件路径的绑定，driver 在单 Cone 编译前投影掉文件信息。source 的 native include 保留普通路径／target sysroot 相对路径种类；交付完整 `ParsedConeManifest`、本地根、原清单路径与文本、展开的文档 metadata。原清单文本仅服务诊断，不作为再次解析的输入；继承条目的诊断 span 指向成员的继承声明。prebuilt 交付本地路径和已有 `ArtifactManifestSummaryV1` 的 canonical CBOR 字节表示，复用既有摘要格式。

生产配置只包含生产依赖；仅所选测试根绑定测试配置，传递依赖不携带可激活的测试边。源码配置中的原始 locator 不再参与 driver 发现：所有声明都已绑定到该解析单位内的精确 coordinate。隐式 core 保留在图的精确边中，不伪造原清单中的声明位置。协议边界检查版本、host path、节点/边对应关系及完整引用；不重做版本要求、workspace 继承和来源选择。

`scoop` 将结果接入已有精确 `ResolvedBuildGraph`、缓存与调度，只做进程边界所需的数据解码/图引用检查；不重新打开原 manifest 解释 workspace/version/source，也不再次计算“这个版本是否满足范围”。实际编译仍按输入选择读取源码，实际 `.slib` 入口仍承担既有产物正确性职责。

多个根之间可共享的任务由实际源码/配置、精确依赖结果、target、profile 等现有编译输入确定，**不能仅按 ConeIdentity 合并跨解析单位节点**。同版本源 Cone 在两个程序中绑定了不同依赖版本时，必须是两个编译任务和结果。

普通构建使用一个跨根 ready queue，`--jobs` 是整次调用的编译子进程上限。每个根保留自己的闭包、完成节点和诊断顺序；就绪源码按已有完整编译键及其锁复用工作，其他根遇到正在构建的同一键时让出队列，完成后消费同一结果。父进程不能阻塞在自己持有的另一个键锁上。发生失败后停止启动新节点并收完已启动的子进程，按根选择顺序和根内拓扑顺序报告失败。多根测试分别运行所生成的测试程序；`run` 在所选成员中要求唯一 executable。

`build` 对 library 交付 `.slib`，对 executable 交付可执行文件，对 native-app 交付平台共享库和所需 debug／import companion，对 dynamic-library 交付平台共享库、`.slib` 和 C 头文件。使用动态库的最终产物还随附共享 runtime 和全部动态依赖。一次 workspace build 可以包含四种根。`test` 对四种被测根均合成普通 executable 测试入口，不调用生产 `main`／`appInit`。准备响应、锁定节点和产物摘要保持各自的 kind。可作为依赖的库种类为 library 和 dynamic-library。

### 7.2 自动准备与低层调用

普通 manifest build/run/test/check/doc 在构建前调用配套 PM 的 prepare。`scoop build/run` 在 `Cone.lock` 不存在时自动调用 PM 解析依赖、准备来源并生成 lock，成功后继续构建／运行，无需用户先执行 resolve。已有有效 lock 时优先复用锁定选择和本地准备结果，不查询新版本。显式 `--locked` 或 `--frozen` 遇到缺少适用 lock 时失败；普通 `--offline` 仍可用足够的本地来源生成 lock。`scoop build --lockfile <file> -p group:name --locked` 是显式消费锁定图的入口；没有 `-p` 时仍按所在 workspace 的默认选择。driver 本身从不修改 Cone.lock；SwiftPM 对 Package.resolved 的职责另见 6.3。

首次构建也使用同一次 prepare 请求：

1. `scoop` 将本次根选择、用途、target 和锁定/离线模式交给 PM，不先要求用户创建 lock。
2. PM 在默认模式下为缺少的锁定记录求解，准备选中来源；全部成功后原子写入 `Cone.lock`，返回该图的本地准备结果。
3. `scoop` 收到成功响应后，才按精确图调度编译和链接；`run` 在本次构建成功后运行程序。

PM 启动、协议、求解或获取失败时，本次命令立即失败，不进入编译或运行。driver 不另行先执行 resolve 再解析清单，也不在 PM 失败后自行选版本。后续编译或链接失败保留已经成功生成的 lock，便于修复源码后重试；lock 的存在不表示构建成功。

`scoop` 根据 lock 的精确图安排依赖优先的构建，将每个单 Cone 的配置、源码输入、精确 direct/support 产物及目标/用途参数通过现有 machine request 交给 `scoopc`。PM 完成版本要求与来源的绑定，`scoop` 将已绑定的边落实为具体产物参数；两者都不把选择工作交回编译器。原清单文本及 span 只供诊断，不能作为 child 再次解析的输入，也不能通过生成临时源码树改变诊断路径。

`scoopc` 不读取 `Cone.toml` 或 `Cone.lock`，不处理 workspace、版本要求、来源定位或声明与产物的匹配。普通 Cone 的 build/check/test/doc 和 AST 观察均走上层 `scoop`；现有独立 manifest 入口退役，不为其增加新版清单适配。`scoopc` 保留精确 direct 集合、support 闭包、单版本、产物语义指纹和 target/ABI 的普通编译输入检查，不重复 PM 的版本范围判断。只观察 AST 时沿用不加载依赖产物的规则。

单文件依赖见 §4.1。artifact-only `scoop link` 保持现有精确输入方式，不启动 PM、不读取邻近 workspace。低层单文件 `scoopc build/check` 仍可接收一个 `.scoop` 文件和显式 direct/support 产物；头部使用现有精确坐标，不引入包版本要求。普通 core 槽位与显式 core 自举参数保持。

需要分开编译和链接时使用 `scoop build --emit-slib`：仍经 PM/lock 准备完整图和正常单 Cone 编译，但将根 `.slib` 作为输出，不准备 runtime、不执行最终链接。`-o` 指定产物位置，默认成员输出名为 `<name>.slib`；单文件使用源文件 stem。JSON 成功结果的 `kind` 为 `artifact`，保留 root/dependencies 与编译观察，不含 runtime/link 字段。`--tests` 只与 `--emit-slib` 一起使用，选择 Test 锁定图和测试入口产物，默认仍为 Production；普通测试继续使用 `scoop test`。该输出选择不进入编译缓存键，后续普通 build 可直接复用 `.slib` 后链接。

LSP 使用同一已展开数据模型。加载项目时，先通过 PM 的 members 确认 workspace 根，再检查显式 `lockfile` 或 workspace 根的 `Cone.lock` 是否存在；缺失时，为本次选中的成员、target 和 purpose 调用配套 PM 的普通 resolve 流程，按磁盘清单解析并准备依赖、生成 lock，成功后继续通过 `metadata --offline` 读取语义输入，无需先 build。自动 resolve 可按依赖声明获取所需来源，但不编译项目、准备 sysroot 或执行 native 构建。已有 lock 时继续离线读取并复用本地准备结果，不自动更新依赖选择；缺少锁定源码提示 fetch，普通成员缺少适用记录或已有记录与声明不符时提示 resolve。已登记子项目首次打开文件时，按 §3.4 补齐所需记录。普通文档编辑和补全不触发依赖更新。formatter 只需本地成员发现和源码清单展开，使用 PM 的 members 输出，不要求先成功求解依赖。

`members --overlays-stdin` 与 `metadata --offline --overlays-stdin` 为编辑器接收未保存的清单文本。stdin 采用 §7.1 的协议版本，JSON 对象包含 `version` 字段与 `manifests` 数组。数组中每项含无损绝对 host `path` 及 UTF-8 `text`；路径必须指向 `Cone.toml` 且不重复。PM 对这些本地 workspace/path/Git 清单使用同一解析、继承和锁定匹配规则，关闭 buffer 后恢复磁盘输入。覆盖文本不写回清单、lock、共享源码或持久准备记录；未覆盖的输入继续复用既有缓存。metadata 的此模式强制离线，只接受现有锁定选择；新增或改变依赖导致 lock 不适用时提示保存后 resolve。成员发现仍可在无 lock 时工作，新增但未保存的成员清单沿普通本地路径参与发现。原路径与覆盖文本保留给诊断，不生成临时源码树。

LSP 在 workspace 根打开时发现全部普通成员，显式成员目录选择该成员。任一入口都按打开的文件加载已登记子项目。`purpose` 默认为 `auto`，从已有 lock 为各成员独立加载当前 target 下已记录的 production 和 test 图。`scoop-pm locked-purposes <lockfile> --target <target>` 返回 `version` 及由成员相对路径映射到用途列表的 `purposes`。编辑器据此选择 metadata 请求，成员的实际配置与依赖由 `metadata --offline` 提供。默认模式下，只作为其他已加载图的源码依赖使用的成员可以使用该图中的生产输入。显式选择 `production` 或 `test` 时要求对应的独立记录。

同一次加载发现 lock 缺失时，共用该 lock 的各成员和配置都执行初始化。`auto` 为普通成员初始化 production 图，为登记的子项目按打开文件初始化 production 或 test 图。实际记录无法加载时报告该记录的问题。缺少适用记录及可用源码依赖输入的成员同样报告诊断。本地源码、语法诊断和 workspace 符号仍可使用，其他成员的图独立加载。首次 lock 只依据磁盘清单生成，未保存文本仅作为随后 members/metadata 的覆盖输入。已安装系统库的源码导航也使用 members 提供的源码选择。`Cone.lock` 与清单、源码和产物共同参与文件监听。已有记录的依赖变更仍由显式 resolve/fetch/build 触发。LSP 的 `packageManager` 默认取实际 scoop-lsp 同目录的 scoop-pm，`packageCacheDir` 与 `lockfile` 可显式配置，均沿配置根解析相对路径。

`members --json` 的 `format` 与 §7.1 的协议版本一致，返回 workspace root、各普通成员和本次已加载子项目的 coordinate/kind/相对路径/本地目录/清单路径、selected 标记、子项目的 owner 相对路径、各成员的 subprojects 登记及生产/测试 SourceSelection 及第 2 节的成员 metadata 和具名工具表；本地路径使用无损 host path 载体。formatter 消费所选成员的源码集合，clean 使用 workspace root 定位统一 target；两者不调用 prepare，不创建或读取 lock。JSON 失败默认使用与 prepare 相同的结构化诊断记录，也可显式选择文本诊断。`fmt` 支持 `--workspace` 和可重复 `-p`，成员选择只接受一个 workspace 输入；多个显式文件仍可合并格式化。显式 `.scoop` 文件模式独立于 PM。

### 7.3 Swift 生产的 driver 交接

source 配置向编译器传递每个成员在 `[optimization]` 中选择的接收者训练或消费记录。它是当前 release 节点的编译输入，依赖版本求解及 lock 沿用原规则。详见实现规范 §2.19。

prepare 的 source 配置增加已展开的 Swift 声明及其诊断位置，保留 package 路径、product、linkage、format、bundle_id、inputs/env 和目标选择。PM 已知的本地／共享源码属性用于执行 6.3 的 lock 写入规则；不要求 driver 再解释原始来源声明。协议版本和配套命令在实际实现时同步演进，不预留一套可编辑的 Swift 图或第二份 lock。

`scoop` 将选定 Swift product 纳入现有跨根 ready queue；SwiftPM 负责其包内构建顺序，scoopc 不读取 Package.swift／Package.resolved。手写 extern 的 Scoop 编译可与 Swift 生产独立执行。全部实际 Swift 节点完成更新判断后，才能复用最终链接结果；相同配置共享结果，普通锁与 `--jobs` 协调见实现规范 2.7.1。

普通 build/run/test 以及 library build、`--emit-slib` 完成所选 source Cone 闭包内的 Swift 生产；library／emit-slib 交付 `.slib` 及配套 `<slib-stem>.native/`。后者包含实际库、同次生成的配套原生文件与资源，以及使用相对路径的 `native-outputs.json` 链接／部署描述；同一数据作为结构化 `native_outputs` 交给链接／部署工具。完整生产配方及 Swift 内容不进入 `.slib` 或 Scoop 语言编译键。普通项目构建按选定的预编译依赖路径自动消费相邻配套描述，包括第 9.1 节的随包静态库，并在交付新库时一并转交（实现规范 2.8.1）。显式 artifact-only link 通过 `--library-path` 消费已交付原生文件及描述，不调用 PM 或 Swift 源码编译。

check、doc、fmt、AST 观察和 LSP 只需展开后的语言输入，不启动 Swift 构建；members／metadata／resolve／fetch 只负责 Cone 来源与声明，不代替 SwiftPM 获取依赖。只有实际要求原生产物的 driver 请求才进入 Swift 节点。源码 package 默认也不构建 Swift，显式 `package --check` 通过普通 driver 验收时才使用同一生产流程。

## 8. 源码 registry

本节是本轮的客户端合同。registry service 只需托管普通文件，版本求解、下载、校验和缓存均在 PM 内完成；不要求服务端执行包查询、版本选择或下载重定向逻辑。发布者如何生成和上传这些文件单独由第 9 节定义。

### 8.1 静态读取协议

`registry = "local"`、`--registry local` 及显式的 `[registry] default = "local"` 选择 `$SCOOP_HOME/registry`（缺省 `~/.scoop/registry`）。使用同一格式 2 的配置、索引和相对归档路径，直接从该目录读取，不需要 HTTP 服务，离线也能首次读取。归档路径只接受仓库内的普通相对路径。远端地址规则不变。lock 记录来源 `local`、相对路径与摘要，缓存和准备记录按实际本机仓库目录区分。有效 lock 仍然可用，重新选版本时读取当前索引。发布不修改用户默认来源，不让本地同名包遮蔽其他来源。

本地发布的包中，显式来源保持不变。裸依赖按工具链与用户默认 registry 规则获取，未配置时使用官方地址，避免要求本机仓库另有全部公共库。需要本地版本的依赖明确写 `registry = "local"`，或按 §9.2 转换工作区的 path 依赖。

远端 registry base 是第 4 节的规范化 HTTP(S) 目录 URL，正式 registry 使用 `https://registry.scoop-lang.org/`。项目按第 4 节选择来源，lock 记录公开 base。base 下提供 `config.json`（完整内容为 `{"format":2}`），以及 `packages/<group>/<name>.json`；group/name 使用 canonical 文本，点不拆目录。索引为 UTF-8 JSON 对象，必需字段如下，格式 2 不接受未知字段。客户端只请求实际需要的包记录，不需要全局包列表或目录浏览，也不克隆完整索引。

```text
config.json
packages/org.example/json.json
archives/org.example/json/1.4.3.tar.zst
```

其中归档目录和文件名是示例，实际下载位置完全由版本记录的 `archive` 指定。`packages/org.example/json.json` 的内容示例为：

```json
{
  "format": 2,
  "group": "org.example",
  "name": "json",
  "versions": [
    {
      "version": "1.4.3",
      "kind": "library",
      "dependencies": [
        {"key": "scoop:scoop.core", "version": "=0.1.0", "source": {"kind": "sysroot"}}
      ],
      "archive": "archives/org.example/json/1.4.3.tar.zst",
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "yanked": false
    }
  ]
}
```

每个版本记录必需完整版本、kind、生产依赖、archive、sha256、yanked。可选的 `supported-targets` 从包清单导出。可选的 `native-archives` 按 canonical triple 存储对应静态库归档的 `archive` 和 `sha256`。PM 仅展开支持本目标的版本，版本选择、撤回与回溯仍遵守第 5 节。依赖条目必需key、version和source；source为`{kind="registry", registry=URL}`、`{kind="git", git=URL, commit=完整ID, subdir=目录}`或`{kind="sysroot"}`对应的JSON对象，不在索引内复制所依赖版本的归档位置。`sysroot` 表示裸依赖的默认查找规则，可用于任意包。它不保证消费者已安装该库。锁文件的 `sysroot` 则只记录实际选中的产物。隐式core在索引中展开为普通精确边。只给消费者解析生产依赖，测试依赖保留在源包清单中但不参与传递求解。executable 和 native-app 版本可发布，但不能作为普通依赖候选。

格式 2 的生产依赖记录可携带与清单同义的 `when` JSON 对象。源包和索引保留声明的所有目标分支，PM 在枚举候选的传递依赖时按消费目标筛选。若显式 core 带条件，索引保留该声明，未匹配时按隐式 core 规则取得精确生产边。索引和已选源码包的首次清单比对包含条件。

`archive` 是 HTTP(S) URL 或按标准 URL 规则相对 registry base 解析的引用，不能包含内嵌凭据或 fragment；允许归档位于其他静态站点。它不相对包索引文件或重定向后的地址解析。`sha256` 是实际 tar.zst 归档字节的 64 位小写十六进制摘要，示例值需替换为真实摘要。索引的 group/name 必须匹配请求，versions 可为空，完整版本文本不得重复；数组顺序不影响求解。依赖 key 不得重复，版本要求沿用第 2 节，不另设 registry 版本语法。

registry 客户端匹配 `NO_PROXY` 或 `no_proxy` 时，按逗号分隔条目，忽略各条目两端的空白和空条目。

读取只需普通 HTTP GET：首次使用某个 registry 取得 config，求解时按需取得包索引，选定版本后取得其归档。不要求 HEAD、Range、ETag、条件请求、压缩索引或 POST API；可通过普通静态文件服务器、对象存储或 CDN 提供相同文件。服务端应返回完整 JSON 和归档内容；HTTP 客户端可跟随标准重定向，但静态站点无需配置重写或重定向。404 表示所请求的 registry 文件/归档不存在，其他 HTTP、TLS、JSON 或归档错误正常报告；不切换到另一个 registry 猜测同名包。

普通 GET 在取得最终响应头之前遇到连接关闭、重置或断管时，可用新连接重试一次；这覆盖服务器关闭空闲连接与客户端复用之间的竞态。重试不复用已有空闲连接，不重做版本选择；第二次失败、HTTP 状态错误、TLS 错误及响应正文截断仍正常报告，不重放已开始读取的 JSON 或归档。正常请求继续复用连接，缓存命中不发起请求。

有效 lock 保留已选版本及 archive/sha256；已有源码缓存时不查询远端，新环境的 locked fetch 可读取索引来取得锁定版本的完整依赖 metadata。新的解析或 update 刷新所涉及包的索引，offline 只用本地已有索引/归档/源码。索引先供求解使用，不为了列出候选下载每个版本的源码。服务端应先提供归档，再原子替换对应包索引，避免索引引用尚未可下载的文件；单包索引的更新不需要全 registry 事务。

### 8.2 不可变发布与缓存

已发布版本的源码、依赖 metadata 和归档摘要不可更改；需要修复应发新版本。只有 yanked 状态可更新：新求解排除被撤回版本，现有 lock 可继续使用它，明确 `--precise` 仍不把撤回版本作为新选择。服务器应保留旧归档以支持既有 lock。

下载写入临时文件，完成一次 sha256 校验后解包并发布本地结果；正常缓存命中不重新读取归档/源码计算摘要。首次加载选中包时，检查有效 manifest 的 coordinate、kind、生产依赖与索引一致，复用该解析结果，不在 driver 或每个构建阶段重放。摘要用于下载内容完整性，不建立来源认证、签名信任链或运行时资格体系。

归档 reader 检查格式、边界和解包路径，拒绝绝对路径、路径逃逸、冲突条目与非法文件类型；这些是正常解包职责，不检查 owner、权限、inode 或输入目录的物理归属。实际缺失输入和 I/O 失败正常报告；不设计“外部破坏缓存后自动恢复”的独立流程。

### 8.3 已发布源码包的消费格式

共享源码归档为 zstd 压缩的 tar，根目录直接包含 `Cone.toml`、源码及随包资源，不额外包一层包名目录。归档包含普通文件和目录。清单使用 schema 1，定义一个 Cone；workspace 继承必须展开，不含 workspace、根 overrides 或 publish 配置。路径按包内普通相对路径表达，随包内容必须足够用于声明的源码/native 输入。

生产与测试依赖可保留裸版本要求、显式 registry 或完整 commit 的 Git，不能依赖发布者本地 path/artifact/default registry 配置。索引只列生产依赖，隐式 core 展开为精确依赖；源码中的普通 import、可见性和编译规则保持不变。消费者使用自己的 Cone.lock，归档不提供 Cone 依赖版本选择；Swift 原生构建根的 Package.resolved 属于 6.3 规定的生产输入。PM 在首次取得归档时将展开清单与索引匹配，然后把同一个共享源码目录交给构建；不需要先安装或调用 publish 工具。

### 8.4 包发现

Registry 根的 `packages.json` 是网站和 PM 共享的完整静态目录。保留网站的 `schema: 1`、`packages` 数组和每项的 `path`，增加根字段 `search: 1`。只有路径的旧目录须先重建，客户端遇到未知格式或损坏条目报告错误。空仓库有合法的空数组。build、run、test、resolve、fetch 和安装仍只用 §8.1 的稀疏索引和所选归档。

- 每包有 `group`、`name`、默认版本的 `description`、`categories`、`keywords` 及 `versions`。每版独立保存 `version`、`kind`、`yanked`、可选的 `supported-targets` 和该版的短描述、分类、关键词。无值的可选文本或列表可省略。旧网页的 `category`、`icon`、`color` 保留，未手工指定网页分类时展示当前版本的首个分类。旧简介作为作者未提供简介时的回退。完整介绍、联系人、依赖和归档数据不放进全局目录。
- `metadata/<group>/<name>/<version>.json` 是不可变详情，包含 `schema: 1`、`group`、`name`、`version` 和 `metadata` 对象，来自最终发布清单。详情的 `long-description` 按 §2.1 选择，保留 Markdown 与原始 `readme` 路径。撤回状态只取自可更新的目录。
- 先按目标过滤版本，再排除已撤回版本，优先最高稳定版，无稳定版时选最高预发布版。版本列表按 SemVer 降序，同优先级用构建元数据确定顺序。省略支持范围表示未限制，不能据此保证整张依赖图可解。全撤回的包保留历史，搜索隐藏，无版本的 info 报错并提示指定版本，精确 info 可查看撤回版。
- `scoop pm search [词 ...] [--category <值>] [--target <triple>]` 无词时列出所有匹配包。用 Unicode 小写和空白切词，各词须分别命中坐标、包名、所选版的短描述、关键词或分类之一。分类按全值匹配。完整坐标或包名精确匹配排在前面，其余按坐标排序。单独搜索 `group:name:version` 时匹配该版本，仍排除撤回或不支持目标的版本。长介绍不参与匹配。`scoop pm info group:name[:version]` 先查目录再读该版详情。
- 两个命令均接受 `--registry <URL|local>`、`--package-cache-dir <目录>`、`--offline` 或 `--refresh`、`--json`。显式来源优先，其次使用所在项目的 registry 默认配置、用户配置和官方站点。允许在无项目目录使用。命令只读项目，不求解、不获取依赖、不写清单或 lock。
- 文本默认简洁展示。JSON 顶层有 `schema: 1`、`registry`、`index`。search 的 `packages` 数组和 info 的 `package` 对象包含 `group`、`name`、`coordinate`（group:name）、`version`、`kind`、`yanked`、`supported-targets`（未限制为 null）、`description`、`categories`、`keywords`、`versions`。info 另有 `metadata` 和 `detail`。索引与详情状态含 `status`（local、downloaded、cached、revalidated、offline、fallback）和 `stale`。警告与错误默认用可读文本写 stderr，错误可用 `--diagnostic-format json` 切换为 §7 的机器诊断。无匹配成功返回空数组。

### 8.5 发现缓存

本机 local 直接读静态文件。HTTP 按规范化 registry 地址和资源路径隔离，复用包缓存、锁和原子替换。目录与详情各自保存数据和缓存响应头。按服务端 max-age 或 Expires 及 Date、Age 计算有效期，未声明有效期时每次检查。有效期内零请求，过期、no-cache 或显式刷新时优先使用 ETag 和 If-None-Match，其次使用 Last-Modified 和 If-Modified-Since。304 合并响应头并重新计算年龄，200 在完整读取并成功解析后替换。no-store 只用于本次请求并清除原快照。

网络中断、超时及临时服务错误可警告后使用快照。no-cache 和过期的 must-revalidate 禁止自动回退，stale-if-error 限制过期后可回退的秒数，未指定窗口时允许断连使用已有快照。无快照、非临时 HTTP 错误或无效内容报错，不覆盖旧数据或刷新时间。`--offline` 明确请求读取已保存的历史文件，不发网络请求，即使过期或要求重验证也可读取并标明状态，缺少所需文件报错。`--refresh` 与之互斥，跳过有效期但保留条件请求。

## 9. 源码打包与静态发布

`scoop pm package [成员路径] [-p group:name | --workspace] [--list | --check] [--target <triple>] [--target-dir <目录>]` 从同一文件清单生成或检查发布包。`--list` 显示转换后的清单和每份归档的成员。`--check` 先生成全套归档，再把共享源码和选定 triple 的归档解到独立目录，用临时 lock 做普通 release 构建。`--sysroot`、`--package-cache-dir` 和 `--offline` 适用于检查和来源选择。维护命令使用 `registry init/add/check/yank/unyank/reindex --root <目录>`。比较已接纳的目录时使用 `registry check --root <候选目录> --against <基线目录>`。附加 `--build-target <triple>` 时，检查命令在已展开的新版本中选择支持该目标的 Cone，使用临时 lock 做 release 构建。

`scoop pm package`为所选Cone在workspace（独立Cone即自身）的`target/package/<group>/<name>/`下产生`<version>.tar.zst`和`<version>.json`版本metadata，`--target-dir`可替换target根；多个成员不会因拼接包名而覆盖。归档根直接包含独立`Cone.toml`和该Cone的源码/资源。默认纳入Cone目录内的普通文件，排除`.git`、`.scoop`、`target`、`Cone.lock`及本次 package 输出（Cone 内单独指定的 target 目录一并排除）；`[publish] include`可显式列出完整相对文件/目录清单，exclude再排除子集，首版均不解释glob。排序稳定，归档中的owner/时间不承载本机状态。

共享源码归档包含所有已声明平台分支需要的 Scoop/native 源码、资源及随包头文件。第 9.1 节声明的静态库单独按消费目标归档。系统 native 库保留逻辑依赖，系统 SDK 由构建环境提供。绝对本机路径、未映射的包外文件依赖和无法移植的 native 参数使 package 失败，并指出条目。

现有多个 Cone 共用 `../../vendor` 的情况使用显式文件映射：

```toml
[[publish.files]]
from = "../../vendor/publicsuffix"
to = "vendor/publicsuffix"
```

from 是相对当前 Cone 的普通文件/目录路径，to 是归档内相对路径。不同映射不得重叠或覆盖包内已选文件；PM 按最长匹配前缀重写 manifest 的 native.sources/include、readme 以及受支持的 native 路径参数。不能解析/重写的路径参数直接诊断，不猜测 shell 文本。普通复制按实际 I/O 读出文件；symlink 按实际目标读取并写成普通归档内容，遍历循环/I/O 错误照常报告，不进行文件系统来源审计。

Swift 原生库第一阶段实现后，源码包同样包含 `native.swift.package` 所需清单、源码、资源及附加 inputs，覆盖已声明平台分支；排除 Swift scratch、`.build` 和生产输出。可按上述映射改写 Cone.toml 中的 package／inputs 路径，但不解析改写可执行的 Package.swift。Swift 本地 path 依赖须以包内可用的相对布局交付，作者负责使清单中的路径在发布后仍成立；远端依赖由 SwiftPM 按随包有效 Package.resolved 选择。不隐式 vendor 整个 Swift 远端依赖图，也不把 Swift lock 当作应排除的 Cone.lock。默认打包不启动 Swift 检查清单，实际独立构建由显式 package --check 验证。

打包后的清单展开 workspace 继承，移除 workspace、overrides、publish 配置和本机 locator。生产、测试与构建依赖表都必须能独立消费。path 依赖必须声明发布用的 version 要求。普通打包将它转换为显式的默认 registry 依赖，§9.2 的本地发布则将它转换为 local 依赖。Git依赖按原声明来源解析为完整commit，浮动tag/branch不能原样发布；未写version时补入该commit清单的精确版本要求。可复用来源匹配的lock选择，不能将根override的替换源写成原Git来源的发布结果。artifact依赖没有可移植源码替代，源码package拒绝它，作者需改成明确的源码依赖。消费者不继承发布者的Cone.lock或本地覆盖。

生成独立清单时，2.2 的 `when` 随所属生产、测试或构建依赖一起保留。发布来源的转换覆盖所有声明分支，实际消费和显式 `package --check` 使用各自请求的 target。

`package --list` 输出最终文件清单和改写后的 manifest；默认 package 进行清单、依赖可发布性和归档检查，不隐式运行编译。`package --check` 先为已生成归档解包后的独立Cone解析消费者可用的来源，生成本次检查用的临时lock，再显式调用普通driver做一次`--locked`构建；不把发布者的path/override带入该检查。生产源码及工具保持原位，不通过隐藏原输入制造验收。该构建不会证明所有其他 target 都已验证，结果须标明实际 target。

`scoop-pm registry add --root <directory> <archive>` 读取源码归档的展开清单，按第 9.1 节收齐该版本声明的目标归档，生成版本 metadata。已存在的完整版本报错。添加新版本依次写全部归档、版本详情、单包索引、全局目录，各文件原子替换。`registry yank/unyank` 更新单包状态并同步全局目录。使用包锁和目录锁协调写入。已发布版本的短描述、关键词和分类可以直接从目录复用，版本成员与撤回状态始终以单包索引为准。目录更新中断时可用 `registry reindex --root <目录>` 依据稀疏索引和详情重建，缺失详情由对应源码归档补齐。

正式 registry 以 Cloudflare R2 bucket 为发布存储。维护工具从桶中读取当前单包索引，复用上述命令生成候选。先以仅创建方式写入全部新增归档，再按读取时的 ETag 条件替换该包索引。首次创建索引要求对象尚不存在。并发冲突后重新读取索引再应用操作。撤回和恢复只条件更新索引。读取协议只使用公开 base，bucket 名、S3 API endpoint 和维护者的写入配置属于部署环境。

### 9.1 按目标分发随包静态库

是否取得目标文件由命令用途决定。包括 Wasm GC 在内，构建、运行、测试与交付 SLIB 均按所选 triple 取得已绑定归档。没有文件绑定的 SDK 系统库无需下载。根检查只要求前端输入，冷依赖生产需要的头文件随源码或 SDK 提供。

本节定义随包静态库的声明、发布与消费合同。schema 1 的 `Cone.toml` 新增可选的 `[cone].supported-targets`，表示该版本支持的消费目标。值为非空数组，各元素取自 Scoop 目标目录的 canonical triple，重复或使用别名均报错。省略表示版本本身未限制目标。依赖和源码条目的 `when` 仍在所选目标内筛选各自的输入。工作区成员、path、Git 和 registry 源码 Cone 使用相同语义。[目标目录](../../compiler/target-data/targets.toml)

语言规范 12.2.3 的 `[[native.libraries]]` 在显式 `kind = "static"` 时可增加 `files` 表，键为 canonical triple，值为 Cone 根内的相对文件路径。有效目标取 Cone 支持范围与该条目 `when` 的交集。发布时按目标目录检查覆盖，每个有效目标都须有对应文件，范围外的键、空表及同一逻辑库在同一目标绑定不同文件均为声明错误。选中绑定的文件缺失时报错。省略 `files` 的条目沿用已有的显式库目录及系统库查找规则。头文件沿用 `native.include`。

registry 使用格式 2。每个版本有一份共享源码归档，以及可选的 `native-archives` 表，按 triple 给出该目标全部随包静态库的归档 URL 和 SHA-256。源码归档保留完整清单和各平台源码，已声明的静态库文件仅进入对应目标归档。版本索引包含清单声明的 `supported-targets`，PM 在下载前筛选候选。新增或替换已发布版本的目标或归档需要发布新版本。清单、索引及静态目录示例见 [registry 发布设计](../package-manager/REGISTRY-V1.md#34-按-triple-发布静态库)。

`Cone.lock` 使用格式 2。每条 resolution 已有 canonical target，其 registry 节点固定源码归档的 URL、SHA-256，以及该目标实际选中的可选 `source.native = { archive, sha256 }`。求解、下载、离线模式与 prepare 的交接见 [PM 设计](../package-manager/DESIGN.md#21-按目标求解和获取静态库)。PM 交付源码节点和选中的原生文件位置，driver 负责把逻辑库绑定到这些文件。registry 携带预编译 `.slib` 留待后续设计。

### 9.2 发布到本机仓库

```sh
scoop pm publish --registry local
scoop pm publish -p dev.tools:lint --registry local
scoop pm publish --workspace --registry local
scoop pm add dev.tools:utils --version 0.1.0 --registry local
```

`publish [目录或 Cone.toml] --registry local` 复用 package 的成员选择、文件映射、独立清单和全部目标归档。必须显式指定目的地，首版仅接受 local。带版本要求的 path 依赖转为同一 local 仓库依赖，缺少版本仍报错。发布不递归发布未选成员。

仓库首次使用自动初始化。自动初始化与 `registry init` 在同一把目录锁内检查或创建 `config.json` 并初始化搜索目录。并发初始化时只有首个创建者写入配置，后续调用校验已有配置。

每个版本按 §9 写归档、详情、稀疏索引和搜索目录，沿用 §8.2 的不可变版本规则，多个成员逐个发布。已有归档仍可由 `registry add --root` 导入。发布保留工具声明，不安装或启动工具，不改项目依赖或 lock。

## 10. 命令与失败行为

`scoop pm resolve/fetch/update` 以及自动准备依赖的 `scoop build/run/test/check/doc` 在人类可读模式下向 stderr 报告实际的 registry 网络活动。更新索引时显示 registry 地址。获取归档时显示 Cone 坐标，原生归档另带目标 triple。终端原地刷新下载量、总量、进度条和速率，没有 Content-Length 时仅显示已下载量与速率。CI、重定向和简单终端使用限频的逐行记录。成功下载后汇总不同 Cone 坐标数、归档数、实际接收的归档字节和耗时。仅更新索引不产生下载汇总。缓存命中不产生进度，失败或中断结束动态行，不输出成功汇总。

`--json`、`--diagnostic-format json`、`--message-format json` 和 IDE 使用的结构化命令不输出人类可读进度。普通命令原有的 stdout 结果与错误诊断保留。

| 命令 | 行为 |
| --- | --- |
| `scoop pm new --workspace <dir>` | 建立 virtual workspace；不隐式创建业务成员 |
| `scoop pm members [--json]` | 本地发现和展开成员，供 CLI/LSP/formatter 使用，不求解或联网 |
| `scoop pm add/remove …` | 编辑指定成员的依赖声明，保留无关 TOML 内容与注释；不隐式下载或更新 lock |
| `scoop pm resolve` | 按根/用途/target 求解并准备所需来源，发布 lock |
| `scoop pm fetch` | 按现有 lock 获取所选闭包；相当于只准备依赖的 locked 模式，不编译 |
| `scoop pm update [--package group:name] [--precise value]` | 对所选解析单位更新版本/ref，显示 lock 的变化 |
| `scoop pm deps [--why group:name] [--json]` | 只读现有精确图和本地约束说明；缺少适用lock则提示resolve，不隐式更新 |
| `scoop pm locked-purposes <lockfile> --target <target>` | 供编辑器用 JSON 读取已有 lock 在指定目标下的成员用途 |
| `scoop pm search [词 ...]` / `scoop pm info group:name[:version]` | 按 §8.4 在本地检索静态目录或查询版本详情 |
| `scoop pm metadata [--offline]` | 按locked规则返回第7节的数据，不改写lock；offline时也不下载，缺少必需来源则提示fetch |
| `scoop pm package [--list] [--check]` | 生成或检查源码包 |
| `scoop pm publish --registry local` | 发布所选成员到本机仓库，见 §9.2 |

根选择沿用第 3 节，PM 命令用 `--purpose production|test`，默认 production；update 的 `--package` 指待更新依赖，与选择根的 `-p` 区分。target 默认使用本机的 canonical Scoop target，可显式指定。resolve/update/prepare 支持第 6 节模式；members、清单编辑与 formatter 不需要依赖成功解析。

`scoop clean`在manifest/workspace模式只通过本地成员发现定位workspace的target目录，不求解、不获取依赖、不删除Cone.lock或全局PM缓存；单文件仍使用其既有target根。若用户显式`--target-dir`，按该路径清理原有输出范围。

`deps --why <group:name>` 对包含该包的每个选中解析单位输出锁定版本/来源、所有直接约束边、声明位置，以及从根到各约束边的一条确定路径。测试边和宿主构建边明确标记。根自身说明为选中的 root。解释的是当前 lock 和有效声明，不保存历史求解轨迹，也不声称保留的版本一定是远端最新版本。该命令始终只读本地来源，不下载、不展开缺少的远端源码、不更新 lock；缺少源码/索引提示 fetch，声明已不满足 lock 则要求 resolve。`--json` 输出 `format/resolutions`，每个 resolution 包含 `root/purpose/target/selected/source/requirements`（root/selected 为精确坐标），要求记录包含 `from/path/versions/source/test/origins`；origin 使用无损 host path 与声明 span。普通不带 why 的 deps 仍只需读取锁定图。

`metadata` 返回与 prepare 相同的版本 1 `PreparedWorkspace` JSON，接受本地根/成员、用途、target、sysroot、artifact search roots、lockfile 和 PM cache 选择；始终要求已有且满足声明的锁定记录，不写 lock。`--json` 同时选择结构化错误，供 LSP 消费。在线时可获取已锁定但本机缺少的来源；`--offline` 只使用已展开的 Git checkout 与 registry 源码目录，不能从已有 Git objects 或源码归档隐式展开缺少的来源，缺少时明确提示 `scoop pm fetch`。有效的本地准备记录沿既有更新规则直接复用；普通 metadata 缓存写入不修改项目声明或依赖选择。

清单编辑使用 `scoop pm add <group:name> [input]` / `remove <group:name> [input]`，可用 `-p group:name` 选目标成员；默认发现与成员选择沿用 workspace 规则，必须唯一选中一个 Cone，多成员默认选择要求显式 `-p`。`--purpose production|test|build` 选择依赖表。add 的 `--version` 是完整版本要求；`--path`、`--git`、`--github`、`--registry`、`--artifact` 选择来源，Git 另接受 branch/tag/rev/subdir。无来源时按普通声明默认来源处理，必须给 version；不联网推测版本。`--inherit` 写入完整的 `{ workspace = true }`，不能与 version/source 混用，必须能从所属 workspace 继承该 key。path/artifact 及本地 Git 路径以调用 cwd 为基准，写成相对目标成员的路径。

add 新建或整体替换所选表中的该条声明，不隐式合并旧来源字段；保留该条的行注释及无关 TOML 内容、顺序和注释。remove 删除所选表中的该条，不修改另一用途或 workspace.dependencies；缺少该条时报错。编辑仅验证新清单及 workspace 继承的合法性，不要求声明的包/路径当前可获取，不编译、不读写 lock。

add/remove 先验证拟写的 TOML，再原子替换该 manifest；解析由后续 resolve/build 触发，避免承诺 manifest 与 lock 的跨文件事务。取消、网络失败、无解和工具退出均明确返回失败；已有可用 lock、下载结果或构建结果只按各自成功边界发布。没有成功准备结果时 driver 不运行旧程序充当本次成功。

### 10.1 用户工具安装

```sh
scoop install dev.tools:hello
scoop install scoop:scoop-codec-generator
scoop install dev.tools:hello:1.2.0 --registry local
scoop install --path . -p dev.tools:lint
scoop install --list
scoop uninstall dev.tools:lint
```

`install` 选择一个 `kind = "executable"` 的 manifest Cone，用宿主目标的 release 配置构建。路径模式使用普通 workspace 选择和 lock，可用 `-p group:name` 指定成员。坐标模式与路径模式互斥，按 `--registry`、用户默认值、官方地址的顺序确定一个来源，不读取当前项目。省略版本选择支持宿主且未撤回的最高稳定 executable 版本，指定三段坐标则精确匹配（含预发布版本）。PM 以该版本为根求解生产依赖。锁与最终输出位于包缓存下的独立安装目录，不写入共享源码。按坐标安装时，中间产物和生成器使用 `SCOOP_CACHE_DIR` 或平台默认缓存目录，避免把原生编译工作目录嵌套在 registry 版本目录下。路径安装沿用项目的构建缓存。生产依赖仍限 library，生成器按 §2.5 处理。两种模式均支持 `--offline`。

在可执行 Cone 的 `Cone.toml` 中可以同时声明独立命令和 Scoop 子命令。

```toml
[tool.install]
bin = "lint"
subcommand = "lint"
```

未声明该表时只安装名为 Cone name 的 bin。声明后只安装列出的入口，至少一项，支持 `bin`、`subcommand` 和 `generator` 各一个字符串，可组合。名字是单个可移植文件名，使用 ASCII 字母、数字、点、下划线及连字符，以字母或数字开头，禁止尾点。扩展名按宿主追加。三个入口分别位于安装 home 的 `bin/<name>`、`commands/scoop-<name>`、`generators/<name>`。例如 `scoop:scoop-codec-generator` 声明 `generator = "scoop.codec"`，对应 `@GenerateWith("scoop.codec", …)`。工具协议及查找顺序见实现规范 §2.7。普通构建和依赖获取不触发安装。

成功构建后按 `group:name` 记录版本和入口。不同包不能占用同一入口，不覆盖已有无关文件、工具链命令或内置子命令。同包重装更新全部入口，移除不再声明的旧入口。构建或安装失败保留旧安装。list 显示坐标及全部入口，uninstall 只移除指定包的入口和登记，均无需项目或联网。

## 11. 缓存与可测试性

### 11.1 跨项目共享目录

PM cache 默认根目录为 `~/.scoop/packages/`，与安装根下的 `bin`、`lib`、`src` 等发行资源分离；不在每个项目中复制下载包。CLI `--package-cache-dir` 优先于 `SCOOP_PACKAGE_CACHE_DIR`，再使用默认值，prepare请求携带最终位置。移动该目录只改变本机来源定位，不修改Cone.lock或语言身份。

```text
~/.scoop/packages/
  registry-v6/<registry-id>/
    discovery/packages.json
    discovery/metadata/<group>/<name>/<version>.json
    index/<group>/<name>.json
    cache/<group>/<name>/<version>.tar.zst
    cache/<group>/<name>/<version>.json
    cache/<group>/<name>/<version>/<triple>.tar.zst
    src/<group>/<name>/<version>/
    native/<group>/<name>/<version>/<triple>/
  git/<repository-id>/
    db/
    checkouts/<full-commit>/
  records/
```

registry-v6 的版本 JSON 保存发布元数据、清单原文与按工具链目标目录展开的清单。展开结果随源码条件使用的目标目录更新，包括目标标识、规范名称及 os、arch、env。读取缺少目标目录键或键已变化的旧记录时，PM 按当前目录从记录内的清单原文重新解析，在该包版本的归档锁内原子更新记录。此更新也适用于离线使用，不访问网络、不重新读取源码或解包。目录键不变时直接复用已有展开结果。discovery 下的每个文件包含数据与缓存响应头。

registry-id和repository-id是规范化来源URL的SHA-256目录键，只用于避免名称/路径冲突，不是来源认证。registry缓存键为`(registry URL, group, name, exact version)`；不同registry的同名同版本不能共用槽位。Git object库按repository复用，checkout按完整commit复用；subdir只选择其中一个Cone，不再复制仓库。lock中的registry摘要是下载输入，在首次下载时校验，缓存命中不重新hash；同缓存键出现不同声明摘要是不可变版本记录冲突，报告错误，不覆盖已有版本或尝试修复其内容。

多个项目的相同registry版本直接使用同一个解包目录；相同Git commit直接使用同一个checkout。PM管理的源码目录作为共享输入使用，构建输出写入已有构建cache和用户target目录，不能写回共享源码目录。需要修改依赖时使用本地path/根override，不把一次项目修改传播给所有消费者。这里不引入chmod、owner、inode或symlink来源检查。

以来源/版本（Git以仓库/commit）为单位的普通文件锁协调下载和展开：获取锁后先检查结果是否已经存在，成功则复用，否则获取到临时位置、完成正常读取/下载检查后原子发布。一个版本的失败不覆盖已发布的其他版本；两个项目同时首次请求同一包只需要一份成功结果。不在每次项目clean时清空全局PM cache；构建clean仍只处理其原有输出范围。

相同源码版本不保证编译结果相同。driver继续以target、工具链、profile、源码/native有效配置和实际精确依赖结果判断共享，不能只按`group:name:version`取`.slib`。多个项目的path依赖也不会仅因坐标相同而合并源码目录。

### 11.2 更新判断与独立测试

PM 的缓存保存 manifest 展开记录、registry metadata、Git objects/checkouts、解包源码与本地准备结果；driver 保留已有 Cone 编译、native 和链接缓存。两者共享“先判断更新，再读取内容或准备输入”的规则，不互相读取命中产物作内容复核。

解析缓存区分 root/purpose/target 及实际依赖声明/来源；构建缓存继续区分实际依赖结果和 profile。配置、lock 或本地 manifest 改变才更新相应投影；源文件正文变化不应触发版本重新选择。普通缓存目录并发以文件锁协调；输入变化、缺失输入和实际失败按既有规则处理。

manifest、用户配置与预编译 artifact 摘要的解析记录按各自输入键加锁；锁覆盖读取已有记录、未命中时的解析及原子发布。不同 prepare 请求或项目同时首次读取同一输入时，后取得锁的请求直接复用已经发布的记录，不再替换其他进程正在读取的同键文件。不同输入键独立并行；该协调不改变更新判断、不读回产物作内容复核，也不增加重试或缓存修复流程。

prepare 的本地记录按规范化请求位置、成员选择、purpose/target、sysroot/search roots、有效 PM cache、工具版本和源码条件的目标目录区分。更新记录保存本次读取的配置、manifest、artifact 和 lock 的 mtime/大小，以及成员发现过程中不存在的候选清单/用户配置；新增 workspace 或配置同样使记录失效。先检查这些更新信息，命中后直接读取并交付已有准备结果，不重读 TOML、不展开继承、不遍历版本约束，不读取 Scoop/native 源码正文。locked/offline 不改变已经成功准备且输入未变的结果；源文件内容变化留给 driver 的构建缓存处理。

解析器测试使用内存 metadata 图；Git 测试使用本地仓库；registry 测试使用本地 HTTP 静态服务。绝大多数 PM 测试不需要 LLVM、runtime 或调用 `scoopc`。少量正式 CLI fixture 验证 prepare → driver → 编译/链接和离线消费；普通库行为继续放 Cone tests。不引入包授权、来源防伪、资源计费或通用任务执行框架。

### 11.3 Swift 原生生产的失效

Swift 生产记录由 driver 持有，与 Cone 解析及 Scoop 编译记录分开。配置键包含包路径／product、目标／部署、SDK／工具链、profile、linkage／format 和 Cone.toml 中的 inputs/env。包根递归观察，跳过 `.git`、`.build` 和本次构建缓存；包外本地／editable 依赖、framework、宏／插件输入由 inputs 显式列出。目录变化重新枚举，覆盖嵌套增删和重命名；不读取 Package.swift 推导 target/exclude，也不调用 dump-package／describe／show-dependencies。包内未选文件变化也可使这一粗粒度生产节点失效。

Package.resolved 的存在状态及 metadata 是普通输入，远端版本选择继续属于 SwiftPM。Scoop 不根据远端最新版本失效；本地修改依赖 checkout 时必须把该路径加入 inputs。最终链接依赖在 Cone 的 native.libraries 声明，私有 framework 打包清单在 bundle metadata 声明，二者不从 Swift 包图推导。具体合同见实现规范 2.7.1、2.8.1。

输入未变且所需库、framework 文件及资源存在时直接复用，不执行 SwiftPM 空构建，不读取源码正文或库内容、不探测工具、不复制输入／输出。Swift 实现变化只使相应 native 结果和最终链接／部署更新；逻辑 native requirement 不变时不重编 Scoop `.slib`。Scoop 源码变化不重建未变的 Swift product。实际缺失输入、失败不发布及普通并发协调沿现有规则，不能在失败后继续链接旧结果。

验收使用真实 Swift 工具、真实依赖变化和工具调用计数。保持源码、工具与原产物在位，覆盖本地传递依赖、发现集合、lock、资源／插件声明输入、无变化命中、并发和失败；不通过移走输入或破坏缓存构造恢复要求。具体矩阵见 [Swift 设计第 10 节](../swift-libraries/DESIGN.md#10-诊断与验收)。
