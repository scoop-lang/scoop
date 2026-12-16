# Scoop 包管理设计与实施步骤

普通版本依赖依次采用 Cone、workspace、用户配置的 registry，缺省为 `https://registry.scoop-lang.org/`。裸版本依赖优先使用匹配的预编译产物。指定 `registry = "local"` 可直接消费用户目录中的格式 2 仓库。


M63 完成了 workspace、版本求解和构建工具接入。2026-12-09 的扩展支持按消费 triple 发布、锁定和取得静态库。独立的 `scoop-pm` 处理依赖来源、求解、`Cone.lock`、源码打包和本地索引维护。`scoop` 按 PM 交付的精确图调度构建和链接，`scoopc` 编译单个 Cone。[包管理规范](../specs/SCOOP-PACKAGE-SPEC.md) · [实施记录](PROGRESS.md)

正式 registry 使用 `https://registry.scoop-lang.org/`，从 R2 公开提供格式 2 的静态文件。项目按既有来源规则选择 registry，PM 将规范化的公开 URL 写入锁文件。维护工具单独向 R2 写入归档和包索引。[registry 设计和分阶段计划](REGISTRY-V1.md#8-实施顺序与验收) · [R2 发布指南](../../tooling/registry/README.md)

## 1. 为什么这样拆分

M63 复用 `compiler/scoop/src/graph.rs` 的 `ResolvedBuildGraph` 保存 root、节点、边和依赖优先顺序，`schedule.rs` 调度单 Cone 编译。普通项目的发现和选择已移至 PM；driver 的 `discovery/` 将精确图投影到现有调度，只保留独立单文件的产物查找。

原始包声明与已解析单 Cone 配置已分开，machine protocol 19 用 `ExpandedCone` 交付已绑定配置，并保留 Windows 分支的 C++ driver locator，child 不再读取原 manifest。独立 PM 已能准备完整图，普通构建入口已消费该结果；`compiler/analysis/src/workspace/` 也已通过离线 metadata 接入锁定项目模型。`scoopc` 不读取包声明或 lock，也不根据版本要求匹配产物；旧的独立 manifest 入口已删除，普通 Cone 统一由 `scoop` 传递具体编译参数。

```mermaid
flowchart TD
    Command["scoop build/run（包括无 lock 的首次调用）"] -->|prepare 请求| PM
    Manifest["Cone.toml 与 workspace"] --> PM["scoop-pm"]
    Remote["Git 与静态 registry"] --> PM
    Lock["Cone.lock"] <--> PM
    PM --> Prepared["精确图与本地已展开输入"]
    Prepared --> Driver["scoop 构建缓存与调度"]
    Prepared --> IDE["LSP 本地项目模型"]
    Driver --> Compiler["scoopc 单 Cone 编译"]
    Compiler --> Slib["精确依赖 .slib"]
    Slib --> Link["链接与运行"]
```

`Cone.lock` 适合提交到仓库，不能记录下载到哪台机器的哪个缓存目录，也不应把不断变化的源码/native 构建配置全部复制进去。因此增加的 `PreparedWorkspace` 只是 PM 对 lock 和现有清单的一次本地展开响应：源码位置、实际配置、精确边。driver 消费确定的结果，不理解 ref 更新、版本范围或 registry HTTP。响应可按普通更新规则缓存，不是一份需要用户同步维护的新清单。

这仍需要修改 driver 的图输入、单 Cone 请求和多根结果管理；不会做到完全零改动。修改集中在边界，不进入名称解析、类型系统、IR、单态化、codegen 或 runtime。`scoopc` 的 machine request 与显式 single-file 调用保留低层用途；不保留另一套 manifest 构建入口。artifact-only 链接继续消费具体产物。

## 2. 关键决定

| 问题 | 决定与原因 |
| --- | --- |
| 同包多版本 | 每个程序的闭包中 `group:name` 唯一；不改变现有语言/链接身份规则 |
| workspace 是否全局统一版本 | 按 root/purpose/target 求解，一份 lock 存多个闭包；互不链接的程序不应互相制造冲突 |
| 默认版本策略 | 保留有效锁定选择；新解析与 update 偏好较新的满足全图约束的版本，必要时回溯 |
| 没有可行版本 | 报告要求和依赖路径；不能静默忽略某条要求 |
| 配置格式 | 声明式 TOML；显式 workspace 继承，不使用可执行 manifest 或任务脚本 |
| Git 版本 | 明确 ref，锁完整 commit；version 检查该 commit 的 Cone 版本，不扫描 tag 推测发布约定 |
| Registry | 静态 HTTP 索引加源码 tar.zst；先根据小型 metadata 求解，再下载所选源码 |
| 全局源码缓存 | 默认`~/.scoop/packages/`；同registry的同包版本、同Git仓库的同commit跨项目共用，不复制到各项目 |
| 依赖身份 | `group:name:version` 保持；source 另外参与选择/缓存，同坐标不同来源必须显式处理 |
| 本地修改远端依赖 | 只允许根 overrides 一致替换来源，仍满足原版本要求 |
| 测试 | 测试根自己的闭包；普通生产请求不解析测试 deps，不连带下载或失效 |
| 尚未发布 | 一次性更新现有清单和协议，不维护旧字段和新语义的并行路径 |
| 发布范围 | PM 提供静态索引读取、源码打包、索引维护和本地发布。主驱动安装用户工具。远端上传沿用独立维护工具 |

最容易遗漏的两点是“多个解析闭包中的同一个 Cone”及“.slib 已固定的依赖”。前者可能需要以不同上游版本分别编译，不能跨根仅用 ConeIdentity 去重；后者即使版本范围兼容，也不能修改 lock 后继续冒用已绑定其他依赖的旧二进制。两者都复用现有实际依赖结果参与构建键的原则，不修改实体 ID。

### 2.1 按目标求解和获取静态库

作者清单、按 triple 拆包的实际路径，以及 scoop.ui／scoop.graphics 的采用方式见 [registry 设计 §3.4–3.5](REGISTRY-V1.md#34-按-triple-发布静态库)。

**选版本。** PM 将请求中的目标规范化为 Scoop 的 canonical triple，优先复用本目标仍有效的锁定选择。需要求解时，从包索引读取每个版本的 `supported-targets`，省略该字段的版本可参与任一目标的求解。对合格候选按该目标展开依赖的 `when`，沿用 SemVer、yank 和全图回溯规则。`update --precise` 指定的版本也须支持消费目标。根、path 或 Git Cone 在展开清单后做同样的目标检查，来源覆盖后的候选也要适用于该目标。无解诊断指出依赖路径、版本要求、请求的 triple 和候选声明的目标。

例如，应用要求 `org.example:draw` 的 `^1.4.0`。若 1.4.1 仅支持 iOS 真机，1.4.0 同时支持真机和模拟器，在没有旧 lock 和其他约束时，`aarch64-apple-ios` 选 1.4.1，`aarch64-apple-ios-sim` 选 1.4.0。两个结果各自写入该应用的目标 resolution。模拟器若明确要求 `=1.4.1`，在读取索引后即可报错，此时没有请求任何版本的归档。

**锁定下载项。** 对全图选中的每个 registry 版本，从索引取共享源码的 `archive`、`sha256`，再按 resolution 的 target 精确查找 `native-archives[target]`。有记录就将这一项写入节点的 `source.native`，没有随包静态库则省略该字段。首次取得源码时，沿现有清单与索引比对一并核对支持范围和有随包文件的目标集合。以下摘录模拟器的锁定记录，应用根和 core 节点略。归档及摘要对应 [registry 索引示例](REGISTRY-V1.md#34-按-triple-发布静态库)。

```toml
format = 2

[[resolutions]]
root = "."
purpose = "production"
target = "aarch64-apple-ios-sim"
root-coordinate = "org.example:viewer:1.0.0"

[[resolutions.nodes]]
coordinate = "org.example:draw:1.4.0"
kind = "library"
dependencies = ["scoop:scoop.core:0.1.0"]
test-dependencies = []

[resolutions.nodes.source]
kind = "registry"
registry = "https://registry.scoop-lang.org/"
archive = "archives/org.example/draw/1.4.0.tar.zst"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
native = { archive = "archives/org.example/draw/1.4.0/aarch64-apple-ios-sim.tar.zst", sha256 = "2222222222222222222222222222222222222222222222222222222222222222" }
```

**按操作获取。** 选择依赖图只用索引，源码和静态库在图确定后按下表获取。`native` 记录确定可下载的字节，本机文件可以在随后第一次链接或显式 fetch 时取得。

| 操作 | 所需归档和结果 |
| --- | --- |
| `pm resolve`、仅需语言输入的 `check`／`doc` | 准备所选版本的源码，锁定该目标的静态库归档。仅检查或生成文档时无需下载 `.a`。 |
| `pm fetch` | 为所选 resolution 备齐源码和锁定的目标归档，供以后离线构建。 |
| `build`／`run`／`test` 的最终链接，或 library／`--emit-slib` 交付配套文件 | 在同一次 prepare 请求中表明需要原生文件，只取本目标尚未缓存的归档。 |
| `pm metadata --offline`、本地成员发现和格式化 | 沿现有命令使用本地项目模型或源码选择，均无需静态库归档。 |

以示例中的 draw 为例，冷缓存的模拟器 `resolve` 读取 config 和包索引，并下载 `1.4.0.tar.zst`。随后 `fetch --locked` 只补 `aarch64-apple-ios-sim.tar.zst`。若真机也固定使用 1.4.0，则首次真机链接只需再取 `aarch64-apple-ios.tar.zst`。

`--locked` 需要当前 root、purpose、target 的有效记录，允许联网补取已锁定而本地缺少的文件。新环境可读取该锁定版本的索引 metadata，下载位置和摘要仍须与锁一致。`--offline` 使用已有索引、源码和目标归档，按操作报告缺少的具体包、triple 或归档。`--frozen` 同时要求有效锁和本地输入。锁定的撤回版本仍能 fetch。已选归档发生 404、摘要不符或缺少声明的文件时，该请求失败。本次所需获取全部成功后才发布新的 lock 或准备结果，已成功写入的 lock 可供后续重试。

**缓存和链接。** 共享源码的缓存键沿用 registry URL、group、name、version。静态库在独立目录按同一键加 triple 缓存。真机与模拟器可并发复用同一份源码，各自展开到自己的原生目录。同一个归档的首次获取用普通文件锁和临时目录协调，校验下载摘要后发布。已有解包结果直接复用。prepare 缓存须区分只需源码与需要原生文件的请求。

PM 将选中的逻辑库名和具体文件位置随源码节点交给 `scoop`。registry 文件相对于该目标的原生目录，path 和 Git 文件相对于各自的 Cone 根。`scoop` 通过已有原生库绑定将它们沿依赖闭包传到最终链接。实际文件的格式、目标 ABI 和部署版本由既有链接流程检查。两个依赖为同一逻辑库提供不同文件时，报告双方来源。只改静态库内容会更新最终链接或 `.native/` 配套输出，复用源码和逻辑需求均未变的 Scoop 编译结果。[原生文件绑定合同](../specs/SCOOP-IMPL-SPEC.md#281-swift-原生库的链接与发布)

### 2.2 下载进度与锁文件更新

PM 在通过索引缓存与离线判断后，按 registry 地址报告一次更新。在源码与当前 triple 的静态库共用的 HTTP 读取循环里计量压缩字节，沿用安装器的单行刷新方式。交互终端最多每 100 ms 刷新一次，管道和 CI 只写开始、完成及长传输的低频进度。成功汇总按完整坐标去重，同一 Cone 的源码和静态库占两个归档，字节都计入。索引 JSON 和本地解压不计入下载量。

`scoop pm` 直接继承 stderr。自动 prepare 同时读写三个管道，人类模式下 driver 用子进程环境 `SCOOP_INTERNAL_PM_PROGRESS` 指定 `tty` 或 `plain`。PM 在 stderr 的进度行前加 ASCII RS（0x1e），行以 LF 分隔，动态行在 LF 前保留 CR。driver 在排空管道时即时消费这些行，转发动态行时去掉 LF，其他字节原样交给既有诊断读取器。JSON 诊断中的控制字符会转义。普通 prepare、结构化输出与语言服务均不启用此通道。没有额外的 IPC 文件、事件服务或协议版本变化。

锁文件事务在独占锁内先看 TOML 顶层格式。旧格式 1 没有可复用的选择，正常 resolve、update、fetch 和构建通过现有求解与原子发布路径生成格式 2。旧文件在失败时保留。普通 fetch 遇到缺失锁文件仍报错，显式锁定模式和只读接口不隐式求解或写入。未知的新格式和当前格式错误继续按原诊断处理。

## 3. 从其他工具借鉴什么

| 来源 | 可借鉴部分 | Scoop 的取舍 |
| --- | --- | --- |
| Cargo | [workspace 共享字段](https://doc.rust-lang.org/cargo/reference/workspaces.html)、[锁定优先与版本回溯](https://doc.rust-lang.org/cargo/reference/resolver.html)、[sparse index](https://doc.rust-lang.org/cargo/reference/registry-index.html) | 保留声明式输入、显式继承和小型索引；不采用其允许不兼容版本共存的规则，也不将整个 workspace 绑定成单一求解结果 |
| SwiftPM | [根据全部要求解析并记录 Package.resolved](https://github.com/swiftlang/swift-package-manager/blob/main/Sources/PackageManagerDocs/Documentation.docc/ResolvingPackageVersions.md)、[Git 包与 registry 源码归档](https://github.com/swiftlang/swift-package-manager/blob/main/Documentation/PackageRegistry/PackageRegistryUsage.md) | 借鉴应用级一致选择与源码获取；保持 Cone 一个基本单位，不增加 package/product/target 三层，不采用 Swift 可执行 manifest |
| Maven | [dependencyManagement/BOM 与依赖调停](https://maven.apache.org/guides/introduction/introduction-to-dependency-mechanism.html) | 借鉴共享依赖声明；workspace.dependencies 只供显式引用，不复制父 POM 继承体系或 nearest-wins |
| Gradle | [version catalog](https://docs.gradle.org/current/userguide/version_catalogs.html)、[dependencyInsight](https://docs.gradle.org/current/userguide/viewing_debugging_dependencies.html) | 借鉴集中声明和“为什么选这个版本”的诊断；不引入任务 DSL、插件生命周期、variant/capability 求解 |

[Cargo 外部子命令](https://doc.rust-lang.org/cargo/reference/external-tools.html)说明独立程序可以保留统一 CLI 使用方式。本次为Scoop增加`scoop pm`到配套`scoop-pm`的明确转发；自动build使用一个窄prepare协议。既有`commands/`外部命令机制保持，不因PM再增加一套插件发现。

[Cargo Git 依赖](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html)中 version 用于检查选中 Git 源的包版本；这适合首版 Scoop 的多 Cone 仓库。以后若确实需要 Git SemVer tag 发布，可单独设计标签命名及每个 subdir 的版本发现，不能让首版隐式猜测。

[Cargo 源码打包](https://doc.rust-lang.org/cargo/commands/cargo-package.html)和[registry 配置](https://doc.rust-lang.org/cargo/reference/registries.html)也提示要分清源码归档、消费索引与上传 API。M63 的静态 registry 可由普通 Web 托管；M63 先交付客户端，后续的打包和 R2 发布工具生成同一读取协议需要的文件。

[Cargo home](https://doc.rust-lang.org/cargo/guide/cargo-home.html)将 registry 索引、下载归档、解包源码与 Git objects/checkouts 分开保存。Scoop 借鉴这种跨项目复用方式，在 `~/.scoop/packages/` 下由 PM 统一管理；lock 只记录可移植的来源与选择，源码位置由本机投影提供。编译结果仍由已有构建缓存按实际编译输入决定是否复用。

## 4. 代码归属与最小改动面

以下目录是实施落点；各项进度以实施记录为准：

| 位置 | 预期变更 |
| --- | --- |
| `compiler/pm/`（新 crate，binary `scoop-pm`） | workspace、要求求解、来源获取、lock、prepare、本地清单编辑、源码打包和静态 registry 维护 |
| `compiler/manifest/` | 解析原始 TOML、版本要求和 workspace 字段；提供展开后单 Cone 数据；保留原位置、生产/测试分离、native/源码清单规则 |
| `compiler/protocol/` | PM 请求/响应和已展开单 Cone 输入的纯数据合同；复用 host path/诊断载体，不引入网络或 solver 依赖 |
| `compiler/scoop/` | `pm` 转发、prepare 调用、精确图接入、多根调度与输出；移走普通 manifest 路径的来源/版本发现 |
| `compiler/driver/` | 只接收单 Cone 编译配置及具体 direct/support 产物；删除原始 manifest 入口，复用 stage 编排与精确产物检查 |
| `compiler/analysis/` 与 LSP | 读取相同已准备模型及本地成员信息；消除自有版本选择，编辑时不下载 |
| 发行与 fixtures | 分发配套 PM；新增独立 CLI 测试及少量编译闭环，更新仓库所有 Cone.toml 和文档示例 |

复用现有 `semver`、TOML、`toml_edit`、serde/JSON、URL、SHA-256、文件锁等依赖。resolver 使用 [pubgrub-rs 0.4](https://pubgrub-rs.github.io/pubgrub/pubgrub/trait.DependencyProvider.html) 的冲突回溯；PM 的 Rust 最低版本按该库要求为 1.92，独立于 Scoop 产物兼容性。求解变量仍是 group:name，候选包含实际来源，范围匹配继续使用 Scoop 的版本规则。索引/本地 manifest 提供 metadata，求解成功后才获取 registry 归档。Git 首版调用系统 Git；HTTP 使用 ureq 3.5，归档使用 tar 0.4/zstd 0.14。发行许可证收集须包含 PM（PubGrub 为 MPL-2.0），不手写协议、压缩或回溯算法。

PM 的 library 入口供自身命令与单元测试使用；构建 driver 通过进程边界调用它，不直接链接其实现。数据 crate 中不放网络、锁文件写入、求解算法或 compiler stage。无需为仅存在于测试中的调用者造 factories、credentials 状态机或通用 transport 框架。

## 5. 实施步骤与完成条件

M63 完成第一至第六步中的消费、工具和发行工作。后续扩展在第五步补齐发布工具。

### 第一步：数据边界与独立程序

建立 `scoop-pm`、`scoop pm` 转发和 prepare 数据合同。先用 path/sysroot/artifact 的精确图连接现有调度；将已展开 Cone 配置传到 child。当前 manifest 的版本要求开始区分声明与已解析 coordinate，既有“固定版本”意图统一改写为 `=...`。

当前进度：自动 manifest 命令与协议 19 的已展开 child 输入已接通，单文件和 artifact-only link 保持独立。`scoopc` 的独立 manifest 入口与重复清单加载已删除，对应调用者和测试迁至普通 `scoop` 或具体编译请求；不实现直接 `scoopc` 的版本要求匹配。默认 build/run 在缺少 lock 时自动调用 PM 解析并生成，locked/frozen 才禁止创建。仓库内显式 artifact 声明已迁为精确要求；非法声明用例保留其原始测试意图。

验收：PM 可单独 build/test，无 LLVM stage 依赖；独立进程产生完整图；`scoop` 消费 lock 的本地投影完成真实构建，`scoopc` 只消费其精确参数。普通 manifest 场景迁到 `scoop` fixture，低层 direct/support 错误通过具体编译请求保留代表性测试；不在 fixture 中另写清单解析器，不为旧低层入口维护版本语义。原始 manifest 和源码保持在位，以真实调用验证继承与版本选择只发生在 PM。

首次调用必须直接验证没有 `Cone.lock` 的 `scoop build` 与 `scoop run`：自动 prepare 成功生成 lock 后继续编译/运行，无需预先 resolve。配套覆盖已有 lock 保持选择、locked/frozen 缺少 lock 时失败、offline 使用足够缓存生成 lock，以及 PM 失败不启动编译/运行；后续编译失败则保留已经正确生成的 lock。

### 第二步：workspace 与多根构建

实现成员定位、virtual/root workspace、显式字段继承、共享依赖、根选择及多根输出。准备接口一次返回多个独立闭包；已有编译调度按完整构建输入共享任务。fmt/members 仅需本地展开。

当前进度：成员/继承、一次 prepare、多根输出、本地成员默认选择和 build/test 的跨根编译队列已接入，相同实际输入共享键锁和结果。文档对同身份不同绑定分别建立根 catalog，保留共享编译和整体发布；fmt 与 clean 使用 PM 的本地 members，独立于解析、lock 和获取。

验收：根/成员目录调用、`-p`、`--workspace`、重复坐标/错误继承诊断；两个独立程序可使用不同版本；相同 Cone 在不同上游绑定下不错误共用产物；共享相同输入只构建一次，jobs 为整体上限。

### 第三步：版本求解与锁文件

实现 SemVer 要求、单版本全图求解、回溯和原因链，使用内存候选元数据完成算法测试。落实 Cone.lock、默认锁定优先、update/precise、locked/offline/frozen 和并发原子写入。path/sysroot/artifact 的精确约束同样经过这一合同。

验收：兼容范围、0.x、pre-release、build metadata、菱形依赖、必须回溯、无解、循环、不同来源冲突和根 override；不同 root/purpose/target 的锁记录互不覆盖；测试变化不使生产解析更新。模拟候选仅用于求解器单测，最终交付必须由后续真实 Git/HTTP 来源覆盖。

### 第四步：GitHub 与 Git 来源

实现 Git URL/GitHub 便捷语法、ref 到完整 commit、subdir、同 repo 多 Cone/workspace/path 依赖、submodule 及共享 checkout 缓存。branch/tag 只在新增解析或明确 update 时更新；锁定 checkout 可离线复用。

验收：用本地 Git 仓库真实创建 branch/tag/commit，验证引用前进后普通构建仍保持 lock、update 才变化；同 repo 多 Cone、version 不匹配、缺失 subdir、来源冲突、离线缺 object；复用用户 Git credential 行为，不建设登录模块。

### 第五步：静态 registry 消费

包发现使用独立的[静态目录与详情](REGISTRY-V1.md#7-浏览页面与包发现)。只有 search 和 info 消费发现目录，依赖求解仍按需获取单包索引。

M63 首先确定了 config、每包 JSON 索引、源码归档与 URL 解析合同，完成候选读取、选中归档获取、首次下载校验、撤回状态和共享源码缓存。格式 2 在此基础上增加了版本目标范围与每个 triple 的归档记录。服务器只需普通 GET 文件读取；不要求数据库、查询 API 或服务端版本求解。协议借鉴 [Cargo index](https://doc.rust-lang.org/cargo/reference/registry-index.html) 将候选依赖与归档位置/校验和分开的方式，采用每包一个 JSON 文档，具体合同见包管理规范第 8 节。

验收：普通静态 HTTP 服务提供有传递依赖的包，真实消费、锁定、离线构建和更新；索引求解不下载全部候选源码。两个项目先后及并发消费同版本共用一次成功下载/解包，不同 registry 同名版本保持分离；撤回不破坏旧 lock；坏归档/metadata 不发布结果，同版本不能覆盖。源码和工具保持存在。

2026-12-09 已实现 package/list/check、发布清单转换、本地 registry 维护，以及 §2.1 的目标筛选、锁定和获取。实施顺序与每阶段的验收条件见 [registry 实施计划](REGISTRY-V1.md#8-实施顺序与验收)。

`scoop pm publish --registry local` 从同一份打包计划写入本机归档与索引。`scoop install` 通过 PM 选择一个 executable，按普通宿主 release 构建，然后更新 `SCOOP_HOME` 中的入口。按坐标安装时，PM 将工具作为独立根，使用包缓存内的 lock。详见[本地发布与工具安装](../specs/SCOOP-PACKAGE-SPEC.md#92-发布到本机仓库)。

### 第六步：工具统一、发行与正式验收

接入 build/run/test/check/doc 与 LSP 的相同结果，移除普通 manifest 路径的旧来源发现；实现 add/remove/deps/metadata，更新帮助、new 模板和全部仓库清单。发行打包包含配套 PM，单文件与 artifact-only 链接仍独立工作。

验收：现有生产/测试隔离、sysroot/prebuilt、增量复用合同不退化；冷构建、命中、真实源码/manifest/lock 变化、失败不发布和普通并发均通过。先格式化/lint，再运行 PM tests 和必要 CLI fixtures；按用户本轮确认的范围，以 PM 独立测试与 driver 依赖处理的定向正式用例验收，不要求完整语言 fixture；避免把同一下载/热构建验证复制到所有库测试中。

## 6. 验收矩阵

| 领域 | 独立测试 | 必要组合验证 |
| --- | --- | --- |
| 清单与 workspace | 字段/继承/路径基准/诊断位置 | 同 repo Git workspace 成员及 native 配置展开 |
| 求解 | 内存图及各版本边界、来源冲突 | path + Git + registry 菱形图，单程序无解/多程序可解 |
| Lock | round-trip、未知格式、缺节点、模式与原子写 | 两个根并发更新保留彼此条目；编译失败保留正确 lock |
| 获取 | 本地 Git、HTTP 索引与归档、失败清理 | 有效 lock 不查新版本；缺缓存的 locked fetch；无网络 frozen |
| 构建边界 | prepare 请求/响应格式、配套工具失败 | 无 lock 的 build/run 自动 prepare → 生成 lock → 编译/链接/运行；PM 失败不启动编译，两个闭包的实际依赖绑定 |
| 生产/测试 | 只启用根测试依赖、正确源码角色 | 普通构建不下载测试包，测试配置修改不失效生产结果 |
| 产物与缓存 | 精确 prebuilt 约束、实际输入更新 | 旧 slib 不能重绑定；未变化不重复读取摘要/探测/复制 |
| 发布与随包静态库 | 清单展开、目标范围、每目标的文件绑定和归档选择 | 在静态 HTTP 服务记录实际 GET，以传递依赖完成链接和运行，验证不同 triple 各自锁定和复用 |
| 工具与发行 | members/deps/metadata 输出与诊断 | LSP 缺 lock 时自动 resolve、已有 lock 时离线读取，doc 多根、分发含 PM，single-file/link 不依赖 PM |

验证以真实调用次数、输出与结果为证据；不删除/移走源码、工具或原产物要求缓存仍可用。不新增 GC stress 或与包管理无关的语言组合测试。原始日志放仓库外，后续验收记录仅保存范围、结论和必要限制。

## 7. 本期明确不做的扩展

M63 的初次验收覆盖静态 registry 的索引读取、下载和构建消费。后续扩展覆盖打包、静态发布和按目标消费。多版本同程序、任意 feature/variant、build scripts、Gradle 式任务图、远端构建执行、二进制 registry、公共账号/上传网站、来源签名和包授权体系均不属于 M63。Git SemVer tag 自动枚举、registry 搜索服务和依赖平台条件也不作为交付前置项。

未来扩展应由实际使用场景驱动，并单独修改规范。当前完成条件是 workspace + path/Git/registry/sysroot/artifact + lock 经独立 PM 到编译/链接、LSP 和配套发行的可用闭环。
