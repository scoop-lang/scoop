# LLVM 23.1.8、ARMv7 Linux 与 WASI 发行计划

实现和候选验收进度见[发行验收记录](VALIDATION.md)。本计划以 Scoop v0.1.5 的[目标表](../../compiler/target-data/targets.toml)、[发行配置](../../scripts/release.toml)和[四个发布作业](../../.github/workflows/release.yml)为基线。当时编译器登记 15 个目标，发行覆盖 13 个。ARMv7 glibc 和 WASI P1 已分别在 QEMU ARM 和 Wasmtime 上通过 161 项 core 测试及显式帧重链测试，见[运行时回归记录](../runtime/PROGRESS.md#3-功能回归)。

本轮新增 3 个编译目标，补发 2 个已有目标。完成后四个宿主共享 **18 个目标包**，含 17 个 LLVM 目标和独立的 Wasm GC 目标。初装仍只选宿主工具链和默认目标。

| 交付目标 | 当前缺口 | 交付后可执行产物 | 执行验收 |
| --- | --- | --- | --- |
| `armv7-unknown-linux-gnueabihf` | 补发行与安装测试 | glibc 动态 PIE | armhf Linux 或 QEMU ARM 加 glibc 根目录 |
| `armv7-unknown-linux-musleabihf` | 实现并发布 | musl 默认静态，显式动态 PIE | 同一执行环境分别验证静态和 musl 加载器 |
| `wasm32-wasip1` | 补发行与安装测试 | 导出 `_start` 的核心模块 | Wasmtime，Preview 1 |
| `wasm32-wasip2` | 实现并发布 | 导出 `wasi:cli/run@0.2.x` 的命令组件 | Wasmtime，WASI 0.2 |
| `wasm32-wasip3` | 实现并发布 | 导出 `wasi:cli/run@0.3.x` 的命令组件 | 支持异步组件的 Wasmtime，WASI 0.3 |

## 实施顺序

1. 先在 [scoop-support](https://github.com/scoop-lang/scoop-support) 准备 LLVM 23.1.8 候选包，主仓用本地归档联调。尽早用最小 C 程序跑通三种 WASI，确认 P3 所需的编译器、组件链接器和运行器能配合工作。
2. 发布独立的支持仓库版本，主仓固定该版本，完成 LLVM 迁移和全部原有目标回归。保留这个可独立验收的提交，便于区分后端升级与新目标引入的问题。
3. ARMv7 musl 与 WASI P2 可以并行开发。P3 复用 P2 的组件链接流程，单独验收任务上下文。打包脚本可先用 ARMv7 glibc 和 P1 试装，再接入三个新目标。
4. 五个目标全部通过安装、构建、重链和执行验收后，才随同一版 Scoop 发布。任一目标未通过时保留上一版公开索引，修复后重新验收。

## 1. 升级 scoop-support

从包含 [v22.1.8-4](https://github.com/scoop-lang/scoop-support/tree/v22.1.8-4) 的主线开始，保留 ARM 和 WebAssembly 后端的构建及烟测。更新支持仓库的 `scripts/release.toml`、`scripts/inputs.py`、补丁说明和发布工作流，固定 [LLVM 23.1.8 源码](https://github.com/llvm/llvm-project/releases/tag/llvmorg-23.1.8)及对应 SHA-256。同步检查 LLVM、LLDB、libunwind、compiler-rt 的构建脚本，包括 Windows profile runtime 的 `/MD` 选择。

### 九个补丁的处理

对 23.1.8 源码试套后，6 个补丁能直接应用，2 个需要适配，1 个可尝试用上游功能替代。能直接应用只说明补丁上下文匹配。每项用原故障用例对照上游和补丁版，已由上游解决的删除，仍可复现的保留并补齐回归测试。

| 补丁 | 迁移动作 | 必须验证的行为 |
| --- | --- | --- |
| `llvm-windows-statepoint-return-pc` | 可直接试用 | Windows 调用返回 PC 与 GC 栈图一致，覆盖跨宿主发射 |
| `llvm-landingpad-debug-values`、`llvm-byval-debug-values` | 可直接试用 | 完整调试信息下异常入口仍执行必要复制，聚合参数的地址和取值正确 |
| `llvm-dsymutil-section-relocations` | 可直接试用 | macOS x86-64 的 dSYM 保留正确的 TLS 地址 |
| `lld-readonly-output-section`、`llvm-libunwind-eh-index-miss` | 可直接试用 | 静态 musl 的只读段权限正确，有展开索引但未命中时停止查找，避免无界扫描 `.eh_frame` |
| `llvm-libunwind-msvc-seh` | 适配新版构建选项 | MSVC 的 clang-cl 静态展开库保留 SEH 元数据，另验两种 MinGW CRT |
| `lldb-scoop-source-names` | 适配新版 LLDB 接口 | 源码名和链接名、PDB 选择、Linux TLS 与 DAP 断点均可用 |
| `llvm-aarch64-dwarf-tls` | 优先改用上游 `-aarch64-emit-debug-tls-location` | Linux AArch64 发射 `R_AARCH64_TLS_DTPREL64`，LLD 链接后 LLDB 可读线程变量。验证通过后去掉回移补丁，另查 OHOS |

### 支持包交付

- 四个宿主均构建 X86、AArch64、ARM、WebAssembly 后端。保留 `llvm-<host>` 和 `lldb-<host>` 归档、配套 Python 3.13 绑定、现有目标展开库、profile runtime、AArch64 musl builtins、许可和 `SHA256SUMS`。
- 建议由支持仓库按 [wasi-sdk 35](https://github.com/WebAssembly/wasi-sdk/releases/tag/wasi-sdk-35) 固定配套的 `wasm-component-ld`，随四份宿主 LLVM 包提供。验证 Linux glibc 2.35、macOS 和 Windows 上可运行。用 `--wasm-ld-path` 指向同包的 `wasm-ld`，避免依赖开发机 PATH 中的另一套 LLVM。
- 运行支持仓库的脚本单测、构建和 `scripts/smoke.py`。检查 Clang、LLD、调试器、对象工具和 PGO 工具，实际生成 ARM 硬浮点对象和三种 WASI 命令。主仓经 `SCOOP_SUPPORT_DIR` 消费候选归档验证后，支持仓库发布新 tag。首批 `v23.1.8-1` 完成迁移，主仓使用修复 byval 和 NativePDB 位置的 `v23.1.8-2`。

## 2. 主仓切到 LLVM 23

先更新[编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md)的后端版本、优化和调试约定。按实际影响同步运行时规范。以下变更在同一套 SDK 下构建和运行。

- 在 [release.toml](../../scripts/release.toml) 切换 `llvm` 和 `support_tag`。[Cargo.toml](../../Cargo.toml) 与锁文件采用 [inkwell 0.11 的 `llvm23-1-prefer-dynamic`](https://docs.rs/crate/inkwell/0.11.0/features) 和 `llvm-sys 231`。把开发环境、build scripts、CI、fixture、发布及调试器查找路径统一到 `LLVM_SYS_231_PREFIX`。
- 更新 [7 个后端 profile](../../compiler/target-data/src/backend.rs) 的 ID、LLVM API 和 inkwell 版本，同步生成器、目标引用、LIR 和构建缓存标识。复核全部 LLVM 目标的 data layout，重建 runtime、系统库、预编译依赖和 PGO 测试数据。验证旧后端产物不会混入新链接，格式及 ABI 版本按实际变化处理。
- 在 [codegen](../../compiler/codegen/src/) 处理条件与无条件分支拆分、真假后继顺序、intrinsic 签名 API、PGO 分支插桩、GVN 的 `no-scalar-pre` 选项和 GEP 形态变化。覆盖 32 位和 64 位指针，专测循环边界、卡表写屏障及移动回收后的根恢复。
- 回归原有 14 个 LLVM 目标及 Wasm GC 的正常构建流程。四个宿主验证工作区测试、CLI、调试与异常处理，原有 PGO 目标验证采集与反馈。用上一版对照代表程序的运行结果、编译耗时及生成代码性能。ARMv7 glibc 和 P1 在新 SDK 下先复跑既有用例。

## 3. 完成三个新目标

每项先改[语言规范 §12.2.2](../specs/SCOOP-SPEC.md#1222-scoop-源码选择与平台条件)、[运行时规范 §1.2](../specs/SCOOP-RUNTIME-SPEC.md#12-显式根帧和-32-位布局)和[实现规范 §1.1、§2.5、§2.8](../specs/SCOOP-IMPL-SPEC.md#11-显式根帧目标)，再改代码。以 `targets.toml` 登记的目标为准，贯通目标选择、C 桥、源码及依赖的 `when` 条件、PM 锁文件、runtime 选源和最终链接。每个 triple 独立选择系统库、原生输入和构建缓存。用同一工程交替构建验证隔离和再次构建时的复用。

### 3.1 ARMv7 musl

- 采用 `arch = "armv7"`、`os = "linux"`、`env = "musl"`。沿用 GNU armhf 的 ARMv7-A、VFPv3-D16、硬浮点 AAPCS32、ILP32、8 字节栈对齐和 ELF32 EABI5。复用 POSIX 线程、TLS、Immix、显式根帧和显式异常传播。
- 在 [Linux 链接实现](../../compiler/toolchain/src/final_link/linux.rs)和 C 驱动中使用目标 Clang 参数、配套 `ld.lld` 和对应的 armhf sysroot。分别核对头文件、CRT、libc、链接脚本、`__aeabi_*`、64 位原子操作所需的库及 musl 的 64 位时间接口。禁止误用宿主 `musl-gcc` 或 AArch64 builtins。
- 检查 ELF 机器类型和硬浮点属性。GNU PIE 使用 `ld-linux-armhf.so.3`，musl 静态程序没有 `PT_INTERP`，动态 PIE 使用 `ld-musl-armhf.so.1`。三种程序分别在 QEMU ARM 或真机执行，覆盖浮点与结构体传参、C 回调、多线程停世界、移动 GC、异常和调试信息。

### 3.2 WASI P2

- P1/P2/P3 共用 `arch = "wasm32"`、`os = "wasi"`，分别选择 `env` 值 `p1`、`p2`、`p3` 和对应的 `wasm32-unknown-wasipN` LLVM triple。保持 memory32、非共享线性内存、Basic C ABI、显式根帧及串行 Immix。三者的中间对象均为可重定位的核心 Wasm 对象。
- 改造 [WASI 链接配置](../../compiler/toolchain/src/final_link/wasi.rs)和 [scoop-link](../../compiler/linker/src/)，解除 P1 目录和固定三个链接输入的假设。P1 继续使用 `wasm-ld`。P2 使用对应的命令 CRT、wasi-libc、builtins 和 `wasm-component-ld`，直接产出 WASI 0.2 命令组件。P1 的旧 SDK 目录别名只对 P1 生效。
- 统一源码直链和从 `.slib` 独立重链的启动入口、导出与调试信息处理。只支持核心模块的调试段处理在组件组装前完成，保留组件类型信息。通过 `wasm-tools validate` 和 `wasm-tools component wit` 核对实际导入、导出及版本，再用 Wasmtime 执行。
- 在 [run](../../compiler/scoop/src/cli/run.rs) 和 [test](../../compiler/scoop/src/cli/test_run.rs) 中按实际组件版本选择 Wasmtime 运行参数，保留命令参数转发、标准流、测试事件目录映射和隔离测试行为。P3 复用这条路径。

### 3.3 WASI P3

- 先用固定版本的 [Clang WASI 驱动](https://github.com/llvm/llvm-project/blob/llvmorg-23.1.8/clang/lib/Driver/ToolChains/WebAssembly.cpp) 输出的命令行作对照。Scoop、runtime、C 桥和用户 C 对象均按 P3 生成，使用 P3 CRT、libc、builtins、`--cooperative-threading` 和配套 pthread 库，生成 WASI 0.3 命令组件。
- 按 [P3 ABI](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip3.html) 核对任务上下文中的线性栈指针与 TLS 基址。检查 [WASI 平台实现](../../runtime/src/platform/os/wasi.c)的栈边界和 [显式帧代码生成](../../compiler/codegen/src/statepoint/explicit.cpp)的线程状态取址。首期运行单个 Scoop 命令，支持其所需的异步组件调用，不扩展语言线程 API。
- 用延迟提供输入的宿主让程序实际挂起，恢复后触发移动 GC、读取跨挂起保留的引用，再抛出并捕获异常。验证标准流、退出状态和测试事件均可交付。检查最终组件的 `wasi:cli/run` 版本，拒绝误用 P1/P2 输入。任意 WIT 接口生成、HTTP 服务和 `wasm32v1-none` 留在本轮范围外。

## 4. 把五个目标接入发行

### SDK 和归档分工

| 位置 | 计划提供的内容 |
| --- | --- |
| 宿主工具链 | [package_llvm.py](../../scripts/package_llvm.py) 从支持包带入 Clang、`ld.lld`、`wasm-ld`、`wasm-component-ld` 及其运行依赖。四个宿主分别打包自己的可执行文件 |
| 两个 ARMv7 包 | 沿用 [Linux 交叉 SDK 约定](SHARED-TARGETS.md)，目标 C 开发文件由外部 armhf sysroot 提供，通过 `--native-sysroot` 选择。CI 固定两套来源、版本和准备命令，实测后填写各自最低 libc 版本 |
| 三个 WASI 包 | 各包按 [Clang SDK 查找规则](../../compiler/toolchain/src/clang_sdk.rs)，在 `lib/<triple>/native/sysroot` 随附相应的头文件、命令 CRT、libc、builtins 和其他必需库，另附许可。安装后可直接链接，允许显式指定开发 SDK。执行时使用 PATH 中的 Wasmtime |
| 五个目标共有 | 四种 runtime 归档与索引、预编译 `scoop.core`、`scoop.test`、离线 API 文档及许可。沿用显式帧路径，无需额外 libunwind、PGO 变体、桌面原生库或 Wasm GC 的 `host.mjs` |

### 生产和发布

1. 在 [target_catalog.py](../../scripts/target_catalog.py) 的 `produced_targets` 中指定 Linux x86-64 GNU 作业统一生产这五份共享包。沿用 `release_plan` 的唯一生产者检查。把交叉目标与桌面原生库构建、宿主直接执行的集合分开。四个作业的目标包数为 macOS ARM64 6、Linux x86-64 7、Linux ARM64 2、Windows x64 3。
2. 补齐 [release.toml](../../scripts/release.toml) 的三条 `system_cones` 选择和五条目标要求。让 [build_target.py](../../scripts/build_target.py)、[prepare_sysroot.py](../../scripts/prepare_sysroot.py) 和 [package_toolchain.py](../../scripts/package_toolchain.py) 传递各自 SDK，按 triple 准备原生输入和系统库。通过 [package_libraries.py](../../scripts/package_libraries.py) 选入 WASI SDK，检查 [package_component.py](../../scripts/package_component.py) 生成的共享包可在 Windows 和 macOS 使用。
3. 在 [release.yml](../../.github/workflows/release.yml) 将这五份归档及清单片段作为单独的共享 artifact 传给四个安装烟测作业。扩展 [release_smoke.py](../../scripts/release_smoke.py)，分开验证 ELF32、核心模块与命令组件，保留已有 Windows、鸿蒙和其他目标的验收。发布作业等待所有必要验收通过。
4. 保留 [schema 3](MANIFEST.md)。[合并清单](../../scripts/package_manifest.py)必须得到 **4 份宿主包、18 份目标包和 1 份 manifest.toml**。各宿主的 `targets.list`、`toolchain.toml` 和清单列出相同的 18 个目标，各自默认项排首位。检查缺包、重复生产、错误默认项和 `--local` 局部组装。
5. 先用候选归档完成下表验收，再按现有流程上传 GitHub Release 草稿、R2 版本归档和索引，最后公开 GitHub Release。确认新目标各自只占一条 `<版本>/targets/` 下载路径。从公开固定版本再做一次安装与构建，核对相应发布通道的索引。

## 5. 发布验收清单

| 验收环境 | 通过条件 |
| --- | --- |
| 开发与 CI | 按仓库约定先格式化、lint，再运行支持仓库及主仓脚本单测、Rust 工作区测试、fixture runner 单测和完整 CLI fixture。为五个目标分别准备 sysroot，按 release 运行适用的 core 测试和跨 Cone 程序 |
| 四个发布宿主 × 五个目标 | 从默认安装开始，用 `scoopup target list` 和 `scoopup target add` 逐个安装。用已安装工具检查离线文档，执行 `scoop check`、`scoop build`、`scoop test --no-run` 及从 `.slib` 重链。Windows 使用 `sco.exe`。两种 ARM 使用对应外部 SDK |
| Linux 执行验收 | 两种 ARM 在 QEMU ARM 或 armhf 设备运行应用和测试程序。三种 WASI 用 Wasmtime 执行 `scoop run` 和 `scoop test`，覆盖参数、输入输出、退出码、测试事件目录和隔离实例。由 Wasmtime 52 起验证 P3 所需特性，固定实测通过的运行器版本及参数 |
| 专项测试 | 用 `scoop.test` 覆盖日常行为。用 fixture 覆盖 C ABI、显式帧、异常、调试信息分离、重链以及缺少 SDK 或组件链接器、libc 或 WASI 版本错配等诊断。GC 压力测试仅用于根恢复与回收专项 |

交付时同步 [AGENTS.md](../../AGENTS.md)、[构建说明](../../scripts/README.md)、[安装说明](../../scripts/distribution/README.md)、[路线图](../ROADMAP.md)和[编程材料](../scoop-programming/UPDATE-WORKFLOW.md)。在[发行验收记录](VALIDATION.md)分别列出各组合的安装、链接、执行结果与 SDK 要求，原始日志留在仓库外。
