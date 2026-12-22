# HarmonyOS ARM64 运行验证

2026-11-29，在 `codex/harmonyos-validation` 分支验证。编译器与配套命令从源码 revision `3948d410f1c00fb0d342f776e2bd41f3e17db173` 构建。

**Scoop 动态原生程序可以在本次 HarmonyOS ARM64 模拟器上运行。现有 Linux ARM64 target 不能直接当作完整的 OHOS 支持。** 本次使用独立实验目录，将现有 ELF/AAPCS64 编译结果与 OHOS SDK 的原生资源组合；没有向正式 target 目录登记鸿蒙，也没有修改编译器、runtime 或平台库的正式实现。[复现入口](../../spikes/harmonyos/README.md)

## 环境与产物

| 项目 | 本次实测配置 |
| --- | --- |
| 宿主 | macOS ARM64 |
| 开发工具 | `~/repos/command-line-tools`，26.0.1.290 |
| SDK | HarmonyOS 26.0.1 Beta1，native SDK 26.0.1.120，API 26 |
| 设备 | 本机 ARM64 模拟器，hdc target `127.0.0.1:5555` |
| 系统属性 | distribution 为 `HarmonyOS`，fullname 为 `OpenHarmony-7.0.0.105` |
| 内核／页大小 | Linux 5.10.210，AArch64，4 KiB |
| Scoop backend／最终 linker | 仓库配套 LLVM／LLD 22.1.8 |
| 原生 C 编译器 | SDK OHOS Clang 15.0.4，`--target=aarch64-linux-ohos` |
| 原生运行资源 | 同一 SDK 的 sysroot、CRT、libc、libunwind 与 compiler-rt builtins |

实验的 Scoop target identity 仍为 `aarch64-unknown-linux-musl`，仅用于选择已有的 ELF 对象、AAPCS64、小值、GC frame 与异常实现。实验 wrapper 将 C 编译的 triple 换为 OHOS，并添加 `-fno-emulated-tls`。这些产物只保存在实验 sysroot，不能作为普通 Linux target 资源发布或混用。

成功的 Scoop executable 为 AArch64 ELF64 动态 PIE，解释器为 `/lib/ld-musl-aarch64.so.1`，`DT_NEEDED` 为 `libc.so`；具有原生 `PT_TLS` 和 `GNU_RELRO`。程序经 hdc 上传后在设备进程中实际执行，检查其远程退出码与输出，不以 hdc 自身返回 0 代替程序成功。

## 已通过的验证

| 验证 | 实际结果 |
| --- | --- |
| SDK 原生 C 基线 | 默认 emulated TLS 与显式原生 ELF TLS 两种 pthread 程序均通过；独立的静态 C 输出程序也通过 |
| 系统库交叉编译 | core、std、test 均编译成功；std 在本次只完成编译，未运行其完整 API 测试 |
| Scoop release 动态程序 | 中文与含空格 argv、对象跨 GC 存活、异常对象跨 GC、catch 与 finally 均通过 |
| C ABI | 既有 AAPCS64 用例的 debug／release 均通过，覆盖浮点聚合、寄存器耗尽后的栈参数、16-byte 对齐值与间接调用 |
| 跨 Cone／外部线程 | 既有 TLS callback 用例在普通与 moving-GC 模式均通过，覆盖已初始化和零初始化 TLS、外部 pthread attach、managed callback、全局根及 callback 释放 |
| 协程 | 既有挂起／恢复用例在普通与 moving-GC 模式均通过，struct、enum payload 和对象引用跨挂起与 GC 后保持有效 |
| core consumer 测试 | **142/142 通过**；读取设备生成的 `scoop.test` 事件，核对 142 条结束记录、无失败及最终 complete 事件 |

普通程序与 core 测试使用 release；debug 只用于已有 C ABI 正确性用例的模式组合。GC stress 只用于两个定向 GC 用例。

验证源码：[启动／GC／异常程序](../../spikes/harmonyos/smoke/src/main.scoop) · [C ABI](../../tests/fixtures/compiler-correctness/direct-c/linux-aapcs64/program) · [跨线程 TLS callback](../../tests/fixtures/gc-correctness/native/tls-threads) · [协程 GC](../../tests/fixtures/language/coroutines/gc-across-suspension.scoop) · [core consumer 测试](../../sysroot/src/scoop.core/consumer-tests)

## 确认的差异和未闭合项

### SDK 目标布局

直接将 OHOS SDK sysroot 传给 `--target=aarch64-unknown-linux-musl` 的 SDK Clang，编译最小 C 程序即因 `bits/alltypes.h` 缺失而失败。SDK 的目标头文件与库目录使用 `aarch64-linux-ohos`，不能沿用普通 Linux musl 的工具发现与目标参数。此次成功程序使用的是 OHOS 的 libc／CRT，并未验证普通 Linux glibc 或 musl 二进制可以直接部署到鸿蒙。

### TLS

SDK Clang 默认生成 emulated TLS，例如 `_Thread_local counter` 变成 `__emutls_v.counter` 普通对象。直接用它构建 Scoop runtime 时，ABI 检查报告 `runtime is missing the ThreadLocal ABI definition scoop_rt_allocation_context`。

`-fno-emulated-tls` 使原生 runtime 与 Scoop LLVM 对象均使用 ELF TLS。C pthread、Scoop 跨 Cone TLS 及外部线程 callback 已实际验证此配置。它是本次运行所需的显式配置，不能仅因 ISA 相同而忽略。

### Scoop 静态链接

Scoop 的静态构建失败于 [ELF metadata 脚本](../../compiler/toolchain/src/elf/static.ld)：LLD 22.1.8 将 `.scoop_metadata (READONLY)` 中的 `READONLY` 视为未定义符号，随后报告 section 地址错误。未产生可运行的静态 Scoop 程序。

SDK 自身的静态 C 程序运行成功，故该结果只说明当前 Scoop 静态链接脚本与所用 linker 的组合未通过，不说明鸿蒙禁止静态 executable。实验保留错误，未通过删除 metadata 的只读要求绕过它。

### 平台库

`scoop.platform` 编译失败于 [native/process.c](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/process.c) 的 `posix_spawn_file_actions_addchdir_np`。本次 SDK 的 `spawn.h` 未声明该接口；进程工作目录设置实现不能直接沿用当前 Linux 路径。

本次未提供替代 process 实现，也未验证依赖整个 `scoop.platform` 的平台／网络／桌面库。其他接口仍需在正式移植时按实际用法验证，不能从这次 core/runtime 成功推导全平台库可用。

## 结论与范围

现有 AArch64 ELF、AAPCS64、精确 GC、异常和协程实现已表现出可复用性。正式支持应先在规范中定义独立的 OHOS target、source condition、native environment、TLS 与 final-link 配置，再接入实际 SDK 资源；动态链接应以本次通过的组合为起点。静态链接脚本和平台库 process 接口是已经观察到的后续工作，不应把实验 wrapper 固化为普通 Linux target 的行为。

本文件的基础验证限于 ARM64 模拟器上的 hdc shell 原生进程，未运行完整 fixture 矩阵。后续已在同一模拟器的普通 HAP 内验证 native-app 宿主、图形、文字和触摸，范围与结果单列于 [UI 移植验证](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)；真实设备仍未验收。基础复现脚本同时记录静态链接和平台库的失败状态，不能将脚本正常结束解释为正式 OHOS target 已完成。

原始构建日志、设备输出、事件文件和 `results.json` 均保留在仓库外的 `--work-dir`。仓库仅保存源码、复现方式与本记录。
