# Scoop 实现路线图

Scoop 的 0.x 版本中，语言、库和工具随主线一起演进。开发按纵向功能推进，每项能力从源码写法贯通到产物消费、链接与执行。公开行为、运行时边界及编译阶段的输入输出分别由三份规范定义。[语言规范](specs/SCOOP-SPEC.md) · [运行时规范](specs/SCOOP-RUNTIME-SPEC.md) · [编译器与产物规范](specs/SCOOP-IMPL-SPEC.md)

## 当前能力

| 领域 | 已有能力与维护入口 |
| --- | --- |
| 语言与编译 | 类型检查、值类型、模式匹配、泛型单态化、协程、异常、C FFI。编译器支持多 Cone 工程和跨产物链接。[语言规范](specs/SCOOP-SPEC.md) · [编译器与产物规范](specs/SCOOP-IMPL-SPEC.md) |
| 动态库 | macOS 与 Linux 支持 `dynamic-library`、Scoop 和 C ABI 导出，以及同一程序内多个库共享 GC。支持独立构建、启动时组合和运行中加载。库常驻至进程结束。[五阶段设计](dynamic-library/MODULES.md) · [构建与运行示例](dynamic-library/USAGE.md) · [设计调研](dynamic-library/SHARED-RUNTIME.md) |
| 运行时 | 分代 Immix、精确栈根、线程协作、异常与原生栈，以及 runtime image 注册。[运行时规范](specs/SCOOP-RUNTIME-SPEC.md) · [实现入口](../runtime/README.md) · [静态组合与验证](runtime/PROGRESS.md) |
| 系统库 | 工具链提供 `scoop.core` 与 `scoop.test`。`scoop.std`、`scoop.platform` 及其他基础库、图形库通过 registry 分发。单文件仅隐式依赖 core，通过 `//! dep` 显式声明其余直接依赖。各库规范列出公开合同与平台条件。[系统库源码](../sysroot/src/) · [领域规范](specs/) |
| 开发工具 | 构建、测试、格式化、文档生成、LSP 和原生调试工具可从安装包使用。编解码、命令行参数和数据库行映射[生成器](https://github.com/scoop-lang/scoop-generators)可在 [`build-dependencies`](specs/SCOOP-PACKAGE-SPEC.md#25-生成器构建依赖) 中声明，或用 `scoop install` 单独安装。API 阅读器 [scoop-api](https://github.com/scoop-lang/scoop-api) 和桌面应用打包工具 [scoop-bundle](https://github.com/scoop-lang/scoop-bundle) 通过 registry 发布。通过 [`scoop pm search` 与 `scoop pm info`](specs/SCOOP-PACKAGE-SPEC.md#84-包发现) 检索静态目录并查看版本详情。可通过 [`scoop pm publish --registry local` 和 `scoop install`](specs/SCOOP-PACKAGE-SPEC.md#92-发布到本机仓库) 在本机发布包、安装命令、子命令与 generator。registry 格式 2 已支持按 Cone 版本限制 triple，按目标发布、锁定和获取随包静态库。[registry 分阶段计划](package-manager/REGISTRY-V1.md#8-实施顺序与验收) · [包管理规范](specs/SCOOP-PACKAGE-SPEC.md) · [编辑器工具](../tooling/README.md) · [调试交付范围](debugging/IMPLEMENTATION.md) |
| 目标与发行 | 编译器登记了 macOS、iOS、Linux、Windows、鸿蒙 ARM64 和 wasm32 GC 目标。Linux 支持 x86_64、ARM64 和 ARMv7 硬浮点的 GNU 与 musl 环境。普通 wasm32 使用 WASI Preview 1 核心模块或 WASI 0.2、0.3 命令组件。ARM64 的 GNU 宿主可构建 GNU 与 musl 程序，GNU 目标另有桌面库。鸿蒙交付范围与实际宿主验证见[执行方案](harmonyos/EXECUTION-PLAN.md)。[Linux ARM64 验收](linux-arm64/VALIDATION.md) · [目标合同](specs/SCOOP-IMPL-SPEC.md) · [发行配置](../scripts/release.toml) · [构建与验证](../scripts/README.md) |

- 图集支持从精灵表裁图、兼容目标打包和有序精灵批绘。自绘帧与 GIF 共用帧序列，每个视图独立计时。同一 UI 宿主可跨窗口共用控件端态、静态图标和透明度棋盘。[图集设计与实测](https://github.com/scoop-lang/scoop-ui/blob/main/docs/graphics/atlas/DESIGN.md)
- macOS、Linux GNU 和 Windows 的 `scoop.audio` 可预载 WAV 音效并混入带背压的 PCM 流。双人坦克示例分块合成背景音乐，由程序按消费进度重播或换曲。[播放库规范](specs/SCOOP-AUDIO-SPEC.md) · [可运行示例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/README.md)
- HTTP/1、HTTP/2 的解析、帧、HPACK、流控和消息状态已迁入普通 Scoop，帧与窗口使用值类型，增量输入及输出复用 unmanaged byte buffer。旧 C 协议后端和生产依赖已退出；独立对端、完整协议／连接／客户端／服务端测试及性能对照见[迁移设计](http-backend/DESIGN.md)与[性能报告](http-backend/REPORT.md)。
- JSON／CLI 的精确浮点解析复用 std 的普通 Scoop 正文，缓存十进制幂的整数上下界覆盖常见输入，边界与长输入使用精确整数舍入。URL 的 URI／IRI 结构、IP 地址与相对引用解析也已迁入 Scoop；gdtoa、平台 numeric locale、浮点返回适配和 uriparser 生产依赖退役，Ryu 字符串化保留。协程跨挂起取址使用可回收的稳定帧。runtime ABI contract 为 38，metadata ABI 保持 12。[数值解析](specs/SCOOP-STDLIB-SPEC.md#42-数值与布尔解析) · [URL 规范](specs/SCOOP-URL-SPEC.md)

- `wasm32-unknown-wasmgc` 支持源码检查、预编译 `scoop.core` 与 `scoop.test`、跨 Cone 编译与重链、Node.js 运行和测试。对象由引擎回收，裸数据地址与函数表索引各占 32 位。原生与 Wasm 复用 MIR 到 LIR 的函数遍历、值与签名规划输入、动态调用绑定与求值、控制流整理和定义选择。支持借助 Emscripten 构建 C/C++ Cone，共用线性内存、函数表和托管回调。`scoop.math`、`scoop.regex` 及浏览器上的 `scoop.ui` 已从本地 registry 按版本验证。见[互操作和 Web UI 验收](wasm/web/VALIDATION.md)。模块及平台限制见[目标设计](wasm/DESIGN.md)、[LIR 与模块重构](wasm/LIR-REFACTOR.md)、[分阶段实施计划](wasm/IMPLEMENTATION-PLAN.md)和[验证记录](wasm/VALIDATION.md)。

## 后续工作

- wasm32 GC 已用 `scoop.math` 在本地 registry 验证 C 标量调用和增量构建，见[验收记录](wasm/web/VALIDATION.md)。继续用 `scoop.regex` 接入共用线性内存、记录 ABI 与随包 PCRE2。接着以 C++ 和静态函数指针支持 Skia 离屏绘制，再接入托管回调，在浏览器运行 `scoop.ui` 和文本编辑。[调研记录](wasm/web/INVESTIGATION.md) · [设计](wasm/web/DESIGN.md) · [分阶段计划](wasm/web/IMPLEMENTATION-PLAN.md)
- [ARMv7 Linux 与普通 wasm32](../scripts/README.md#显式根帧交叉目标) 复用 LLVM、显式根帧与 Immix，由 LLVM 23.1.8 交叉编译并支持命令行运行和测试。四个宿主共享 [18 个发行目标](distribution/SHARED-TARGETS.md)，[验证范围](distribution/VALIDATION.md)按安装、链接和执行分别记录。wasm64 尚未登记。
- 编译器性能优先处理真实工程中耗时或内存占用最大的阶段。冷编译、缓存命中和最终链接分别测量。[编译性能记录与后续优先级](compiler-performance/PROGRESS.md)
- PGO 已保留循环分块、按内联副本评分、使用实测分支与接收者分布，并减少训练原子更新。后续先接入全程序热度、验证热库重编，再做多场景配权、多路分支与值分布、低扰动采集。[原型实测](profiling/VALIDATION.md#2026-12-08-反馈构建的循环分块与调用上下文) · [五项改进的顺序与验收](profiling/DESIGN.md#116-五项缺口的实施顺序与验收)
- 程序执行性能按工作负载比较，GC、代码生成和内置库的改动分别保留正确性覆盖。[基准入口](../benchmark/README.md) · [已启用的优化](program-performance/ENABLED-OPTIMIZATIONS.md)
- HTTP/3／QUIC 的下一阶段从 UDP 数据报、包保护、TLS 1.3、恢复／拥塞控制和 QUIC 流开始，HTTP/3 与 QPACK 单独实现。共享 HTTP 消息语义、字节存储和标准 Huffman 数据，具体边界见[HTTP 后端设计](http-backend/DESIGN.md#http3-与-quic-的下一阶段)。
- text backend 已迁入普通 Scoop 库，Unicode 基线统一为 18.0.0。共享属性、NFC、完整大小写、Punycode、43 种编码转换、字素／五字典词分段、完整终端列宽、UTS #46 域名和窗口 Linux 比较均已完成；旧 Rust／C 包装、目标归档及准备入口已退出。本地标准语料、移动 GC、实际预编译消费与链接、打包许可及四类性能负载已验证。[迁移设计](text-backend/DESIGN.md) · [实施记录](text-backend/PROGRESS.md)
- 编辑器、调试器、桌面及控件库分别记录其功能边界。DataGrid 在独立仓库实施，各平台的实际支持与验收以所属文档为准。[语言服务](language-service/PROGRESS.md) · [桌面与控件规范](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-COMPONENT-SPEC.md) · [DataGrid 设计](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/data-grid/DESIGN.md)
- Markdown 以 `scoop.markdown` 和 `scoop.ui.markdown` 两个内置 Cone 提供文稿、解析、结构事务以及源码／预览／富文本／双栏。公共配置沿组件 DSL，写作示例使用居中正文与全宽滚动视口；本批只做本机 macOS arm64 release 验证。[API 导航](markdown/README.md) · [文档规范](specs/SCOOP-MARKDOWN-SPEC.md) · [UI 规范](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-MARKDOWN-SPEC.md) · [写作示例](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.markdown/examples/editor/README.md)
- 在 macOS 上用 `scoop install scoop:scoop-ios` 安装工程工具。iOS Gallery 与新建应用共用 `scoop ios` 的 Swift UIKit 宿主模板。应用及其依赖可以通过 `[[native.swift]]` 构建 Swift 包，按设备或模拟器 SDK 调用系统 framework。`[tool.ios].host-features` 可按需启用外部 URL 和通知响应的场景回调。开发者可从共享 scheme 运行，也可在终端构建、安装并启动模拟器或真机应用。[工具用法](https://github.com/scoop-lang/scoop-ios) · [工具设计](scoop-ios/DESIGN.md) · [Gallery 示例](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/README.md) · [iOS 移植方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/IOS-PORT.md)
- 鸿蒙正式 `aarch64-unknown-linux-ohos` target 和本轮二十七库集合已实现，覆盖平台 / 并发、文本 / crypto、压缩 / TLS / HTTP、宿主驱动的终端数据处理与 Unix 文件扩展；asyncio 使用 epoll / eventfd / timerfd，PCRE2 构建时关闭 JIT。TLS 支持 DNS 系统信任，IP 使用显式 TrustStore。macOS ARM64、Linux x86-64 GNU、Windows x86-64 均用公共目标资源通过原生产物运行与完整最小 HAP 验证；独立的 [scoop-hmos](https://github.com/scoop-lang/scoop-hmos) 可用 `scoop install scoop:scoop-hmos` 安装，默认模板连接 ArkTS / NAPI 外壳和 Scoop 动态库。六类宿主共用目标归档。完整进程 / TTY / PTY、HiLog、整包发行、另外三类宿主和 DevEco GUI 保留后续。[基础库接入](harmonyos/BASE-LIBRARIES.md) · [TLS / 网络上层](harmonyos/TLS.md) · [终端 / OS](harmonyos/TERMINAL-OS.md) · [asyncio 验证](harmonyos/ASYNCIO.md) · [执行方案](harmonyos/EXECUTION-PLAN.md) · [target 与基础库清单](harmonyos/TARGET-PLAN.md)
- 鸿蒙 UI 的 U1 已接入正式 Skia / FreeType、EGL / GLES 与系统字体；U2 的窗口 / Surface 已通过按需 VSync、几何变化、重建及关闭验证；U3 已接通 UiHost / 现有控件 / shadcn、基础语义和 window.asyncio。U4 已通过真实小艺输入、长文本与 Unicode 编辑、剪贴板 / 菜单、触摸滚动 / 取消、键盘避让、同窗文本拖放及输入代理退休验证；U5 已通过完整语义编辑 / 焦点 / 滚动、字体比例 / 深色模式 / RTL 和五套主题验证；U5 已验收的 HMOS 基线为 base 27 加 GUI 15，共 42 库。U6 已交付 `scoop hmos new --template ui`、HMOS Gallery 和共享 GUI 组件，在本机 macOS ARM64 从迁移后的预编译 sysroot 完成模板 / Gallery 构建与模拟器交互验证。另已在 HarmonyOS 7 / API 26 真机完成开发签名、Gallery 安装与实际出图，并修正 ArkUI 宿主拒绝继续嵌套 epoll 导致的启动失败。其他宿主的新 UI HAP、整包发行、外接键盘、真实浮动输入法及真机屏幕朗读另列后续验收。[UI 移植方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PLAN.md) · [实施与验证](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-IMPLEMENTATION.md) · [早期图形实验](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md) · [宿主探针](../spikes/harmonyos/ui/host_loop/README.md)
- 此前 iOS 设备和模拟器验收了各 43 个系统库，支持压缩、TLS、前台 HTTP/1.1 与 HTTP/2 客户端和服务端。异步文件和网络复用 Darwin 的 Grand Central Dispatch 后端，SQLite 可通过独立库接入。Unix 文件、终端编解码和行编辑均有移动端接口。[移植实施计划](scoop-ios/LIBRARY-PORT-PLAN.md) · [缺口与实验结果](scoop-ios/LIBRARY-GAPS.md)
- 仍待实施或明确的工作集中记录在[待办清单](TODO.md)。

首次发布前的代码审查记录了编译阶段的数据所有权、错误诊断、系统库查找成本与 fixture 的维护边界。[首次发布前代码审查](RELEASE-REVIEW.md)

## 历史记录

M1 至 M62 的设计、阶段验收、实验数据、原完整路线图、已完成的 JSON 库调研及 Windows／原生调试的历史进度与验收保存在相邻的 `../scoop-doc-archive/docs/`。历史版本也可从 Git 查阅。仍在使用的生成器协议和 JSON 消息定义保留在当前仓库。[归档时的文档目录](https://github.com/scoop-lang/scoop/tree/aa937c52e02120837e78c9a0c8b9572fd318e3a1/docs) · [生成器协议](generator-protocol/PROTOCOL.md)
