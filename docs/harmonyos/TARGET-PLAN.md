# HMOS target 第一阶段实施清单

2026-11-29。状态：首批代码已实现，工作分支 `codex/scoop-hmos` 持续同步主线。正式 target、runtime 与 core / std / test 已通过 PR #278 合入 main，实施中的通用缺口通过 PR #277、#279–#281 独立修复。macOS ARM64、Linux x86-64 GNU、Windows x86-64 消费同一份 base / native 资源，在各自宿主完成编译并通过原生产物与完整最小 HAP 的模拟器验证。非 UI base 已扩展为二十七库支持集合，六类宿主的发行配置已接入；新版整包、另外三类宿主、DevEco GUI 和真机签名保留后续。下面的问题来源保留最初实验背景，当前结果以[执行方案](EXECUTION-PLAN.md)和正式验证入口为准。

本阶段交付正式 hmos target、基础库和各宿主 toolchain，使用户能够通过正常的 `scoop build --target …` 编译，并在鸿蒙运行原生程序。首期架构按已实测的 ARM64 规划；“各平台 toolchain”指现有宿主工具包都能交叉编译到该目标。按照最新范围，首批同时提供 macOS / Linux / Windows 可用的 `scoop-hmos` 外部工具，以及鸿蒙应用外壳加载 Scoop 动态库的唯一默认模板，命令、工程归属、构建链和批次见[执行方案](EXECUTION-PLAN.md)。

Scoop UI、Skia、字体、窗口、Surface、输入法、无障碍和 Gallery 留待后续。首批 HAP 只包含最小 ArkTS 外壳、NAPI 桥接和 Scoop `native-app` 共享库，用于验证加载、回调与重新构建；应用商店发布和完整产品模板不在本批范围。小型 C 宿主继续用于独立 ABI 验收。鸿蒙本机运行 Scoop 编译器、其他鸿蒙 CPU 架构不在这一阶段自动增加。

依据：[原生运行验证](VALIDATION.md)、[UI 实验中暴露的工具链差异](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)、[目标目录](../../compiler/target-data/targets.toml)、[发行配置](../../scripts/release.toml)、[发行组件设计](../distribution/DESIGN.md)。已有实验通过项不等同于正式 target 已交付。

其余非 UI 库的后续工作见[库移植调研](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/LIBRARY-PORT.md)：包含生产 / 测试依赖、原生依赖 recipe、普通 HAP 能力探针和实施批次。PCRE2 在 HMOS 与 iOS 均要求构建时关闭 JIT；当前模拟器的 io_uring 不可用；asyncio 已接入 epoll / eventfd / timerfd，并与 platform / concurrent 一起加入 base，见[实现与验证](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/ASYNCIO.md)。

## 1. 初始实验的问题与直接影响

- core / std / test 已使用 OHOS 原生资源交叉编译，core consumer 142/142 通过；GC、异常、AAPCS64、跨线程 callback、TLS 和协程已有设备证据。
- Scoop 仍借用 Linux musl target identity 和实验 compiler wrapper。正式目录、资源选择、系统库清单、发行及安装流程均未登记 hmos。
- 当前 Linux musl 默认静态链接，并拒绝 `native.cxx = true`；hmos 不能继承这两个选择。静态 metadata 脚本还有实际失败记录。
- SDK Clang 默认 emulated TLS，与 Scoop 的原生 ELF TLS 不一致；正式 C、generated-C、runtime 与必要原生输入必须统一。
- 本次补查确认，仓库配套 Clang 22.1.8 已识别 `aarch64-linux-ohos`，产生 `__OHOS__` 和 AAPCS64 / ELF 的驱动配置。但 dry-run 仍暴露未配置的 CRT、compiler-rt 与 unwind 位置；这只是工具复用的依据，尚不是 LLVM 22 原生输入的链接与运行验收。
- 当前 native 构建脚本把 target 与构建 host 绑定；发行流程也按每个 host 重新准备其 target。跨宿主共享 hmos 资源时必须调整这两处。
- 基础库还有独立系统差异：`posix_spawn_file_actions_addchdir_np` 缺失、数学符号由 libc 提供、asyncio 的 Linux 实现依赖 io_uring、TLS 的 Linux 实现读取 Linux 证书目录。这些均不能仅靠扩大 `when.os` 解决。

## 2. 按依赖顺序的工作清单

### T1 · 定义目标与规范

