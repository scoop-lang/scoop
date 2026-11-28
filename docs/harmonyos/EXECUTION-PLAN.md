# HMOS target、跨平台工具链与 scoop-hmos 执行方案

2026-11-29。状态：实施中，工作分支 `codex/scoop-hmos` 已合并 `origin/main` 的 `df87ba5b6`。正式 target 与首批基础库通过 [PR #278](https://github.com/scoop-lang/scoop/pull/278) 合入主线；实施中发现的通用链接结果发布缺口已独立通过 [PR #277](https://github.com/scoop-lang/scoop/pull/277) 修复。`scoop-hmos` 与最小模板已接通 macOS 本机的实际 HAP 构建和 ARM64 模拟器安装运行。跨宿主发行、Linux / Windows 运行和其余非 UI base 仍在后续批次中。

当前正式验证入口为 [原生产物验证](../../tests/hmos-native-app/README.md) 与 [scoop-hmos](../../tooling/scoop-hmos/README.md)。macOS 上已验证 debug / release、按钮的 Scoop 返回值、前后台恢复、直接 Hvigor 构建时的应用源码 / manifest / 本地依赖更新、未变更时产物 mtime 不变、编译失败阻止旧 HAP 安装和初始化异常显示。当前 SDK 的 Hvigor 拒绝中文工程路径；生成器和 Scoop 参数支持 UTF-8，完整 HAP 验证使用含空格的 ASCII 工程路径。

公共发行资源已接入：六类 host 的目标清单包含 HMOS，Apple Silicon macOS 单次生产 base / native，最终 manifest 为其他 host 引用同一组件。SDK 准备只复制目标数据，发行 CI 通过仓库变量 `SCOOP_HMOS_NATIVE_SDK` 选择生产节点的固定 Native SDK。macOS 已将真实归档解压并搬迁到含空格目录，省略 `--native-sysroot` 编译 C++ native-app 与 PIE，均在鸿蒙模拟器运行通过。现有 `scoop-install` 在隔离安装目录完成 target 添加、移除、重新添加及版本更新后保留 base / native；此安装器验证复用既有宿主归档，由当前 checkout 的配套命令编译已安装的 HMOS 资源，未把旧宿主包记为新版工具链验收。17 项发行脚本测试和 12 项 target catalog 测试通过；Linux / Windows 的实际宿主编译与 HAP 验收继续单独记录。

第一批交付正式 ARM64 hmos target、运行所需的基础库、各宿主工具链支持，以及 macOS / Linux / Windows 可用的 `scoop-hmos` 外部工具。用户新建项目后，能够构建普通 HarmonyOS HAP，在设备上加载 Scoop 动态库；修改 Scoop 源码后重新构建即可看到结果。

首批只提供一个默认工程模板：**ArkTS 应用外壳 → NAPI 桥接 → Scoop native-app 动态库**。页面仅用于显示和调用 Scoop 中的简单计数逻辑，不依赖 Scoop UI。Skia、XComponent、Surface、窗口、输入法、无障碍、主题、Gallery 和完整 UI 后端留待后续。

详细 target / 基础库任务继续使用 [TARGET-PLAN.md](TARGET-PLAN.md) 的 T1–T8；本文确定新的工具、模板、实施批次和交付顺序。现有 [CLI 验证](VALIDATION.md) 与 [HAP / 图形实验](UI-PORT.md) 是设计依据，尚不能代替正式 target 或三平台验收。

## 1. 沿用 scoop-ios 的哪些做法

| 方面 | scoop-hmos 的方案 |
| --- | --- |
| 工具组织 | 新增独立 Rust workspace `tooling/scoop-hmos/`，模板随可执行文件交付，通过现有外部命令机制运行 `scoop hmos …`；不在编译器内增加工程生成逻辑。 |
| 命令形态 | 提供 `new`、`generate`、`build`、`run`，以及供 Hvigor 使用的隐藏构建入口。成员发现调用 `scoop pm members --json`，复用 `scoop-protocol`，只选一个 `native-app` 成员。 |
| 构建职责 | Scoop 负责 Cone、依赖、runtime、动态库和增量构建；Hvigor / CMake 负责 ArkTS、NAPI 宿主、HAP 和平台签名；HDC 负责安装与启动。 |
| IDE 集成 | DevEco Studio 直接 Build / Run 和 `scoop hmos build/run` 使用同一工程、同一个 Scoop 构建任务。每次应用构建都调用 Scoop，由 Scoop 判断输入是否更新。 |
| 更新方式 | 明确作者文件与生成文件。`generate` 只更新工具拥有的集成文件；相同输入不改内容和 mtime，保留应用源码、资源、签名和用户配置。 |
| 发布 | 复用新加入的 `scripts/build_external_command.py`，在全部宿主 bin 包中安装 `commands/scoop-hmos[.exe]`。目标库单独交付。 |

实现参考：[iOS 设计](../scoop-ios/DESIGN.md)、[iOS 工具](../../tooling/scoop-ios/README.md)、[PM 成员选择](../../tooling/scoop-ios/src/project.rs)、[外部工具构建脚本](../../scripts/build_external_command.py)。不搬用 iOS 工具的 macOS 限制、Xcode / plist 处理、Unix 专属目录发布调用及 UIKit / Scoop UI 模板。

## 2. 首批 target 与资源边界

- 建议正式 target 为 `aarch64-unknown-linux-ohos`，源码条件使用独立的 `os = "hmos"`。实施时先在三份 spec 和目标目录中定稿，再修改消费方；不继续使用 Linux musl 的产物身份。
- 首批设备 ABI 为 `arm64-v8a`。已验证的 ARM64 模拟器与设备使用同一个 OHOS target；不因运行于模拟器而增加未经需求支持的 target。其他 CPU 架构另行规划。
- 复用 ELF64 / AAPCS64 后端。各 host 使用自己的 LLVM 22 Clang / LLD / llvm-ar，选择同一套 OHOS 目标头、CRT、libc、compiler-rt、libunwind、libc++ / libc++abi；SDK 的 ArkTS 等宿主可执行工具另行配置。
- 首个闭环支持动态 PIE 和 `native-app` 共享库；模板中的共享库固定输出为 `libscoop_app.so`，SONAME 与文件名一致，仅导出 `scoop_app_init`。普通 native-app 保持既有输出命名与显式输出参数。首批不承诺静态可执行文件，显式静态请求应按目标支持范围给出清楚诊断。
- 首先准备 runtime、`scoop.core`、`scoop.std`、`scoop.test`，使真实程序、库 consumer 和测试能运行。模板仅使用 core 所需能力，不把网络、图形或完整 platform 库加入默认依赖。
- 其余非 UI 基础库按 T4 / T5 逐组补齐，发布清单只包含已实现并通过验收的集合。最小运行版本与完整非 UI base 分别记录完成状态。

初始 SDK 依据现有实验：Native SDK `26.0.1.120` / API 26，Command Line Tools `26.0.1.290`。已通过的 HAP 配置是 `compatibleSdkVersion = "26.0.0"`、`targetSdkVersion = "26.0.1"`、`runtimeOS = "HarmonyOS"`。实施时核对三个宿主可获得的对应版本，并将 SDK、HAP 最低版本和目标 API 分别记录；不能把数字 `26` 直接代替 Hvigor 所需的版本字符串，也不能由当前模拟器成功推导更低系统支持。

## 3. 命令和项目模板

以下为拟定接口。示例在 Unix 宿主使用 `scoop`；Windows 安装包中的驱动名为 `sco.exe`，对应调用为 `sco hmos …`。

```sh
scoop hmos new hello --group dev.example
cd hello
scoop hmos build
scoop hmos run --device <hdc-target-id>
```

| 命令 | 首批行为 |
| --- | --- |
| `scoop hmos new <path> --group <group> [--name <name>] [--bundle-id <id>]` | 在不存在的目录创建 native-app Cone 和完整的最小 HarmonyOS 工程，打印可由 DevEco Studio 打开的工程目录。Cone 名沿用现有 coordinate 规则；bundleName 按鸿蒙规则校验，默认由 group / name 组成，不默默改写非法名称。 |
| `scoop hmos generate [<Cone 目录或 Cone.toml>] [--project-dir <目录>]` | 通过 PM 选取一个 native-app，默认工程目录为成员下的 `hmos/`；显式相对路径以成员目录为基准。为符合模板约定的已有宿主生成或更新 Scoop 构建集成。缺少宿主、配置或桥接头时报告具体文件。 |
| `scoop hmos build [<输入>] [--project-dir <目录>] [--profile debug\|release] [--no-sign]` | 默认 debug，调用同一工程的 Hvigor，成功后打印本次实际生成的 HAP 路径。release 对应 Scoop release 与 Hvigor release。`--no-sign` 只要求产出未签名 HAP。 |
| `scoop hmos run [<输入>] [--project-dir <目录>] [--profile debug\|release] [--device <id>]` | 先构建，再使用 HDC 安装并启动指定 bundle / ability。仅有一个在线设备时可自动选择；多个设备且未指定时列出候选并报错。模拟器与真机统一使用 HDC target ID。 |
| 隐藏入口 `scoop-hmos hvigor-library …` | 由工程构建任务传入已选 Cone、ABI、配置、SDK 和输出目录，仅编译并放置当前配置的 Scoop 动态库及公共头，不再次调用 Hvigor。参数随构建集成一起实现和测试。 |

`new` / `generate` 不要求设备连接或执行目标编译。`build` 使用本机已配置的 DevEco / Command Line Tools、SDK、Node、JRE、OHPM、Hvigor 及其配套 CMake / Ninja；首批沿用标准工程的一个 `default` product 和 `entry` module，不提供模板市场、设备管理器或自定义打包体系。

建议目录如下，最终文件名随最小可运行原型确定：

```text
hello/
  Cone.toml                         # native-app
  src/app.scoop                     # appInit and counter callback
  hmos/
    AppScope/                       # application metadata and resources
    build-profile.json5             # SDK, product and signing settings
    oh-package.json5
    hvigor/hvigor-config.json5
    hvigorfile.ts
    scoop.generated.ts              # generated Scoop build integration
    scoop.local.json                # ignored machine-local tool overrides
    entry/
      build-profile.json5
      oh-package.json5
      hvigorfile.ts
      src/main/
        module.json5
        ets/entryability/EntryAbility.ets
        ets/pages/Index.ets
        cpp/
          CMakeLists.txt
          bridge.cpp
          AppApi.h
          types/libscoop_bridge/     # ArkTS declarations and package metadata
        resources/
```

`new` 一次性创建作者文件：Cone、Scoop 源码、ArkTS 页面 / Ability、NAPI 桥接、`AppApi.h`、CMake、Hvigor 接入语句、应用元数据、资源和平台构建配置。作者随后正常编辑这些文件。`generate` 维护 `scoop.generated.ts` 及实际必需的少量生成配置；不重写整份 `build-profile.json5`、作者的 `hvigorfile.ts` 或签名设置。生成文件使用固定相对路径和普通说明注释；遇到冲突文件给出路径，不增加来源认证机制。

本机 Scoop 安装根、驱动、sysroot 和必要 SDK 覆盖保存在被忽略的本地配置或既有环境中。驱动支持 `SCOOP_EXECUTABLE`，目标资源支持 `SCOOP_SYSROOT`；未覆盖时从工具安装位置解析，并正确选择 Windows 的 `bin/sco.exe`。SDK 使用所选鸿蒙工程和工具环境的配置，解析规则在实现规范中明确。共享工程不写入当前机器的 `/Users/…` 路径。外层 `scoop --sysroot … hmos` 的外部命令查找语义保持既有合同。

### 最小宿主与 C ABI

1. ArkTS 页面导入 `libscoop_bridge.so`，第一次调用时由 NAPI 桥接加载 `libscoop_app.so`，查找 `scoop_app_init`。Scoop 初始化在正常宿主调用中完成，不在动态加载器回调或 C++ 静态构造函数中运行。
2. 项目 `AppApi.h` 声明非空的 C-layout HostApi / AppApi。HostApi 只传模板实际使用的初值；AppApi 提供计数函数指针及 context。Scoop 用 `foreignCallback` 返回可重复调用的入口，宿主不直接调用 managed ABI。
3. 页面显示 Scoop 返回的初值 0，一个 ArkTS Button 调用 Scoop 加 1 并显示结果。修改 Scoop 中的步长后重新构建，页面应显示新结果。这只验证加载、初始化、函数表调用和源码更新。
4. 使用安装工具链的 `scoop_app.h`。初始化失败时依据状态与 `ScoopAppError.length` 传回可见错误；不把借用的错误字节当作必然以 NUL 结尾的字符串，不让异常跨越 C / NAPI 边界。
5. 每个进程只加载一份 Scoop native-app runtime，初始化一次并保存成功的函数表，模块保留到进程退出。Ability / 页面重建复用已有模块；前后台切换和 `onDestroy` 不执行 `dlclose` 或 runtime shutdown。

这些约定复用 [native-app 语言入口](../specs/SCOOP-SPEC.md)、[runtime §2.8.1](../specs/SCOOP-RUNTIME-SPEC.md) 和 [公共头](../../runtime/include/scoop_app.h)。应用表是模板自身的业务接口，不引入新的通用 ArkTS ↔ Scoop 桥接协议或额外 runtime ABI。

## 4. IDE 与 CLI 共用的构建链

```text
DevEco Build / Run             scoop hmos build / run
           \                   /
            Hvigor entry build
                    |
             Build Scoop task
                    |
       scoop-hmos hvigor-library
                    |
       scoop build native-app Cone
                    |
             libscoop_app.so
                    |
      CMake / NAPI + ArkTS compilation
                    |
       native library packaging + HAP
                    |
           platform signing / HDC
```

- 通过所选版本的公开 Hvigor 任务 API 注册构建任务，建立到 native 构建和 native 库收集 / HAP 打包的实际依赖。本机 Hvigor `6.26.21` 已提供 `registerTask`、`afterNodeEvaluate` 和任务依赖接口；具体任务名和执行时序需用最小工程验证，不能只在 CLI 包装层提前复制 `.so`。
- 每次 Build 都进入 Scoop 的更新判断，包括已有本地依赖、新增源码和 manifest 的变化。外部工具不另建源码扫描 / 摘要缓存，也不靠仅列根 `src/` 的 Hvigor 输入来决定跳过 Scoop。
- hidden helper 将目标、debug / release、所选 SDK、产物名与 SONAME 传给正常 `scoop build`，使用原有 lockfile、缓存与失败不发布行为。目标 / profile 的临时输出分目录，不能把上次构建或另一配置的 `.so` 当成本次成功产物。
- 成功后将 `libscoop_app.so` 放入本次配置的 native 打包输入，最终 HAP 中位于 `libs/arm64-v8a/`；同包包含 NAPI 桥接及实际需要随应用分发的动态依赖。可采用生成的 CMake include 或 Hvigor native 输入配置，按公开接口接入，具体路径由原型确定。
- `libscoop_bridge.so` 使用 SDK 的 NAPI 头和系统链接库。Scoop 侧 C / C++ 目标资源与桥接侧 SDK 使用一致的 OHOS ABI；跨模块只传 C 值和函数表。明确 C++ / unwind 的来源，核对 `DT_NEEDED`，避免重复或缺失依赖。模板不需要 EGL、GLES 或 Skia。
- Scoop 编译失败必须终止本次宿主构建，不继续链接、签名或安装旧 HAP。模板生成或构建不修改系统安全策略。
- HAP 签名沿用 `build-profile.json5` 和鸿蒙工具；真机安装使用正常开发签名。当前模拟器安装未签名实验 HAP 的证据不能替代真机签名验收。首批不代管账户、证书、商店上传或发布流程。
- `run` 安装后检查 HDC 的实际安装结果，再启动对应 Ability。已观察到 HDC 进程退出 0 但安装文本报告失败，必须覆盖这种错误，不能仅依据宿主退出码宣布安装成功。

## 5. macOS / Linux / Windows 支持与交付

### 宿主工具和目标数据分别处理

| 部分 | 交付 / 定位方式 |
| --- | --- |
| Scoop 驱动、LLVM、`scoop-hmos` | 随每个 host 的 bin 包交付；外部工具用该 host 的可执行格式，Windows 为 `.exe`。 |
| OHOS 目标资源 | 沿用 `native-<target>` 放置可随包交付的目标头、CRT、libc、compiler-rt、C++ / unwind 资源；所需外部 SDK 通过正式配置定位。固定资源版本并收集对应许可。 |
| Scoop 基础库和 runtime | 沿用 `lib-base-<target>`，仅包含已支持的 base 集合；通过现有 target 安装关系关联 native 资源。首批不新增包含 GUI 的聚合组件。 |
| Hvigor、OHPM、Node、JRE、ArkTS 编译工具、CMake / Ninja、HDC | 使用宿主可运行的 HarmonyOS 开发工具。它们不属于跨宿主共享的目标数据，不能将本机 macOS SDK 可执行文件复制进 Linux / Windows 包。 |

目标资源由指定 job 生产一次，各 host 包和发行 manifest 引用同一份归档；所有 host 使用自身 LLVM。改造现有打包循环，防止每个 host 发布内容不同的同名 hmos 归档。`scoop-hmos` 本身在全部 host 包构建、收集许可并安装，复用外部命令通道，无需修改分派器增加 hmos 特例。

跨平台实现使用 `PathBuf` / `OsString` 和进程参数数组。Hvigor / OHPM 优先由所选 Node 调用其标准 JavaScript 入口，本机工具已提供 `hvigor/bin/hvigorw.js` 与 OHPM 的 `bin/pm-cli.js`；配置 SDK 所需环境，避免依赖 Bash 或拼接 Windows shell 命令。Windows 的盘符、空格、中文目录、换行和文件发布行为均纳入测试，目录生成不依赖 Unix symlink 或 macOS 专用系统调用。

### 验收矩阵

| 宿主 | hmos target / 工具包验收 | HAP 工具验收 |
| --- | --- | --- |
| macOS ARM64 | 安装包、C / C++ / Scoop 交叉编译、预编译库消费、设备运行 | 首批完整 `new → build → run`；DevEco 直接 Build / Run；ARM64 模拟器和可用真机 |
| Linux x86-64 GNU | 同上，使用 Linux LLVM 和公共目标资源 | 首批完整 `new → build → run`，通过 HDC 连接设备；不要求本地模拟器 |
| Windows x86-64 | 同上，验证 `sco.exe`、LLVM `.exe` 和目标资源选择 | 首批完整 `new → build → run`；DevEco 直接 Build / Run；验证含空格 / 中文的项目路径 |
| macOS x86-64 | 完成已登记 host 的构建、安装和目标执行验证；区分 Rosetta / Intel 证据 | 构建对应外部工具；核对 SDK 宿主架构，HAP 能力以实际工具与运行结果登记 |
| Linux ARM64 GNU | 使用本机 LLVM；不能依赖 x86-64 SDK compiler 完成 Scoop 交叉编译 | 构建对应外部工具；核对 ArkTS / JRE / HDC 的宿主架构和实际 HAP 结果 |
| Linux x86-64 musl | 验证宿主工具自身加载依赖，不能把 host musl 当 OHOS libc | 构建对应外部工具；单独核对鸿蒙宿主工具的 libc 要求和实际 HAP 结果 |

三平台可用的交付条件包含前三行完整 HAP 链路，不能用 `--help`、模板生成或仅编译 `.so` 代替。其余三类仍属于正式 target / toolchain 的任务范围；外部 SDK 的宿主架构、libc 要求及 HAP 验收状态单独公开，不能从工具编译成功推导全部 SDK 可用。Linux 的完整 SDK / ArkTS 构建链在实施起点优先核对，不把依赖 macOS 远程构建作为默认实现。

## 6. 按批次执行

| 批次 | 具体工作和主要代码入口 | 完成判据 |
| --- | --- | --- |
| E0：定稿规范和 SDK 基线 | T1；三份 spec、`compiler/target-data/targets.toml`；补充外部命令 / 工程构建合同。核对三平台 SDK、Hvigor、OHPM、Node、JRE、CMake / Ninja、HDC 的版本及可执行性。 | target、`when.os`、动态链接模式、SDK / 最低 API 和三平台依赖清楚；最小原生 NAPI 工程能在三平台构建，尽早闭合 Linux / Windows 工具问题。 |
| E1：正式 target 和 LLVM / runtime | T2 / T3；`compiler/target-data`、`compiler/toolchain`、codegen / linker 相关枚举、runtime composition。接通 CRT、C++、unwind、TLS 和最终链接。 | 正常 CLI 以正式 target 产生 ARM64 PIE / native-app，在鸿蒙运行；不使用实验 wrapper 或 musl identity。 |
| E2：第一批基础库 | T4 第一批；`prepare_sysroot.py`、`release.toml`、core / std / test 及必需原生后备。 | 从已准备 sysroot 消费 `.slib`；core、GC / EH / TLS / callback 等定向用例通过，后续模板只依赖已交付能力。 |
| E3：scoop-hmos 和唯一默认模板 | 新增 `tooling/scoop-hmos/`、模板、CLI / 项目选择 / Hvigor / HDC 模块、独立 Cargo 测试及 `scripts/build_scoop_hmos.py`。先闭合一个真实工程，再完成三平台进程与路径差异。 | `new/generate/build/run` 可用；页面显示 Scoop 结果；IDE 与 CLI 都可在修改 Scoop 后重新构建；生成器保留作者文件，失败构建不安装旧产物。 |
| E4：各 host 安装交付和三平台 HAP | T6 / T7；`package_toolchain.py`、`package_manifest.py`、`target_catalog.py`、`release.toml`、发行 workflow、安装器集成测试。复用 `build_external_command.py` 构建工具。 | 六类已登记 host 完成目标工具链验证；三平台首批环境从安装包完成 HAP 构建和运行；目标组件可添加、更新、卸载并在新路径使用。 |
| E5：补齐非 UI base 与材料 | T4 后续各组 / T5 / T8；原生依赖准备脚本、受影响 Cone、CLI 帮助、programming skill / 示例、使用及验收文档。首个可运行版本的文档随 E3 / E4 一起交付。 | 分组完成文本、系统、密码 / 压缩、异步 / 网络和终端能力；每项按真实 API 和测试登记，清楚区分最小 base 与完整 base。UI 另立后续阶段。 |

实施顺序为 **E0 → E1 → E2 → E3 → E4**；SDK 可用性和跨平台基础调用在 E0 提前验证，不等最后打包才发现。E5 按基础库依赖推进，不要求先移植完整网络 / 终端栈才能交付最小 HAP 模板。

安装器的实现由现有发行体系所在仓库维护。本仓库先正确生成 target / native 组件关系，并做真实安装验证；若安装器存在目标或组件白名单，在对应实现中同步修改。不为 hmos 另写安装器，也不把当前未实现的安装命令写成已经可用。

### 已知问题在何处闭合

| 已观察到的问题 | 对应工作 |
| --- | --- |
| musl 的静态默认值、C++ 限制不能直接用于 OHOS | E1 独立 native environment / final-link profile；首批动态 PIE / shared |
| SDK Clang 默认 emulated TLS；SDK 15 与仓库 LLVM 22 的资源布局不同 | E1 原生 TLS 参数统一，显式解析目标 CRT / builtins / C++ / unwind；真实链接与运行验收 |
| SDK 库路径被 ELF provider 放入 RUNPATH，unwind 可能重复 | E1 区分链接查找与设备运行路径，明确 system provider 和 unwind 来源；E3 核对 HAP 中依赖 |
| `posix_spawn_file_actions_addchdir_np` 缺失，Linux 的 libm / 证书路径不能照用 | E2 / E5 修改实际选入库的实现与 manifest；不增加空实现 |
| asyncio 依赖 io_uring，HAP 沙箱与 hdc shell 的能力不同 | E5 独立探测与行为验收；shell 成功不等同于普通应用支持 |
| 手工复制 `.so` 不能保证 DevEco Build 更新 Scoop | E3 建立并实测 Hvigor 依赖；修改本地 Cone 依赖也须反映到 HAP |
| 多 host 独立生产同名目标包会冲突 | E4 公共目标资源单次生产、所有 host 引用 |

## 7. 验收与首批完成清单

实现后先格式化和 lint，再运行与变更对应的测试。编译器 / target 变更使用相关 Rust 测试及必要的正式 CLI fixture；独立外部工具运行自身 Cargo 测试；Python 使用仓库固定 Ruff 版本。普通库行为放在 Cone 测试，GC stress 仅用于小型定向测试，不对完整 HAP 全局启用。

- [ ] 从安装后的各 host 工具链，以正式 hmos target 编译纯 Scoop、C / C++ 输入和预编译 `.slib` consumer，并在鸿蒙核对实际运行结果。
- [ ] 新建项目、在 workspace 中选择成员、已有 native-app 接入、多成员诊断和普通路径错误符合现有 PM / CLI 规则。
- [ ] 重复 `generate` 无 diff / mtime 变化；作者修改源码、资源、应用元数据或签名配置后仍保留；没有鸿蒙 SDK 的环境可正常创建工程。
- [ ] 三平台完整 `new → build → run`；debug / release 配置映射正确；HAP 包含 ARM64 Scoop 动态库和必要依赖，导出 / SONAME / RUNPATH 正确。
- [ ] DevEco 直接 Build / Run 能重新编译 Scoop。分别修改应用 Scoop 源、本地依赖和 manifest，看到对应更新；未变化构建复用结果，保持真实源码、工具和原产物存在。
- [ ] 故意引入 Scoop 编译错误，宿主构建失败且不安装旧 HAP；初始化失败、缺失 SDK / target 库、无设备、多设备、安装 / 启动失败都有准确诊断。
- [ ] 模板初始值与按钮结果来自 Scoop；重新构建反映源码变化，前后台切换 / Ability 重建不重复初始化或卸载 runtime。
- [ ] 模拟器和真机验收分别记录系统版本、ABI、SDK 和签名方式；从实际安装的 HAP 验证加载与调用，不能只记录构建成功。没有完成的设备 / host 格子保持未完成状态。
- [ ] 发行、安装、目标添加 / 更新 / 卸载和路径迁移通过；既有 macOS / Linux / Windows 默认 target 回归正常。
- [ ] 随功能同步 `scripts/README.md`、工具 README / 帮助、发行说明、ROADMAP，并按[编程材料工作流](../scoop-programming/UPDATE-WORKFLOW.md)更新目标条件、命令及最小示例。原始日志和构建产物留在仓库外，文档只保留结果和限制。

首批完成意味着：**正式 target + 必需基础库 + 各宿主交叉工具链 + 三平台 scoop-hmos + 可重新构建并运行的最小 HAP / Scoop 动态库模板**。非 UI base 其余分组沿原清单继续推进，Scoop UI 移植不进入这批验收。
