# 跨宿主共享 target 包

2026-12-10。本文说明新发行的构建、安装和验收规则。第 6 节记录[早期三宿主候选清单](https://release.scoop-lang.org/versions/0.1.0-alpha.1.toml)的验证基线。新方案的实测结果见[发行验收](VALIDATION.md)。

一次发行只维护一组可安装的目标。用户在 macOS、Linux 或 Windows 上执行 `scoopup target list`，看到相同的 triple 集合。每个宿主只默认安装自己的工具链和一个目标。追加某个目标时，所有宿主下载同一份目标包。能否链接项目取决于这次构建用到的工具、目标 SDK 和原生库，能否运行还取决于执行环境。

例如，Apple Silicon 用户要为 Windows MinGW UCRT 构建已声明 `scoop.regex` 依赖的项目，可以在项目根执行以下命令。

```sh
scoopup target add x86_64-w64-windows-llvm-mingw-ucrt
scoop build . --release --target x86_64-w64-windows-llvm-mingw-ucrt -o app.exe
```

安装器只追加 MinGW UCRT 目标包。macOS 版 Scoop 调用随宿主安装的 Clang 和 LLD，使用目标包内的 Windows 头文件、CRT 和导入库。PM 取得 `scoop.regex` 共享源码及该 triple 对应的 PCRE2 归档。产物是 x64 Windows 程序，交给 Windows 运行。

## 1. 哪些集合由谁决定

| 问题 | 依据 | 使用方 |
| --- | --- | --- |
| 编译器认识哪些目标 | [目标目录](../../compiler/target-data/targets.toml)中的 canonical triple、架构、ABI 和实现选择 | 前端、代码生成、工具链和 PM |
| 本次由哪台机器生产目标包 | 发布作业选择的宿主和 [`produced_targets(host)`](../../scripts/target_catalog.py)，每个目标只有一个生产者 | 构建、组包、归档收集 |
| 这个版本可安装哪些目标 | 合并后的 [schema 3 顶层 `targets`](MANIFEST.md#共享目标集合) | 所有宿主的安装器、项目工具链选择 |
| 某个 Cone 版本支持哪些目标 | `[cone].supported-targets`、条件依赖和按 triple 发布的原生归档 | PM 的版本选择和 `Cone.lock` |
| 哪些组合通过了哪些验证 | 该发行的宿主 × 目标验收记录，包括外部 SDK 条件和实际产物 | 发布维护者和用户 |

这沿用 Rust 将本机标准库随宿主默认安装、其他目标标准库列为可选组件的方式。Scoop 的目标包还包含 runtime 和部分平台的完整目标 SDK。目标三元组精确到环境，两个 MinGW CRT、Linux GNU 与 musl、iOS 真机与模拟器各自使用独立归档。[Rust 发行清单生成](https://github.com/rust-lang/rust/blob/main/src/tools/build-manifest/src/main.rs#L269-L281) · [rustup 交叉编译](https://rust-lang.github.io/rustup/cross-compilation.html)

## 2. 同一份目标包如何发布

### 构建任务

[发布工作流](../../.github/workflows/release.yml) 的每个宿主都能安装同一组 18 个目标。Apple Silicon 生产两个 macOS、两个 iOS、鸿蒙和 Wasm GC 包。Linux x86_64 生产本架构的 GNU、musl 包，以及 ARMv7 GNU、musl 和三种 WASI 包。Linux ARM64 生产本架构的 GNU 与 musl 包。Windows x64 生产 MSVC UCRT、MinGW MSVCRT 和 MinGW UCRT 包。正式清单合并四个宿主包、十八个目标包，沿用 schema 3。

- [`targets.toml`](../../compiler/target-data/targets.toml) 中原有的 `distribution_targets` 用于维护构建和原生测试范围。发行编排通过 `produced_targets` 选择本机任务，保留鸿蒙由 Apple Silicon 作业生产一次的安排。ARMv7 与 WASI 单独传给四个安装作业，不进入桌面原生库或宿主直接执行集合。
- [`package_toolchain.py`](../../scripts/package_toolchain.py) 的 `--target` 继续选择本次要生产的组件。CI 和本地发布入口把本次发行的完整目标计划传给各宿主的 [`build_host.py`](../../scripts/build_host.py)，在组装阶段写入 `share/scoop/install/targets.list` 和 `share/scoop/toolchain.toml` 的目标说明。计划变化时更新组包输入，复用已有宿主二进制。各目标包之间、目标包与宿主包之间可以并行生产。
- 宿主包提供可在本机执行的编译器、PM、扩展命令、LLVM 工具及公共 C 头。目标包使用 `lib/<triple>/`、`docs/<triple>/` 和按目标区分的许可目录，包含四种 runtime、两个系统 Cone、链接资源、适用的 SDK 和 profiling 变体。归档内的路径相对安装根，随包 SDK 只提供目标数据。所有宿主共用同一份 `tooling`。详细内容见[组件归属](DESIGN.md#发布物和文件归属)。

### 清单合并与对象路径

[`package_manifest.py`](../../scripts/package_manifest.py) 合并本次选中的组件片段。宿主片段提供 `toolchain`、`default-target` 和宿主要求，目标片段提供 triple、归档 ID 和目标要求。合并器完成以下操作。

1. 检查版本、revision 和 release 一致，核对每个计划目标只有一个生产者、一个目标记录和一个实际归档。正式发行要求实际目标集合与计划一致。缺包、重复生产、冲突片段或缺少宿主默认目标时终止发布，并指出具体任务与 triple。
2. 从顶层 `targets` 生成每个宿主的 `targets` 数组，默认目标在前，其余按 triple 排序。各数组的集合完全相等。两个 iOS 目标齐备时，为每个宿主生成相同的 `ios` 组合。保留这两个 schema 3 字段使现有安装器能直接读取新清单，维护者只配置生产范围和各宿主的默认值。
3. `--local` 清单只列本次提供的目标片段。单机打包或局部验收可以用正式发行的子集，缺少一侧 iOS 包就省略 `ios` 组合。局部清单缺少宿主默认目标时，沿用现有规则，把本次打包的首个目标作为本地初装项。正式发行始终要求宿主的真实默认目标在计划内。

官网的 `tools/publish_release_index.py` 在各宿主都列出顶层全部目标时，直接遍历顶层目标表，为每份归档分配唯一的下载 URL。[旧索引生成器](https://github.com/scoop-lang/scoop-lang.org/blob/9765ca0d1c46a1fa18dfeef61bed4d1205a849b8/tools/publish_release_index.py) 使用消费宿主对应的平台目录，鸿蒙归入 macOS。重试已有的分宿主发行时仍沿用其原始路径。

| 组件 | 新发行的 R2 对象键 |
| --- | --- |
| 宿主工具链 | `<release>/<platform>/scoop-<version>-toolchain-<host>.tar.xz`，`platform` 取 `macos`、`linux` 或 `windows` |
| 目标包 | `<release>/targets/scoop-<version>-target-<triple>.tar.xz` |
| 共享 tooling | `<release>/shared/scoop-<version>-tooling.tar.xz` |

安装器只使用清单记录的路径、大小和 SHA-256。已发布的固定版本继续使用原有 URL 和原有宿主列表。先上传所有归档，再写 `versions/<version>.toml`，通过正式安装验收后切换 `latest.toml`。重试同一发布时复用已上传的相同内容，遇到同一固定版本的内容冲突时停止并报告对象键。

## 3. 安装、升级与离线文档

| 操作 | 预期行为 |
| --- | --- |
| `toolchain install` | 先选择能在本机运行的 host。首次省略 `--target` 时只装该 host 的默认目标，给出 `--target` 时按显式选择安装。Windows 的 gnullvm 宿主仍默认选择 MSVC UCRT。 |
| `target list`、`target list --installed` | 前者读取所选版本的可安装目标并标记已安装项，后者仅列实际安装项。列表查询无需 SDK、编译器探测或联网。 |
| `target add/remove <triple>` | 按当前版本清单增删该目标的独占文件，重复添加复用已安装组件。未知或本版缺少的 triple 在下载前报告版本和目标。操作完成后同步离线文档入口。 |
| `component add ios` | 同时选择真机和模拟器。单独移除其中一个时保留另一个。在 macOS 上另行执行 `scoop install scoop:scoop-ios` 安装 Xcode 工程工具。 |
| `scoop-toolchain.toml` | 项目声明的 `[toolchain].targets` 在选择该版本时检查。缺少已发布的目标时提示带 `--toolchain <version>` 的安装命令。 |
| `update` | 将已选目标和 tooling 带到新版本。新清单缺少用户已选目标时列出缺项，保留原默认版本和选择。成功安装后才切换默认版本。 |

[安装器的组件选择](https://github.com/scoop-lang/scoopup/blob/1133d7da2117fe3f59a15ee85f12a889e4e171c4/src/model.rs) 可继续按所选版本的宿主记录查找目标。生成器保证新清单中的宿主列表一致，安装器无需维护编译器目标目录或第二份平台表。旧版清单及已经保存在安装目录中的清单仍按各自原文解释。

`scoopup` 增删组件时通过安装状态更新 `docs/index.html`。显式 `scoopup docs` 和手工解压还会调用 [POSIX 脚本](../../scripts/distribution/post-install.sh) 或 [PowerShell 脚本](../../scripts/distribution/post-install.ps1)。两者按宿主包内完整的 `targets.list` 排序，默认目标排首位。`--all-targets` 只索引实际安装的目标，`--target` 按现有 `scoop.core.slib` 和站点入口判断目标是否就绪。发布验收要分别覆盖自动更新入口和显式重建入口。

从源码运行 [`install_toolchain.py`](../../scripts/install_toolchain.py) 时，继承的目标中可能包含其他机器生产的包。显式传入 `--prepared-sysroot` 时，从配套目录组装所有选定目标。目录可以来自源码构建，也可将匹配的目标归档解压到同一根目录。解压时保留 `lib/` 和 `share/licenses/`，打包入口会重新生成离线文档。自动从源码构建时，先将已选目标与本机生产范围比较。若超出范围，列出需要准备的 triple，提示提供完整的 `--prepared-sysroot`，保留原安装和默认选择。

## 4. 从依赖求解到运行

1. **选择目标。** `scoop build --target <triple>` 显式选取 canonical triple。省略时取宿主默认目标。编译器按目标目录和所选 Scoop sysroot 工作，普通编译无需读取发行站点或 CI 矩阵。缺少系统库或 runtime 时指出缺少的 triple 和所选 sysroot，普通安装布局下给出 `scoopup target add <triple>` 提示。
2. **求解和下载。** PM 按根、用途和目标筛选版本与条件依赖，从该目标的两个系统库中选取所需依赖。同一项目、同一工具链版本和同一目标在不同宿主可沿用格式 2 的 `Cone.lock`。`source.native` 绑定目标归档及摘要。构建机路径、SDK 位置和宿主工具选择只在本机解析。更换 CRT 时使用另一份 resolution，复用相同版本的共享源码。`resolve` 取得求解所需的元数据和源码，`fetch --locked` 或实际链接按需补取当前目标的静态库。`--frozen` 缺少锁定输入时直接报告。详见[包管理规范](../specs/SCOOP-PACKAGE-SPEC.md#91-按目标分发随包静态库)。
3. **编译和链接。** 使用现有工具链选择与缓存更新逻辑。实际需要生成 C 桥、编译 C/C++、调用 Swift 或链接时才准备相应工具和 SDK。库编译只要求本次使用的输入，最终链接再解析所需的 CRT、启动对象、系统库和 framework。外部 SDK 通过 `--native-sysroot` 选择，Scoop 系统库通过 `--sysroot` 选择。跨目标链接严格使用目标 ABI 和目标库搜索路径。[工具链合同](../specs/SCOOP-IMPL-SPEC.md#1-范围与目标兼容性)
4. **执行。** 编译和链接完成即满足 `build` 的产物要求。`run`、`test` 及 PGO 采集还需要实际执行条件。跨宿主 CI 可把产物送到匹配的系统执行，移动应用交给对应的模拟器或设备。运行失败时分别报告产物目标、当前宿主和执行错误。

宿主的 `requirements` 描述运行工具的条件，目标的 `requirements` 描述目标系统基线和构建环境。例如，在 Mac 上添加 MSVC UCRT 时，安装器只解包该目标。若随后编译缺少 Windows SDK，诊断应指向该 SDK 和配置选项。若某个 Cone 版本缺少这一 triple，PM 按版本约束尝试其他候选，无解时报告依赖路径、版本约束和请求目标。任何阶段都不得静默换用宿主 triple 或另一种 CRT。

## 5. 目标 SDK 与工具需求

| 目标 | 目标包与外部环境的分工 | 交叉构建时的检查 |
| --- | --- | --- |
| Windows MinGW UCRT、MSVCRT | 每种 CRT 自带 `lib/<triple>/toolchain/` 下的 C/C++ 头、启动对象、导入库和 builtins。Clang、LLD 和 Clang 内建头来自宿主 | 检查 PE 机器类型和 CRT 导入表。优先验证 macOS 和 Linux 上直接使用随包工具的组合 |
| Windows MSVC UCRT | Windows 上发现 Visual Studio Build Tools 与 Windows SDK。其他宿主可显式指定带 `msvc.toml` 的 native sysroot | 缺配置时提示 `--native-sysroot` 及 `vc_tools`、`windows_sdk`、`sdk_version`。链接覆盖 MSVC 导入库和 UCRT |
| ARMv7 Linux | 选择带 CRT、libgcc 和目标头库的外部 armhf sysroot，通过宿主 Clang 和 ld.lld 链接 | [固定输入](../../scripts/explicit_sdk.py)为 Bootlin 2026.08-1 的 glibc 2.44 和 musl 1.2.6。动态程序运行下限分别为 2.38 和 1.2.0，检查硬浮点、PIE 解释器和静态 musl |
| WASI | 每包在 `native/sysroot` 提供 wasi-sdk 35 的公共头和所选预览版的 C 头、CRT、静态库与 builtins | P1 调用 wasm-ld。P2、P3 通过同包 wasm-component-ld 调用 wasm-ld，执行需要 Wasmtime。与 Wasm GC 独立 |
| Linux GNU | 由系统或交叉 sysroot 提供目标 glibc 头、启动对象和库。项目使用 GTK 等库时还需目标开发文件 | 需要时指定 `--cc`、`--cxx`、`--linker` 和 `--native-sysroot`。缺少 `features.h` 时报告目标 libc 开发头的来源 |
| Linux musl | 使用匹配架构的 musl 驱动或等价交叉工具链。编译 liburing 源码还需要 Linux UAPI 头 | 检查静态程序及显式动态链接程序的 ELF 机器类型和解释器。缺失默认驱动时提示 `musl-gcc` 和 `--cc` |
| macOS、iOS | 使用对应 Apple SDK，分别选择 macOS、iPhoneOS 和 iPhoneSimulator。Swift、Xcode 工程、签名及设备操作需要对应的 Apple 工具 | 检查 Mach-O 架构、平台和最低部署版本。设备与模拟器分别验收 |
| 鸿蒙 ARM64 | 目标包携带 `lib/<triple>/native/` 下的 OHOS 原生资源，宿主提供 Clang 和 LLD。HAP 打包和部署使用应用开发环境 | 验证共享库的架构、入口、依赖及运行路径。HAP 和设备运行分别记录 |

## 6. 既有发行基线与实施顺序

下表记录早期三宿主 `0.1.0-alpha.1` 候选归档的实际验证范围。每列表示运行 Scoop 的宿主。每行合并的目标具有相同的验证结果。“待验”表示这次没有覆盖该组合。“缺环境”记录 Mac 在只使用发行包和系统默认工具时的结果。

| 目标（共 10 个） | macOS ARM64 | Linux x86_64 GNU | Windows x64 |
| --- | --- | --- | --- |
| macOS ARM64、x86_64 | 运行通过，x86_64 使用 Rosetta | 待验 | 待验 |
| iOS ARM64 真机、模拟器 | 交叉链接通过 | 待验 | 待验 |
| 鸿蒙 ARM64 | 交叉链接通过 | 待验 | 待验 |
| Linux x86_64 GNU、musl | 缺环境，分别缺 glibc 头与 musl 驱动 | 运行通过 | 待验 |
| Windows MSVC UCRT | 缺环境，缺 `msvc.toml` 与对应 SDK 配置 | 待验 | 运行通过 |
| Windows MinGW UCRT、MSVCRT | 交叉链接通过 | 待验 | 运行通过 |

Mac 上的两个 MinGW 实验使用已发布的宿主和目标归档，显式组合到同一临时安装根。带 C FFI 和 `scoop.regex` 的程序生成了两份 x64 PE，锁文件分别引用对应 triple 的 PCRE2 归档，导入表分别选择 UCRT 和 MSVCRT。当时的清单只在 Windows 宿主列出这两个目标。

另一次实验在本地清单副本中为三个宿主列出相同的十个目标。`scoop-install 0.4.0` 在 macOS 上列出十个目标，默认只装本机目标，添加 MinGW UCRT 后成功构建含 Windows API 调用的 EXE。旧宿主包的 `targets.list` 使显式 `docs` 拒绝新目标。在临时安装根把该文件改为完整列表后，显式文档重建、重复添加、拒绝未发行的 Linux ARM64 目标和移除 MinGW 均符合预期。重构前的官网发布脚本在处理这份候选清单时复现了对象路径冲突。

### 实施顺序

| 阶段 | 修改位置与验收条件 |
| --- | --- |
| 1. 生产与清单 | 先同步编译器与产物规范中的发行合同，再改目标计划、宿主组装、组件合并和本地安装入口。用三宿主十目标样本验证每个宿主都列十项、默认目标正确、全站十四份归档。覆盖漏包、重复生产、默认目标缺失和只含一个 iOS 目标的本地子集。 |
| 2. 发布与安装 | 官网从顶层目标表生成统一 URL，三机构建脚本按发布计划核对产物数量。用发布候选对三种宿主逐项增删十个目标，记录实际请求，检查同一目标 URL 和摘要一致。验证默认安装、`--installed`、项目选择、iOS 组合、离线文档、升级缺项及失败后继续使用旧版本。 |
| 3. 交叉构建 | [发行 smoke](../../scripts/release_smoke.py) 分开选择要解包的组件、要链接的目标和要执行的程序。保留现有本机执行与移动链接用例，增加 macOS、Linux 到两种 MinGW 的 C FFI 和 registry 组合。用同一项目在另一宿主执行 `fetch --locked` 和 `build --frozen`，核对同一目标的锁定图、目标归档与 CRT。将交叉生成的 EXE 送到 Windows 运行。 |
| 4. 正式切换 | 发布固定版本后从公开地址复验三台宿主的默认安装和新增交叉组合。将已运行、仅链接、需要外部 SDK 及待验的组合写入[验收记录](VALIDATION.md)，再更新 `latest`。后续逐项验证外部 Linux sysroot、MSVC SDK 和移动端工具，并将结果补入验收矩阵。 |

安装范围扩大时，维护脚本仍按各自的生产分工构建。CI 和本地三机编排要为跨宿主验收传送选定的目标包与对应 registry 归档，按测试需要取用。独立库新增 triple 时按库自己的版本规则发布，已有版本的 `supported-targets` 和静态库归档受该版本约束。