- [x] 定稿 canonical target、源码条件、native environment 和 SDK 基线：`aarch64-unknown-linux-ohos`、`os = "hmos"`、OHOS native environment；不借用 musl 身份。实测 API 26，更低系统未验收。
- [x] 明确三种名字的用途：Scoop 完整 target identity、Clang 的 OHOS triple、Rust 的 `aarch64-unknown-linux-ohos`。由目标目录提供各自投影，不从字符串拆分推断 OS 或 SDK。
- [x] 以已验证 SDK 26.0.1.120 / API 26 为初始准备基线，明确程序实际最低 API；不从“能在当前模拟器运行”推导更低版本支持。
- [x] 先更新三份 spec 中受影响的目标、原生产物、runtime 选择与构建契约，再登记目标及其已实现的分支。复用现有 ELF64、AAPCS64、固定帧和异常实现，不复制整套 ABI 算法。
- [x] 为 `.slib`、runtime、缓存和系统库建立独立目标身份与目录；核对 driver、manifest、LIR/codegen、linker、工具和测试脚本消费同一目录。

主要入口：[targets.toml](../../compiler/target-data/targets.toml)、[typed catalog](../../compiler/target-data/src/catalog.rs)、[C bridge profile](../../compiler/target-data/src/c_bridge.rs)、[语言规范](../specs/SCOOP-SPEC.md)、[实现规范](../specs/SCOOP-IMPL-SPEC.md)、[runtime 规范](../specs/SCOOP-RUNTIME-SPEC.md)。

### T2 · 接通正式 C / C++ 工具与 SDK

- [x] 优先复用各 host 包内的 LLVM 22 Clang / LLD / llvm-ar；配套 OHOS target 数据。完成真实编译和运行测试后，替换当前依赖 SDK Clang 15 的实验 wrapper。
- [x] 解析目标 SDK 的 C 头、目标专用 include、CRT、libc、compiler-rt builtins、libunwind、libc++ / libc++abi；Clang 内建头继续匹配实际运行的宿主 Clang。
- [x] 为 generated-C、原生 C/C++、汇编和 startup 统一 target / sysroot / API 参数、PIC、原生 ELF TLS、所需展开信息与架构基线。
- [x] 正式支持 `native.cxx = true` 的 hmos 组合，选择目标 libc++，并让 C 与 C++ 最终链接使用同一 unwind 来源；解决已观察到的 `_Unwind_Backtrace` 冲突。
- [x] 保持显式 compiler / linker / native sysroot 等覆盖能力；目标 SDK 根与宿主 executable 分别解析，Windows 宿主不能选到 MSVC / MinGW 的目标资源。
- [x] 核对跨平台路径、空格、Unicode、`.exe`、响应文件与环境变量处理。命中正常构建缓存时复用已有结果，不新增 SDK 来源审核或逐次全量资源扫描。

主要入口：`compiler/toolchain` 的 C bridge、native、C++、目标解析；[LLVM 资源组装](../../scripts/package_llvm.py)、[脚本目标投影](../../scripts/target_catalog.py)。

### T3 · runtime 与最终链接

- [x] 为 hmos 显式选择可复用的 POSIX OS services、ELF image / loaded-image、ARM64 frame / managed-entry / ABI shim；核对线程栈、TLS、mmap、信号及动态模块枚举的实际行为。
- [x] 准备正常、GC stress、startup stats 及组合配置的 runtime archive / index，沿用现有 runtime 发布格式。
- [x] 默认产出动态 PIE；支持正式 `native-app` 共享库的初始化、可见性、回调与生命周期。分别选择 executable / shared 所需 CRT、解释器、system libraries 和 linker 参数。
- [x] 按 OHOS 资源处理 libc / libm / pthread / dl 与 compiler-rt，避免继承 GNU 或 musl 的错误默认值。
- [x] 区分 SDK 的链接查找路径与设备运行路径，修正 ELF provider 把宿主 SDK 目录写入 RUNPATH 的问题。
- [x] 明确静态模式合同：首批支持动态 PIE / native-app，静态请求给出明确诊断，不继承 musl 的静态默认值。

主要入口：[runtime composition](../../compiler/toolchain/src/runtime.rs)、[final link](../../compiler/toolchain/src/final_link.rs)、[当前 Linux final link](../../compiler/toolchain/src/final_link/linux.rs)、[ELF namespace](../../compiler/linker/src/namespace/elf/graph.rs)、`runtime/src/platform`。

