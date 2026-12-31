# Scoop 0.2.0-alpha.4

Windows、iOS、Android 和 HarmonyOS 现已支持 `dynamic-library`。Scoop 和 C 宿主可以加载独立构建的插件。多个插件可以复用同一份普通库 `.slib`，各自保留独立的类型、单例和初始化状态，同时共享 runtime、GC 和契约库。

Windows x86-64 支持 MSVC UCRT 和 LLVM-MinGW 的 UCRT、MSVCRT 两种环境。MSVC 目标使用配套的 `lld-link`。iOS 应用须嵌入并签名各个 framework，Android 和 HarmonyOS 应用须随包部署所需的原生库。参见[共享库的构建与部署](https://github.com/scoop-lang/scoop/blob/v0.2.0-alpha.4/docs/dynamic-library/USAGE.md)。

runtime ABI 已升级至 41。请用本版工具链重新构建宿主、插件和所有预编译依赖。

# Scoop 0.2.0-alpha.3

宿主和多个动态插件可以复用同一份普通库 `.slib`。例如，宿主、公共 API 和插件都可以使用 `scoop.json`。每个模块各有一份普通依赖的类型、单例和初始化状态，进程共享 runtime、core 和契约动态库。需要共享的状态可以放在契约库，或由宿主通过接口传给插件。

macOS 下可直接从不同构建目录加载插件，优先使用宿主目录中的 runtime 和契约库。现有 `@Export` 与 `DynamicLibrary.load` 写法保持不变。参见[动态库的构建与部署](https://github.com/scoop-lang/scoop/blob/v0.2.0-alpha.3/docs/dynamic-library/USAGE.md)。

runtime ABI 已升级至 40。请使用本版工具链重新构建宿主、插件和所有预编译依赖。

# Scoop 0.2.0-alpha.2

普通抽象接口方法和只读回调属性可以省略更多效应标注。通过接口传递值时，未指定上界的普通方法保留对应实现的发布行。显式接口契约继续约束每个实现和每次虚调用。构造时保存的回调在真正调用时传播其效应，私有回调字段可以从多处写入推导共同上界。将回调交给有固定效应上界的 API 时，构造调用也要满足该上界。

例如 `class Button(val action: () -> Unit) { fun click() = action() }` 中，`Button { save() }` 创建按钮时不执行 `save`，调用 `click()` 时才传播 `save` 的效应。不同实例独立推导。来源被擦除时仍应提供可验证的边界契约。详见[随值传递的效应](https://github.com/scoop-lang/scoop/blob/v0.2.0-alpha.2/docs/effects/DESIGN.md#57-随值传递的效应)。

跨 Cone 的 HIR 接口格式已更新。请用本版工具链重新构建依赖和应用。

# Scoop 0.2.0-alpha.1

Scoop 开始在编译时推导函数可能抛出的异常和其他效应。大多数函数无需手写效应行。可执行程序的 `main` 有异常可能逸出时，编译器报告 `W1130` 并标出来源。要把它提升为错误，在 `Cone.toml` 的 `[diagnostics]` 下设置 `unhandled-throw = "error"`。运行时仍按原有规则处理未捕获异常。

可以用 `!{}` 要求函数没有外泄效应，或用 `forbids {Blocking}` 限制调用链和回调。接口方法支持 `<effect E>`，每次调用独立推导回调效应。普通行为标记可到达 `main`，未满足的 `required effect` 和必需的数据绑定会导致编译失败。原生应用 DLL 的 `appInit` 要求空行。

原有 Context 机制已并入载荷效应。用 `handle(Context<User>(user)) { … }` 提供绑定，用 `ask<Context<User>>()` 读取。库也可以声明自己的载荷类型和处理权限。升级时请按[迁移说明](https://github.com/scoop-lang/scoop/blob/v0.2.0-alpha.1/docs/effects/DESIGN.md)调整源码，并用新工具链重新构建依赖库和应用，旧版 `.slib` 不能混用。

另为 `Option` 增加只读属性 `isSome` 和 `isNone`。编译器可以据此判断后续解包是否仍可能抛出异常。

# Scoop 0.1.14

修复 Release 构建中嵌套调用只读取部分返回值时，编译器可能读取未初始化变量的问题。受影响的程序可能在编译时触发 `ICE1101`，也可能编译成功但返回错误结果。

编译器现在先生成所有按返回值特化的函数，再统一更新调用结果的写入和读取位置。GC 安全点的引用恢复检查保持不变。建议用新工具链重新构建受影响的程序和库。

# Scoop 0.1.13

修复工具链升级后，包管理器仍按旧目标列表选择源码和原生依赖的问题。使用旧版本已下载的依赖构建 Android 程序时，可能遇到 E2004，提示缺少源码。

包管理器会在工具链的目标列表变化后，用本地已有的清单重新计算平台条件。保留原有包缓存和 `Cone.lock` 即可。离线构建仍需事先安装对应的目标组件并备齐依赖。

# Scoop 0.1.12

修复在 macOS 和 Windows 的大小写不敏感文件系统上安装 Android 目标时，`scoopup` 因 NDK 中大小写冲突的 netfilter 头文件中止的问题。选择 0.1.12 工具链后运行 `scoopup target add aarch64-linux-android`。Android 最低版本仍为 API 30。

# Scoop 0.1.11

新增 [Android ARM64](https://github.com/scoop-lang/scoop/blob/v0.1.11/docs/android/README.md) 交叉编译，支持 Android 11（API 30）及以上的 ARM64 设备和模拟器。安装 `scoopup toolchain install 0.1.11` 并选中该工具链后，用 `scoopup target add aarch64-linux-android` 添加目标。

`scoop build --release --target aarch64-linux-android` 可生成命令行程序或 native-app 共享库。目标包带 API 30 的头文件、系统链接桩、C++ 运行库和四种 Scoop runtime。制作 APK 和使用模拟器仍需 Android SDK。

# Scoop 0.1.10

修复 Linux 上静态库与共享库使用同名符号时的链接失败。例如，应用可以继续使用 Skia 内置的静态 HarfBuzz，GTK 则通过它自己的依赖使用系统 HarfBuzz。无需在项目中额外声明动态 HarfBuzz。

Scoop 在解析共享库导入时会排除静态对象的隐藏符号。GNU ld 在链接可执行文件时可以查找已解析的间接库。运行时仍按各模块的实际依赖加载，不会把链接临时目录写入程序的 RUNPATH。

使用 `scoopup toolchain install 0.1.10` 安装。自行编译工具链时，请同步重建 runtime。新版的运行时索引记录符号可见性。

# Scoop 0.1.9

新增 [Shell 补全](https://github.com/scoop-lang/scoop/blob/v0.1.9/README.md#shell-补全)。运行 `scoop completion` 并指定 `bash`、`zsh`、`fish` 或 `powershell`，即可生成主命令和配套工具的补全脚本。驱动还能把补全请求转发给已安装的外部子命令。

新增 `scoop-lsp query members`。绑定生成器可以从函数签名中的类型继续查询公开声明、成员和泛型实参对应的类型。详见[公开类型与成员](https://github.com/scoop-lang/scoop/blob/v0.1.9/docs/language-service/CLI.md#公开类型与成员)。

项目构建会自动使用预编译 `.slib` 旁的同名 `.native` 目录，链接配套原生库并部署资源。Linux 共享链接按各模块的实际引用生成 ELF 依赖和 RUNPATH，避免把整组原生库及其系统依赖写入每个输出。安装命令为 `scoopup toolchain install 0.1.9`。

# Scoop 0.1.8

新增 `scoop-lsp query exports`，可以从消费项目批量查询源码或预编译依赖的公开函数、重载和结构化类型，包括挂起函数参数。详见[语言服务查询](https://github.com/scoop-lang/scoop/blob/v0.1.8/docs/language-service/CLI.md)。

修复跨 Cone 继承挂起接口默认实现时的编译器崩溃，以及读取预编译库时直接依赖顺序对公开名称查找的影响。安装命令为 `scoopup toolchain install 0.1.8`。

# Scoop 0.1.6

工具链升级到 LLVM 23.1.8。四个宿主共享 18 个目标包，初装仍只选择一个默认目标。自建工具链请设置 `LLVM_SYS_231_PREFIX` 并重建系统库、runtime 和原生依赖。

使用 `scoopup toolchain install 0.1.6` 安装。用 `scoopup target add wasm32-wasip3` 添加 WASI 0.3 命令组件支持。WASI Preview 1、0.2 和 0.3 的目标包均含 C SDK，运行和测试使用 Wasmtime 52。ARMv7 Linux 支持 glibc 动态 PIE、musl 默认静态与显式动态 PIE，需提供对应 armhf 开发 sysroot。[交叉编译说明](README.md#armv7-linux-和-wasi)

# Scoop 0.1.5

macOS 和 Linux 上的 Scoop 程序与 C 宿主可以在启动时或运行中加载独立构建的动态库。各模块共享同一份 runtime 和 GC，能跨模块传递对象、调用接口和处理异常。已有 Cone 可用 `kind = "dynamic-library"` 和 `@Export` 提供对外接口，详见[动态库与共享 GC](https://github.com/scoop-lang/scoop/blob/v0.1.5/docs/dynamic-library/USAGE.md)。

工具链在构建时组合平台服务、线程管理和 Immix 收集器。编译器与 runtime 使用同一份堆布局参数，默认保留内联分配和写屏障。WASI 只编入串行收集器。修复了 32 位目标固定和解除固定对象时 C 指针与 Scoop 64 位原始地址值之间的转换。

使用 `scoopup toolchain install 0.1.5` 安装。普通项目沿用原有构建命令。自行准备 sysroot 时，应使用本版工具链重建 runtime 与系统库。[验证记录](https://github.com/scoop-lang/scoop/blob/v0.1.5/docs/runtime/PROGRESS.md#5-验收结论)列出了 Linux GCLeaf 和 Windows 宽元素数组写入微基准的性能差异。

# Scoop 0.1.4

新增 `armv7-unknown-linux-gnueabihf` 和 `wasm32-wasip1` 两个 LLVM 交叉编译目标。两者均使用 32 位指针、显式根帧与 Scoop Immix，支持独立重链和调试产物。WASI Preview 1 生成单线程命令模块，可用 Wasmtime 执行。原有 WasmGC 目标继续使用引擎管理的引用。

交叉编译需要相应的 C sysroot，并从源码准备目标 runtime 和系统库，详见[准备步骤](https://github.com/scoop-lang/scoop/blob/v0.1.4/scripts/README.md#显式根帧交叉目标)。本版宿主工具使用 [Scoop Support v22.1.8-4](https://github.com/scoop-lang/scoop-support/releases/tag/v22.1.8-4) 的补丁版 LLVM 22.1.8，包含 ARM 和 WebAssembly 后端。

工具链安装器更名为 `scoopup`。使用 `scoopup toolchain install 0.1.4` 安装此版本。`scoop install` 继续用于安装独立工具。

宿主包不再附带 `scoop-api`。目标包继续提供离线文档和 API 索引。需要命令行查询时，先运行 `scoop install scoop:scoop-codec-generator`，再运行 `scoop install scoop:scoop-api` 安装[独立阅读器](https://github.com/scoop-lang/scoop-api)。原有的 `scoop api search` 和 `scoop api show` 用法不变。Windows 使用 `sco`。

# Scoop 0.1.3

使用生成器的 Cone 可在 `[build-dependencies]` 中声明工具。例如运行 `scoop pm add scoop:scoop-cli-generator --purpose build --version 0.1.0` 添加命令行生成器。PM 将工具与应用分别锁定，驱动自动为构建机编译和缓存工具。显式 `--generator` 优先于项目声明，未声明的名称仍可通过 `scoop install` 提供。

宿主安装包不再附带桌面打包命令。运行 `scoop install scoop:scoop-bundle` 安装[独立工具](https://github.com/scoop-lang/scoop-bundle)，原有的 `scoop bundle` 命令和 `[tool.bundle]` 配置继续使用。安装 0.1.0 时需先运行 `scoop install scoop:scoop-cli-generator`。Windows 上将 `scoop` 换为 `sco`。

浏览器主线程改为异步实例化 WebAssembly。Emscripten 可解析 SDK 库名和 WebGL 2 窗口选项。重载匹配失败时保留实参内部的诊断。

# Scoop 0.1.2

Linux x86_64 和 ARM64 的安装器、编译器、LLVM 和 LLDB 支持 Ubuntu 22.04（glibc 2.35）。在 22.04 上可使用 scoopup 0.7.0 或更新版本。

普通 GNU 程序可用 `--native-sysroot` 指定 Ubuntu 20.04 的开发文件，配合随包 runtime 部署到 glibc 2.31。切换目标开发文件路径会选择独立的缓存目录。已补齐 LLVM libunwind 对 libdl 的链接依赖。musl 目标使用 1.2.2 构建，默认静态链接。GTK、libadwaita 和异步 I/O 要求保持不变。详见[应用部署说明](README.md#linux-应用部署)。

# 安装包布局与编辑器扩展

iOS 和 HarmonyOS 工程工具及模板已移出宿主包。在 macOS 上运行 `scoop install scoop:scoop-ios` 安装 [scoop-ios](https://github.com/scoop-lang/scoop-ios)。用 `scoop install scoop:scoop-hmos` 安装 [scoop-hmos](https://github.com/scoop-lang/scoop-hmos)，Windows 使用 `sco install scoop:scoop-hmos`。安装后仍用 `scoop ios`、`scoop hmos` 或 `sco hmos`。升级已有工程时，重新运行 `generate` 并检查 `ios/Local.xcconfig` 或 `hmos/scoop.local.json` 中的本机工具路径。移动端编译目标的安装方式不变。

示例阅读器和示例材料已移出宿主包，改由 [scoop-example](https://github.com/scoop-lang/scoop-example) 单独发布。运行 `scoop install scoop:scoop-example` 后即可使用 `scoop example`。Windows 上对应 `sco install scoop:scoop-example` 和 `sco example`。

从 0.1.0-alpha.7 开始，schema 3 发行清单只包含宿主工具链和目标包。当前的 scoopup 支持这一格式。VS Code 扩展由[独立仓库](https://github.com/scoop-lang/scoop-vscode-extension)发布，编程 skill 单独维护。目标包自带 `scoop.core`、`scoop.test`、四种 runtime、随附 SDK、离线文档和可用的 profiling 变体。宿主包提供 `scoop-llvm-profdata`，Linux 宿主还提供 `llvm-profgen`。`scoop.std` 和 `scoop.platform` 由 scoop-base-cones 发布。单文件只隐式依赖 core，其他直接依赖通过 `//! dep: group:name:version` 声明精确版本。裸依赖按坐标和版本查找工具链产物，找不到时由 PM 从 registry 获取。缺省 registry 为 `https://registry.scoop-lang.org/`。安装示例见随包 README。

`scoop pm resolve`、`fetch`、`update` 和自动准备依赖的构建命令会显示 registry 下载进度，原生归档标明目标 triple。缓存命中时没有下载日志。可写模式下，PM 会在求解和下载成功后自动重建格式 1 的 `Cone.lock`。`--locked` 和 `--frozen` 仍禁止改写锁文件。

编解码、命令行参数和数据库行映射生成器已移至 [scoop-generators](https://github.com/scoop-lang/scoop-generators)。升级后，在构建机上按需运行 `scoop install scoop:scoop-codec-generator`、`scoop install scoop:scoop-cli-generator` 或 `scoop install scoop:scoop-db-generator`。现有 `@GenerateWith` 声明沿用 `scoop.codec`、`scoop.cli` 和 `scoop.db`。

采用共享目标清单后，各宿主的 `scoopup target list` 提供同一组 triple，默认只装本机目标。`target add` 按需下载对应归档。`target list --installed` 显示本机选择。交叉链接取决于目标 SDK 和外部开发库，跨系统生成的程序要在匹配的环境里运行。

## 之前发行的记录（schema 2）

新增 `scoop pgo instrument/optimize`：训练使用 profiling/full，反馈构建复用实际项目与参数，生成无探针的 release binary。支持追加及外部训练、独立数据目录和优化决策报告；需要所选目标的 profiling 组件。

新增按目标独立安装的 `lib-profiling-<target>` 组件，包含全部系统 Cone 的 Profiling/full 和 Release/full 两套 `.slib`、训练位置映射以及采集 runtime。通过 `scoopup component add profiling --target <target>` 追加，普通构建继续选择原系统库；使用 GUI 时仍安装同目标 gui 组件以提供 native 资源。宿主包提供 `scoop-llvm-profdata`，训练 raw 数据由配套 LLVM 工具合并。Linux 宿主工具还包含 `llvm-profgen`，供 x86_64 GNU 的 `scoop pgo sample-build` 与 `optimize --sample-build … --perf-data …` 导入带分支栈的 perf 记录。PGO 命令与反馈优化的可用范围见所用版本的命令帮助及实施记录。

宿主工具统一由 `scoop-<version>-bin-<host>.tar.xz` 提供，包括 Scoop 命令、外部命令、所需 LLVM／LLDB 工具、Python 与实际动态依赖。停止生成独立的 llvm 宿主包；LLVM SDK 开发头、静态库、CMake exports、llvm-config 和 llc 留在维护构建目录。Windows 在同一 bin 归档内以硬链接共享相同 DLL，保留加载所需的相邻文件名。base／GUI 包只保留 .slib、对象、链接库、runtime 索引和许可，移除第三方开发头。Windows 的两个 MinGW 目标分别新增 native 包，保存 CRT 配置、启动对象、导入库、C++ 库和 compiler-rt；公共工具和头文件随 bin 共享。全局 sources 只保留自有 Cone、胶水、头、资源与示例，上游源码及补丁改由按需的 vendor 组件交付；系统库预编译，post-install 只生成已安装目标的 API 文档。

版本 tag 通过 GitHub Release workflow 构建 macOS AArch64、Windows x64、Linux GNU x64 和 ARM64 的宿主组件包与各目标 lib 包。官网提供 `curl -fsSL https://scoop-lang.org/install.sh | sh`，完成组件包下载、解压、post-install 和 shell PATH 配置。

Linux ARM64 默认安装 GNU 宿主与 glibc 基础库。追加 `lib-base-aarch64-unknown-linux-musl` 后，musl CLI 默认静态链接，显式指定 `--link-mode dynamic` 可生成使用 `/lib/ld-musl-aarch64.so.1` 的动态 PIE。追加 `lib-gui-aarch64-unknown-linux-gnu` 可构建 GTK／libadwaita 桌面应用。构建环境为 Ubuntu 26.04.1，GNU 与 musl 的发行基线分别为 glibc 2.43 和 musl 1.2.5。

Windows 工具包的主驱动安装为 `sco.exe`，例如 `sco build`、`sco run`、`sco pm` 和 `sco api`，避免与 Windows Scoop 包管理器重名。其他 Scoop 可执行程序保留原名，外部命令仍为 `scoop-<command>.exe`。macOS／Linux 的主驱动继续使用 `scoop`，交叉编译目标不影响宿主命令名称。

Windows 包包含 Microsoft UCRT、LLVM-MinGW MSVCRT 和 LLVM-MinGW UCRT 三套独立目标资源。`Cone.toml` 的 `[windows]` 支持 `subsystem = "console" | "gui"`（默认 console）和可选的 `rc` 资源脚本。Windows 调试使用相邻 PDB；随包 LLDB 在 PE 同时包含 CRT DWARF 时优先使用匹配 PDB。当前 runtime ABI 为 30，编译器、runtime 与预编译系统库须配套更新。数学库保留所选系统库的行为，平台差异见库文档。

完整构建入口为 `scripts/package_toolchain.py`。各组件归档以安装根内容为归档顶层，可直接解压到 `~/.scoop`，不再包含额外版本目录。安装根新增 `VERSION`，记录发行版本、源码 revision 与宿主平台。Darwin 包交付 Darwin/AArch64 资源，Linux 包交付 GNU／musl 两套资源；系统库默认从 `lib/<target-triple>/*.slib` 读取，空缓存及 debug 应用不会触发系统库重编。

VS Code 扩展接入 `scoop-lsp`，提供诊断、补全、签名、导航、符号、引用、重命名与快速修复。默认启动 `~/.scoop/bin/scoop-lsp`；Tree-sitter 继续提供高亮、折叠和缩进。

### PCRE2 正则表达式库

新增普通 Cone `scoop.regex`，基于 PCRE2-8 10.49 提供编译模式、编号／命名捕获、惰性搜索、字面／模板／回调替换及分割。公开位置使用 Long Unicode 标量索引，结果为独立快照，Regex 使用 close/use 管理 native 生命周期。PCRE2 采用独立 C 静态库和可选 JIT，不增加 Rust staticlib；Darwin、GNU、musl 目标链接库及 PCRE2/SLJIT 许可随包交付，开发头保留在维护 sysroot。用法见 `src/scoop.regex/README.md`。

### HTTP server 库

新增纯 Scoop 的 `scoop.http.server`，提供显式路由、请求 Context、middleware、结果执行及 H1／H2／TLS 接入。公开便利能力包括 SSE、multipart 上传、query DTO 与静态 extractor、协商响应压缩、有限请求解压、条件文件／单 Range 响应，以及 HTTP/1.1 WebSocket／WSS 和 permessage-deflate。请求与会话沿结构化任务完成取消、排空及资源清理；WebSocket 在 HTTP 管线清理后启动独立会话。服务端 mTLS／动态 SNI、HTTP/3 和 H2 WebSocket 不在本次范围。

该 Cone 由现有准备、打包与文档流程自动发现，源码随 sources 包提供，目标 `.slib` 随对应 lib 包预编译交付。入口和公开 API consumer 见 `src/scoop.http.server/README.md`；本次跨平台验证范围见仓库内的 `docs/http-server/PROGRESS.md`。

### M60 API 文档与内置库文档交付

新增 `scoop doc`，支持多 Cone、完整类型检查、声明与类型链接、继承／扩展导航、静态搜索及按输入变化复用。源代码直接嵌入 HTML；`.slib` 不增加完整源码或注释正文。渲染输入缺少源码文本时省略对应的源码展示和链接。

发行包的所有生产内置 Cone 统一提供声明说明，包含此前新增的 `scoop.terminal` 和 `scoop.terminal.asyncio`。post-install 用配套工具为已选择的目标生成文档，安装根的 `docs/index.html` 可进入已经准备的完整离线站点。

### M54 统一 HTTP client 与配套基础库

本期提供 Darwin/AArch64、Linux/GNU amd64 两类宿主工具包，覆盖 Darwin、GNU、musl 三个既有目标。宿主包包含 `scoop`、`scoopc`、`scoop-link`、`scoop-lsp`，以及配套 LLVM 的动态依赖。宿主清单 `share/scoop/toolchain.toml` 记录实际发行的 LLVM 版本。M47 延后，不附带 generator。

统一布局包含十七个内置 Cone 的源码、预编译产物、公开 C 头与 runtime 对象。本期新增 `scoop.http.client`、`scoop.idna`、`scoop.url`、`scoop.charset` 和单个 `scoop.compression` Cone。OpenSSL、文本、URL、压缩后端的静态库和 Linux libunwind 随目标资源交付；Linux 的 liburing 与 Ryu 编入实际使用它们的 Cone／runtime；Darwin 的 asyncio 使用系统 libdispatch。LLVM 原始源码归档、补丁和许可证另存于同版本的 `vendor` 包。

异步 I/O 使用 `eventLoop { ... }` 配置并构造单次运行的 `PlatformEventLoop`，通过 `run { ... }` 的 CoroutineScope receiver 执行根任务并返回类型化结果，不保留旧构造入口或 `runWithResult` 别名。Linux asyncio 需要内核 6.1 及可用的 io_uring，初始化探测失败会明确报错；该要求不提高其他库的最低系统版本。Darwin 提供 `MainDispatchHost`，两平台均支持通过 `EventLoopHost` 接入宿主主循环。

运行时契约更新为 14，metadata ABI 更新为 9。本期工具配套新的目标 runtime 与预编译库；旧开发 sysroot 需要通过既有准备脚本重新生成。

纯 Scoop 的 `scoop.http.client` 在既有 HTTP、TLS 和 asyncio 库之上统一 HTTP/1.x／HTTP/2 与 ALPN，提供连接池、流式上传下载、完整生命周期超时、取消和 suspend 回调。请求策略包括重定向、重试、Basic／Bearer／Digest、mTLS、HTTP／HTTPS／SOCKS5 代理、Cookie 和私有内存／磁盘缓存；同时提供 multipart、断点续传、SSE、HTTP/1.1 WebSocket／WSS、permessage-deflate 与可观察性接口。URL、协议、压缩、TLS 和系统 I/O 能力由各自所属库提供。

`scoop.text.backend`、`scoop.charset` 和 `scoop.idna` 的文本算法已改为普通 Scoop 库，数据基线统一为 Unicode 18.0.0。NFC、完整大小写和属性通过共享 Cone 复用；IDNA 采用 UTS #46 non-transitional、STD3、CheckHyphens、ContextJ 和域名级 Bidi，原始 Punycode 按 RFC 3492。43 种编码配置采用标准 UTF／ASCII／Latin-1 及固定 WHATWG 遗留 codec；readline 的分段与列宽分别移植 ICU4X 2.4 和 unicode-width 0.2.3。旧文本 Rust 构建、C ABI、归档和目标 Rust 标准库通知退出发行包。`scoop.url` 的 RFC 3986／3987 URL／IRI 解析、IP 校验、拼装与相对引用已迁移到普通 Scoop 正文，uriparser 静态库与头文件退出发行。JSON／CLI 的精确浮点解析复用 `scoop.std`，Windows gdtoa、平台 numeric locale 与解析返回适配退出 runtime；Ryu 字符串化保留。runtime ABI contract 为 37，metadata ABI 保持 12，工具、runtime 和系统库需配套重建。`scoop.compression` 提供 zstd、gzip、zlib／raw DEFLATE 和 Brotli 的内存、同步流与异步流。

HTTP/1 解码与 HTTP/2 帧、HPACK、SETTINGS、流控和消息状态均迁入普通 Scoop。生产 Cone 与发行资源不再包含 llhttp 或 nghttp2；标准 Huffman 数据附带参考许可。发送、接收与客户端响应关联接受任意合法方法 token；帧头和窗口采用值类型，未完成输入和待发送字节复用 unmanaged buffer。协议库保留独立驱动传输的接口，client 继续负责连接选择、池与请求策略。

HTTP/3、HTTP/2 WebSocket，以及跨 origin H2 合并、证书固定／对端链检查接口、TLS 会话恢复控制／0-RTT、主动 H2 PING 保活留待后续。

仓库中的准备、LLVM 构建和打包脚本供维护者显式调用；常规 CLI 测试和 CI 不自动运行打包，也不要求先生成归档。M54 功能实现与三目标验收已完成，库测试、正式消费者、复用范围和失败闭合见仓库的 M54 验收记录。此包的部署配置、源码 revision 与实际组件列表见 `toolchain.toml`。

项目维护者尚未选定 Scoop 自身的 LICENSE 时，包只用于当前本地构建和功能验收；此说明不授予新的对外分发许可。已有第三方许可随组件保留。


原生调试：提供源码 DWARF、断点、静态变量和物理调用栈；debug 默认 full，release 默认 none，
优化与调试级别可以独立选择。发行包新增 Python-enabled `scoop-lldb`／`scoop-lldb-dap`、所需依赖及 formatter，
VS Code 扩展提供构建、启动、附加与测试调试入口。Throwable 历史栈、重抛保留及 trap 栈输出已接入。
调试来源使用会话内共享记录，MIR／LIR 不增加持久化调试快照；slib 默认改用 Zstd level 3。
所有宿主的公开 LLVM 命令统一使用 `scoop-` 前缀，避免安装 `bin` 加入 PATH 后与其他 LLVM 工具冲突。VS Code 默认查找 `scoop-lldb-dap`，显式配置的 adapter 路径保持有效。