### T4 · 构建 hmos 基础库

- [x] 从正式 Cone 清单选择 hmos 源码和原生资源，消除实验中的 shadow manifest、手工复制 `.slib` 和外置 wrapper。
- [x] 在 `release.toml` 确定实际支持的 hmos base 集合，在 `prepare_sysroot.py` 准备其依赖闭包。只有真实实现和验收通过的库进入该集合。
- [x] 第一批完成 core / std / test 和必需 runtime，得到正常源码编译、产物消费、链接、运行与测试闭环。
- [x] 已按下表接通本轮二十七库支持集合，分别记录编译、链接和实际运行范围，见[基础库记录](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/BASE-LIBRARIES.md)、[asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/ASYNCIO.md)、[TLS](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/TLS.md)和[终端 / OS](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/TERMINAL-OS.md)。process / TTY / PTY 不在当前 HMOS 源集合中，未运行测试不计为通过。

| 分组 | 具体范围 | 实施与验收重点 |
| --- | --- | --- |
| 启动必需 | runtime、`scoop.core`、`scoop.std`、`scoop.test` | core/std 的真实行为测试、语言与 runtime 组合、设备侧测试事件回传 |
| 低依赖普通库 | `scoop.math`、`scoop.json`、`scoop.cli` | 复用公共代码；math 按 OHOS libc 提供数学符号，不能声明不存在的动态 libm |
| 系统基本能力 | `scoop.platform`、`scoop.concurrent`、`scoop.log`、`scoop.log.console` | 文件/路径、标准 I/O、缓冲区、时钟、线程、锁、环境和系统信息；明确 OS/version 语义及应用可访问目录，验证随机数与 socket 等实际选入能力 |
| 文本及解析 | `scoop.charset`、`scoop.idna`、`scoop.url`、`scoop.regex` | Scoop Unicode／URI 算法、PCRE2；Unicode、编码、边界与错误路径测试 |
| 密码与压缩 | `scoop.crypto`、`scoop.compression` | OpenSSL、zstd、zlib-ng、Brotli 的 OHOS 构建；压缩库的异步部分依赖下一组 |
| 异步与网络 | `scoop.asyncio`、`scoop.tls`、`scoop.tls.asyncio`、`scoop.http`、`scoop.http.asyncio`、`scoop.http.client`、`scoop.http.server` | 先探测实际 I/O 能力，不能假定 io_uring 可用；必要时实现有真实调用需求的 OHOS 后端。TLS 接入实际系统信任来源；验证本地 socket、取消、超时、TLS 错误和 HTTP client/server；HTTP/1 与 HTTP/2 使用普通 Scoop，原生依赖按 TLS／压缩各自准备 |
| 受运行环境约束 | `scoop.terminal`、`scoop.terminal.asyncio`、`scoop.readline`、`scoop.os.nix`；platform 的 process / PTY / 终端控制继续排除 | 显式流、宿主驱动编辑、Unix 文件元数据 / FIFO 已接通；分别记录非交互 shell 与 HAP 的 TTY / PTY / 最小原生 spawn 结果，不据此开放完整进程 API |

本阶段不选入 graphics、window、surface、UI、desktop、tray，以及 Linux / macOS / iOS / Windows 专属库。平台专属能力按实际 API 需求提供，不为 target 名称创建空库。

主要入口：`sysroot/src/*/Cone.toml`、[平台清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/Cone.toml)、[asyncio io_uring 依赖](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/linux/ring.c)、[TLS Linux 信任来源](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/native/system_linux.c)。

### T5 · 更新原生依赖准备流程

- [x] PCRE2 的 OHOS 构建与 JIT OFF、OpenSSL、zstd、zlib-ng、Brotli 的 OHOS 配置均已接通，文本与 URL 已迁移到普通 Scoop；保持仓库固定版本与现有供应源码。
- [x] 已将真正的构建 host 工具选择与 output target 配置分开，去除 hmos 路径上的“目标 OS 必须等于宿主 OS”约束。维护脚本使用交叉编译配置与必要复用，不新增通用交叉编译框架。
- [x] CMake / OpenSSL / Cargo 显式指定目标 compiler、sysroot、库路径和目标参数；configure 不执行 ARM64 鸿蒙程序或退回宿主头库。
- [x] Rust `aarch64-unknown-linux-ohos` 已接入正式 `build_rust_text.py`，生产 job 使用对应 Rust target 和标准库。
- [x] 保持正常输入更新、失败不发布和已有缓存复用；SDK 与目标参数使用已有更新判定，不新增产物复核层。

主要入口：[target_catalog.py](../../scripts/target_catalog.py)、[build_text_backends.py](https://github.com/scoop-lang/scoop/blob/263cbe8f997f33fc643d8755150b4122799778c4/scripts/build_text_backends.py)、[build_rust_text.py](https://github.com/scoop-lang/scoop/blob/263cbe8f997f33fc643d8755150b4122799778c4/scripts/build_rust_text.py)、`scripts/build_openssl.py`、`build_pcre2.py`、`build_compression.py`。

### T6 · 目标资源包与各 host toolchain

- [x] 增加独立 `lib-base-<hmos-target>`，包含实际支持的 `.slib`、native 链接库、runtime archive / index 和许可证。
- [x] 明确 OHOS SDK 目标数据的交付方式。优先沿现有 `native-<target>` 组件放置可随包交付的目标头、CRT、系统链接库与 C++ / compiler-rt 资源；固定版本并收集对应许可。若某部分仍需外部 SDK，则由正式配置定位并给出明确依赖。
- [x] 所有宿主 bin 使用自身可执行的 Clang / LLD；hmos 目标资源不包含 macOS、Linux 或 Windows 的 SDK compiler executable，也不包含模拟器、IDE、ArkTS 或 GUI 依赖。
- [x] 工程工具 [scoop-hmos](https://github.com/scoop-lang/scoop-hmos) 通过 `scoop install scoop:scoop-hmos` 独立安装。三类实测宿主的 Hvigor、OHPM、Node、JRE、ArkTS 与 HDC 由本机开发环境提供。历史设备验收见 T7。
- [x] hmos 目标资源由一个明确的构建任务生产，各 host 消费同一份结果。调整当前“每个 host 重新构建自己的所有 target”的流程，避免同名 hmos 归档内容不同而在 manifest 合并时冲突。
- [x] 将 hmos 加入下节 6 类 host 的可安装目标列表，保持原有默认 target；Windows 的三个 CRT target 仍属于同一个 Windows host 包。
- [x] 更新发行 manifest、`toolchain.toml` 与安装目标清单，复用现有安装协议和 API 文档流程；组件添加 / 更新 / 卸载、重定位与显式外部 SDK 通过验证。安装器实验复用旧宿主归档与当前源码配套工具，新版整包验收仍待执行。

主要入口：[package_toolchain.py](../../scripts/package_toolchain.py)、[package_manifest.py](../../scripts/package_manifest.py)、[install_toolchain.py](../../scripts/install_toolchain.py)、[prepare_sysroot.py](../../scripts/prepare_sysroot.py)、[发行配置](../../scripts/release.toml)。

### T7 · 跨宿主与设备验收

- [x] 将既有 ABI、GC、EH、TLS、callback、协程及基础库测试切换为正式 hmos target，覆盖 release 和确有必要的 debug / ABI 模式。
- [ ] 每类 host 从安装后的工具包编译纯 Scoop、带 C 输入、带 C++ 输入以及消费预编译 `.slib` 的程序；检查目标对象、系统链接资源和动态依赖。
- [x] 三个实测 host 的产物送到同一 ARM64 鸿蒙模拟器执行，分别核对编译、运行退出码和事件。其他三类 host 保留在上项的整包验收矩阵中。
- [x] 二十七库扩展完成后三个宿主各自消费同一组件构建综合 HAP，97 个入口与包含其中的 10 次独立 TLS 互通分别通过，见[资源消费矩阵](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/BASE-LIBRARIES.md#二十七库的三宿主消费)。
- [x] 使用专门的 `tests/hmos-native-app/verify.py` 完成 HDC 运行与结果回收，复用已有 ABI / GC fixture 和 core consumer Cone；不为同一功能复制 fixture，GC stress 仅用于定向用例。
- [x] 验证动态 PIE、小型 native-app 加载、跨线程回调和共享库存活期；若声明静态支持，单列静态验收。
- [x] 三平台验证最小 HAP 的初始化与函数表调用，覆盖 `scoop hmos build/run` 和直接 Hvigor；修改 Scoop 源码、manifest 及本地依赖后均更新动态库，构建失败不安装旧产物。
- [ ] 操作 DevEco GUI 的 Build / Run，单独记录结果；不由直接 Hvigor 验证推导已经完成 GUI 验收。
- [x] 运行相关 Rust、脚本、安装器和现有宿主目标回归，确认新增 target 不改变宿主默认配置或旧目标选择。
- [ ] 保留真机验收项；当前只有模拟器证据。目标初次交付清楚注明系统/API 基线和实测设备，不能宣称未测试设备已支持。

### T8 · 文档与编程材料

- [x] 更新正式构建、SDK 配置、交叉编译、target 安装及 HDC 部署说明；记录支持的 base 库集合和链接模式。
- [x] 按[编程材料工作流](../scoop-programming/UPDATE-WORKFLOW.md)同步受影响的目标条件、命令说明、示例、声明文档与 programming skill；新增 `scoop hmos` 最小外壳示例，Scoop UI 示例留待后续。
- [x] 把实验记录与正式验收结果分开；正式流程通过后，实验 wrapper 和 shadow manifest 不再作为用户构建入口。

## 3. 各宿主的具体清单

以下来自当前 `targets.toml` 的 host 登记；“有 CI”只表示现有 release workflow 有该 job，不表示它已经构建过 hmos。

| host | 现有 release job | 本阶段新增验收 |
| --- | --- | --- |
| macOS ARM64 · `aarch64-apple-darwin` | 有 | 从已验证机器建立正式 target / SDK 资源配置，验证安装包中的交叉编译与设备运行 |
| macOS x86-64 · `x86_64-apple-darwin` | 无独立 job | 核对 x86-64 Clang/LLD 和包内资源；用实际可运行的 x86-64 工具链验证，Rosetta 与真实 Intel 的证据分别记录 |
| Linux ARM64 GNU · `aarch64-unknown-linux-gnu` | 有 | 使用本机 LLVM 和公共 OHOS 目标数据，避免依赖无法在该 host 运行的 SDK compiler |
| Linux x86-64 GNU · `x86_64-unknown-linux-gnu` | 有 | ARM64 交叉编译、C/C++ 资源选择、安装与产物运行 |
| Linux x86-64 musl · `x86_64-unknown-linux-musl` | 无独立 job | 核对 host 工具实际执行及其加载依赖；hmos 的 OHOS libc 不能与 host musl 混用 |
| Windows x86-64 · `x86_64-pc-windows-gnullvm` | 有 | 使用 `clang.exe` / `ld.lld.exe` 生成 ARM64 ELF；处理 Windows 路径和进程参数，避免选择本机 MSVC / MinGW CRT；安装和目标运行 |

当前只有 4 个 release job。六类 host 的目标和打包配置均已修改，实际验收覆盖 macOS ARM64、Linux x86-64 GNU、Windows x86-64；另外三类宿主和新版整包仍需对应的构建 / 安装 / 运行结果。不能把配置已接入或现有 CI job 当作实际验收证据。CI 改动入口：[release.yml](../../.github/workflows/release.yml)。

## 4. 实施顺序与完成判据

1. **先完成正常编译运行闭环：T1 → T2 → T3 → T4 第一批。** 从正式 target 和预编译资源构建程序，在鸿蒙运行；停止依赖实验 wrapper 与 Linux musl identity。这一步是后续工作的可运行基线。
2. **接入 scoop-hmos 和最小 HAP 模板。** 依照[执行方案](EXECUTION-PLAN.md)完成 `new/generate/build/run`、Hvigor 构建依赖、NAPI 宿主和 Scoop 动态库调用；只使用上一步已支持的基础库。
3. **尽早完成所有 host 的可安装交付：T6 与 T7 的 host matrix。** 先用上述基础库验证每个 host 的工具与公共目标资源，及时暴露 Windows、Linux ARM64/musl 和 macOS x86-64 的差异；同时完成 macOS / Linux / Windows 的 HAP 构建和设备运行。
4. **按依赖补齐非 UI base：T5 → T4 后续各组 → T7/T8。** 平台、异步和 TLS 的实现边界以真实系统能力和测试为准；需要限制的 API 明确反映在目标源码选择和文档中。

第一步运行基线、最小 HAP 工具和完整非 UI base 的完成状态分别报告。Scoop UI 继续留在[后续移植记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)，不会成为本阶段 target/toolchain 或外壳模板的验收前提。
