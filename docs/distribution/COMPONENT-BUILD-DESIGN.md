# 宿主工具、共享工具和目标库的构建与打包

本文记录 schema 2 的历史构建过程。本轮 schema 3 的组件边界和当前命令见[发布设计](DESIGN.md)与[构建脚本说明](../../scripts/README.md#独立构建与打包发行组件)。


本文记录历史 schema 2 的构建流程，扩展已迁出，当前发行只含宿主与目标包。现行组件边界及 50 个 Cone 的发布批次见[发布组件设计](DESIGN.md#2026-12-发布组件与标准库迁移)和[迁移清单](REGISTRY-MIGRATION.md)。

2026-12-02 · 构建与发行设计。脚本用法与 schema 2 分别见[维护脚本说明](../../scripts/README.md)与[发行索引](MANIFEST.md)。

VSIX 每次发行构建一次，供所有宿主安装。每个 target 可以独立准备第三方依赖、编译基础库或编译 UI 库。例如，只改 `scoop.ui.component` 时，维护者可以直接使用已有的宿主工具、基础库和 Skia 构建 UI 并重打 GUI 包。

## 1. 原有构建流程

- `package_toolchain.py` 在同一次调用中准备 LLVM 源码、构建 VSIX、LLVM、LLDB 和 Rust 命令，然后遍历宿主支持的目标。拆分前四个宿主都会制作 `sources` 和 `vendor` 归档，上传时才选用 Apple Silicon 作业的一份。仓库级打包锁还把写入 `sysroot/commands`、目标库及扩展工作区的操作串在一起。[发行入口](../../scripts/package_toolchain.py) · [发行工作流](../../.github/workflows/release.yml)
- 桌面、iOS、鸿蒙各自串起 OpenSSL、文本后端、Skia 等步骤。`prepare_sysroot.py` 默认编译该 target 的全部 Cone 和四种 runtime。桌面及鸿蒙在装包时才划分 base／GUI，iOS 则把真机和模拟器的全部库装进同一个 `ios` 包。[目标准备](../../scripts/prepare_sysroot.py) · [目标组件入口](../../scripts/build_target.py)

## 2. 构建单元

`host` 表示工具在哪台机器上运行，`target` 表示生成的程序针对哪个目标 ABI。例如，Windows 的 Rust 宿主是 `x86_64-pc-windows-gnullvm`，同一套命令能生产 MSVC UCRT 和两个 MinGW CRT 目标。脚本从现有目标目录取得这些身份及支持关系。[目标目录](../../compiler/target-data/targets.toml)

| 单元 | 直接输入 | 输出和使用方 |
| --- | --- | --- |
| `host <host>` | 宿主工具链、固定 LLVM 源码和补丁或已有 LLVM／LLDB prefix、Scoop 的 Rust workspace 和外部命令 | 可运行的 `scoop`、`scoopc`、`scoop-link`、`scoop-lsp`、`scoop-pm`、生成器和外部子命令，以及 LLVM／LLDB／Python 的发行文件，装入 `bin-<host>`。内部 `scoop-runtime-builder` 与编译器在同一次 Cargo 构建中生成，和 LLVM SDK 一起留在工作目录 |
| `tools` | 扩展、Tree-sitter 语法、npm lockfile、编程 skill | 每个 release 生成一份带 WASM 的 VSIX，和 skill 一起装入全局 `tools`。扩展从用户所选宿主调用相应的 LSP 和调试器 |
| `vendor-base <target>` | 此目标用到的上游源码、补丁、目标 C／Rust 工具链及适用的 SDK | 准备 OpenSSL、文本、URL、PCRE2、压缩及适用的 unwind 等目标头文件和机器库，供 base 编译与组装。相同的源码选择也用于制作可选 vendor 源码包 |
| `base <target>` | 已构建的宿主 Scoop 命令与 runtime builder、目标基础原生依赖、基础 Cone 和 runtime 源码 | 基础 Cone 的 release `.slib`、四种 runtime 归档及各自的 `index.cbor`。将它们和应用链接所需的基础原生库装入 `lib-base-<target>` |
| `vendor-gui <target>` | 此目标的 Skia 源码与补丁、目标图形后端及 SDK | 产出目标 Skia 库和开发头。Linux GNU 同时准备来自系统开发包的 GTK、libadwaita、tray 等链接输入。该组上游源码可单独打包 |
| `gui <target>` | 宿主 Scoop 命令、已构建的同目标 base、UI 原生依赖和 UI Cone 源码 | 编译 GUI Cone，和目标所需的 Skia、桌面链接库一起装入 `lib-gui-<target>`。runtime 由同目标 base 提供 |

宿主 SDK 可以在多次 Rust 构建之间复用。宿主工具链构建 `scoop-bundle`、`scoop-api` 和 `scoop-pgo`。用户另行安装移动应用工程工具，宿主包不收集这些工具的源码、模板和依赖许可。文本算法作为普通 Scoop Cone 在 base 阶段按 target 编译，固定数据的生成是显式维护步骤。Linux／Windows 编译目标 `libunwind` 时复用同一份 LLVM 上游输入。MinGW 和鸿蒙需要的目标 SDK 各准备一次，基础和 UI 配方共用该目标的 SDK。[宿主外部命令](../../scripts/build_external_command.py) · [文本库](../text-backend/DESIGN.md) · [Linux unwind](https://github.com/scoop-lang/scoop-support/blob/main/scripts/build_llvm_unwind.py) · [鸿蒙 SDK](../../scripts/prepare_hmos.py)

### 在编译前划分基础库和 UI 库

由 `cone_plan` 一次选择目标源码、生产依赖和拓扑顺序，并在这一步划分基础和 GUI Cone，取 `scoop.window`、`scoop.graphics` 以及直接或间接依赖它们的 Cone 为 GUI，其余为 base。两个入口按各自的有序清单调用现有的 `build_cones`。基础步骤生成 GC stress 和启动统计两个开关对应的四种 runtime 配置。构建 GUI 时直接从目标 sysroot 查找基础 `.slib`。[Cone 选择](../../scripts/prepare_sysroot.py) · [运行时规范第 7 节](../specs/SCOOP-RUNTIME-SPEC.md)

按当前生产清单计算，每个 Darwin 和 Linux GNU 目标都是 28 个基础 Cone、19 个 GUI Cone，三个 Windows 目标各为 27／19，iOS 真机和模拟器各为 28／15，鸿蒙为 27／15，两个 Linux musl 目标各为 28／0。数字用于核对这次拆分，实际选择始终由源码清单计算。musl 的完整构建在 base 结束。显式请求该目标的 `gui` 或 `vendor-gui` 时，入口报告该目标只提供基础库。[移动平台库清单](../../scripts/release.toml)

## 3. vendor 源码如何按目标交付

维护者按 `(target, vendor-base)` 或 `(target, vendor-gui)` 选择源码。源码归档包含对应的上游文件、版本说明、许可和补丁，解压后落在原有的 `vendor/` 相对路径。编译好的 `.a`、导入库及运行所需文件随相应的 `lib-base`／`lib-gui` 交付。日常构建应用只需安装预编译目标组件。

同一份原文件可以服务多种 ABI。发行索引把每个 target 的 vendor 选择写成归档列表，每个共享归档在一个 release 中只压缩、上传一次。按当前实际输入分包如下。

| 源码归档 | 内容 | 哪些选择引用它 |
| --- | --- | --- |
| `vendor-base-common` | OpenSSL、HTTP 标准表许可、publicsuffix、PCRE2、uriparser 参考源码及许可、压缩后端、Rust 文本依赖、Ryu 及 num-bigint 的移植归属说明 | 各目标的基础库 |
| `vendor-backtrace`、`vendor-uring` | 分别保存 libbacktrace、liburing | 使用 libbacktrace 的 runtime、使用 liburing 的 Linux asyncio 分别选取；Windows 浮点解析使用 std 的 Scoop 实现 |
| `vendor-llvm` | 固定 LLVM 原归档和 Scoop 维护的 LLVM、LLDB、unwind 补丁 | 宿主工具源码，以及从该源码编译 unwind／compiler-rt 的基础库目标 |
| `vendor-gui-common` | Skia 及各 GUI 目标共用的上游归档、配套说明和构建补丁 | 提供 GUI 的目标，包括两个 iOS 目标 |
| `vendor-gui-windows`、`vendor-gui-hmos` | Windows Skia 配方额外使用的 D3D12MemoryAllocator、SPIRV-Cross、zlib，以及鸿蒙配方额外使用的 FreeType，分别随附许可 | Windows GUI 或鸿蒙 GUI |

基础和 UI 配方各自提供实际使用的输入列表，源码组装从该列表选文件。Skia 的公共大归档有唯一归属，平台额外归档按需追加。GTK 和 tray 的开发文件取自系统，留在 Linux GNU 的原生依赖准备步骤。直接编入 Cone 或 runtime 的 liburing、Ryu 等源码沿用原有编译方式。第三方许可随实际分发的二进制组件收集。[Skia 配方](../../scripts/build_skia.py) · [Windows 图形输入](../../scripts/build_skia_windows.py) · [鸿蒙图形输入](../../scripts/build_skia_hmos.py) · [runtime 源码选择](../../compiler/toolchain/src/runtime/sources.rs)

全局 `sources` 继续交付 Scoop 自己的 `src/`、Cone 清单、native 胶水、示例和公开 FFI 头。制作这份归档时从 `runtime/include` 直接取三份公开头，因而可以在全新 checkout 上独立打包。各组件在安装根下保留现有路径，LSP 源码导航和 post-install 文档生成继续使用相邻的 `src/`。[源码组件设计](PACKAGING-DESIGN.md) · [公开头的现有来源](../../scripts/prepare_sysroot.py)

## 4. 脚本入口和产物交接

| 入口 | 职责 |
| --- | --- |
| `scripts/build_host.py` | 构建当前宿主的 SDK、Rust 命令和内部 helper，接受已有的 `--llvm-prefix`、`--debugger-prefix`。在该宿主完成动态依赖收集、加载路径调整、适用的签名和许可收集，得到可归档的宿主目录 |
| `scripts/build_tools.py` | 复用现有 VSIX 构建流程，支持显式传入已经构建的 VSIX，并准备 skill。Node、npm 和 WASM 工具在这里使用 |
| `scripts/build_target.py --target T --part PART` | 只运行所选的 `vendor-base`、`base`、`vendor-gui` 或 `gui`。复用现有的第三方构建脚本、Cone 编译和 runtime 准备函数。需要的先决产物从工作目录或显式 prefix／sysroot 取得，缺失时报告目标和路径 |
| `scripts/package_component.py COMPONENT` | 从已准备好的文件组装所选归档，并写该组件的索引片段。目标库支持 `--target` 与 `--prepared-sysroot`。选择 `vendor-base`／`vendor-gui` 时按目标直接打包已有源码，源码打包本身无需目标 SDK 或编译器 |
| `scripts/package_toolchain.py` | 保留一键发行入口，按所选宿主和 target 调用上述步骤，最后用 `package_manifest.py` 汇总。本地 `install_toolchain.py` 使用相同入口，并继承已安装目标和组件选择 |

各入口默认共用工作根 `tmp/package/`，用 `--work-dir` 覆盖。`host/<host>/` 保存宿主 SDK、可运行工具和内部 helper，`tools/` 保存共享扩展，`targets/<target>/sysroot/` 保存该目标的开发头、机器库、runtime 和 `.slib`。目标配方显式传入各自的 `--prefix`，按所选步骤读取 SDK、GN、GTK 或 musl 头文件等参数。Cone 源码与直接引用的 `../../vendor` 从 checkout 读取，runtime builder 分别接收 runtime 和 vendor 源目录。开发者显式准备仓库 sysroot 时仍可选择原目录。

发行作业把同一个 `--version` 和 `--revision` 传给宿主构建和各个组包入口，归档输出到 `tmp/dist/scoop-<version>/` 或显式输出目录。独立的本地调用沿用发行配置版本与当前 Git revision 的默认值。打包已有产物时直接选用对应发行身份和输入目录。

例如，在 macOS ARM64 上只构建并打包基础库，最短调用为

```sh
target=aarch64-apple-darwin
python3 scripts/build_host.py
python3 scripts/build_target.py --target "$target" --part vendor-base
python3 scripts/build_target.py --target "$target" --part base
python3 scripts/package_component.py lib-base --target "$target"
```

同一工作根中，追加 UI 依次调用 `--part vendor-gui`、`--part gui` 和 `package_component.py lib-gui --target "$target"`。只修改 UI 的 Scoop 源码时，从 `--part gui` 开始即可。只打维护用 GUI 源码包，执行 `package_component.py vendor-gui --target "$target"`。只重打基础二进制包，可给最后一条命令传入已有的 `--prepared-sysroot`。全局工具通过 `build_tools.py` 和 `package_component.py tools` 独立完成。

沿用各配方的输入更新判断和共享下载目录。输入未变且结果齐备就直接复用，首次生成归档时记录其大小和 SHA-256，索引合并复用已生成的归档记录。不同目标有独立的写入目录，同一产物的并发写入使用现有文件锁及临时文件替换。局部构建失败可以从失败组件重试，完整 release 只引用本次成功产出的组件。[现有锁和复用逻辑](../../scripts/build_support.py) · [下载目录](../../scripts/download_support.py)

## 5. 发行索引、安装和 CI

schema 2 在顶层记录 `tools`、`sources` 和可选维护源码 `vendor-llvm` 的归档 ID。宿主记录 `bin`、默认目标和可选目标。目标记录 `base`、`vendor-base`，以及适用的 `gui`、`vendor-gui`、`native`。例如，Linux ARM64 GNU 的目标片段为

```toml
[targets."aarch64-unknown-linux-gnu"]
base = "lib-base-aarch64-unknown-linux-gnu"
gui = "lib-gui-aarch64-unknown-linux-gnu"
vendor-base = ["vendor-base-common", "vendor-backtrace", "vendor-uring", "vendor-llvm"]
vendor-gui = ["vendor-gui-common"]
```

每个 ID 对应既有 `archives` 表中的路径、大小和 SHA-256。默认安装选择宿主 `bin`、全局 `tools` 和 `sources`、默认目标 `base` 及该目标必需的 `native`。追加 GUI 选择同目标的 base 和 gui。维护者可单选某一目标的基础或 UI vendor 源码，安装多个目标时按归档 ID 合并下载。已有 `vendor` 整组选择可展开为宿主 LLVM 源码和已选目标／库组的源码。移除某个目标时，仍被其他已安装选择引用的共享归档继续保留。

| 平台 | 构建与安装的具体处理 |
| --- | --- |
| iOS | 真机与模拟器分别用各自 Xcode SDK 生成 base、gui。现由 iOS 整包交付的 `libscoop_skia.a` 和图形许可移入各自的 gui。Apple Silicon 宿主记录中的 `ios` 改为这两个 target 的列表。`component add ios` 一次选取二者的 base 和 gui，单独添加某个 target 时只取该目标 |
| 鸿蒙 | 由现有 Apple Silicon 生产者构建一套 base、gui 和 `native`，所有支持鸿蒙的宿主引用它们。原生 SDK 放在 `lib/<target>/native/`。按现有鸿蒙合同保留 base 中的配套开发头，例如 PCRE2 头。将 CI 对 lib 包统一检查 `.h` 的规则改为按目标内容检查 |
| Windows | 同一套宿主命令服务三个 CRT／ABI 目标。两个 MinGW 目标各有 `native` 归档，分别携带 CRT 配置头、启动对象和目标库，公共 MinGW 头仍由宿主交付。MSVC 目标使用本机 SDK |
| Linux 与 macOS 桌面 | Linux 的 x86_64、ARM64 GNU 宿主各生产同架构 GNU、musl 目标，GUI 只随 GNU 提供。Apple Silicon 生产 arm64 和 x86_64 Darwin 目标 |

宿主提供 `VERSION`、`share/scoop/toolchain.toml`、受支持的 `targets.list` 和对应平台的 post-install。宿主说明字段可由仓库配置、Cone 清单和扩展版本生成。把现有 `<target>.list` 与 `<target>.gui.list` 分别随 base、gui 包交付，直接使用本次构建的有序清单。安装后只为已安装的目标和库生成文档。[POSIX post-install](../../scripts/distribution/post-install.sh) · [PowerShell post-install](../../scripts/distribution/post-install.ps1)

CI 增设一个共享作业，构建一次 VSIX，制作 `tools`、`sources` 和本次发行用到的 vendor 源码归档。沿用现有四个宿主 runner，每个先构建一次宿主工具，再在同一 runner 上按其负责的目标运行所需步骤，直接复用本地开发 SDK。目标目录描述哪些宿主可以消费某目标，CI 为每份机器产物只安排一个生产者。单组件打包到写出自身片段即完成。本地索引可以只汇总宿主、共享工具和源码、目标 base 及必需的 native。GUI 二进制与两组 vendor 源码分别在其归档齐备时加入选择。完整 release 汇总全部计划发布的组合。汇总作业核对引用后发布本次归档和固定 manifest，最后更新发行入口。[当前 CI](../../.github/workflows/release.yml) · [目标生产者](../../scripts/target_catalog.py) · [索引合并](../../scripts/package_manifest.py)

## 6. 实施顺序与验收

1. **拆构建入口。** 先更新实现规范第 1、2.7 节中受影响的发行职责，再抽出 host、tools 和四个 target 步骤。将 iOS、鸿蒙和桌面的配方接到同一组入口，先用现有发行布局验证产物。[编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md)
2. **拆归档。** 接入独立打包命令，准备好一个组件即可单独归档。迁移共享工具、vendor 源码、目标 Cone 清单和 iOS 组件。同步调整许可归属、维护脚本说明和安装包内的手动安装示例。[现有组件布局](DESIGN.md) · [随包说明](../../scripts/distribution/README.md)
3. **切换消费方与发布。** 同步更新发行索引规范、独立仓库 `scoop-install`、官网的引导安装与镜像发布，以及本仓库的本地安装脚本。先用本地 schema 2 manifest 完成安装、追加目标和追加 GUI，再让正式 CI 发布新格式。[安装器分工](PACKAGING-DESIGN.md) · [本地安装入口](../../scripts/install_toolchain.py)
4. **清理旧脚本。** 新入口通过构建、打包和安装验收后，逐项核对 CI、本地安装、开发 sysroot、测试和维护文档中的调用与示例。将调用迁到新入口，删除职责已被接管且没有独立用途的脚本。本次由 `build_target.py` 接管 `prepare_ios_ui.py` 的真机与模拟器准备，由 `build_tools.py` 接管 `package_tooling.py` 的扩展打包。`build_scoop_ios.py`、`build_scoop_hmos.py` 和 `build_scoop_bundle.py` 三个转发脚本的调用改用 `build_external_command.py`。API 与 PGO 命令也统一由这个入口安装到开发 sysroot 的 libexec/scoop/commands。宿主打包仅安装本次选定并构建的命令。OpenSSL、Skia 等单项脚本供开发 sysroot 和迁出库维护使用。

| 验收场景 | 可观察结果 |
| --- | --- |
| 多宿主发行 | 日志中只有共享作业运行扩展的 npm／WASM 构建。各宿主安装同一 VSIX 并启动本机 LSP。归档列表中每个共享 ID 只出现一次 |
| 单独构建基础库，然后追加 UI | 基础构建只调用基础配方，可以链接并运行普通程序。追加 GUI 后可运行绘图样例。只改 UI 的 Scoop 源码时，使用既有 Skia 与基础库，runtime 构建次数保持为零 |
| 独立源码或二进制打包 | 在源码和工具均存在的条件下，从准备好的文件重打包，检查实际子进程记录及归档内容。源码包可单独取得，库包可直接链接，打包过程无需启动编译 |
| 目标组合 | musl 只生成基础组件。两个 iOS 目标各自链接现有 native-app 样例。不同宿主可使用同一鸿蒙组件链接样例。Windows 的 MSVC 和两个 MinGW 目标各以配套资源运行程序 |
| 安装、更新和失败重试 | 默认安装可以生成文档并从 LSP 跳到内置源码。追加 vendor 或另一个 target 时只下载缺少的归档。一个目标的制作失败时不发布缺件的完整索引，重试时复用已完成的组件 |

## 7. 本次验证结果

2026-12-02 先在 Apple Silicon 上完成构建、打包和安装，再用同一批共享归档验证 Linux 和 Windows。四个发行宿主都从归档运行了本机编译器、LSP 和带 Python 格式化脚本的 LLDB，并使用 Apple Silicon 生成的同一套鸿蒙库与 SDK 交叉链接 `libscoop_app.so`。

| 验证环境 | 实际使用的目标产物 |
| --- | --- |
| macOS arm64 | 运行原生程序和离屏绘图，核对 x86_64 Darwin 程序的 Mach-O 架构，分别链接 iOS 真机与模拟器的 `native-app`。另用四个归档安装基础工具链并运行程序，再单独增删 GUI vendor 源码 |
| Linux x86_64、Linux arm64 | 两种架构分别运行 GNU、静态 musl 和动态 musl 程序。GNU 目标还运行了离屏绘图，LSP 能跳到已安装的图形库源码 |
| Windows x86_64 | MSVC UCRT、MinGW MSVCRT 和 MinGW UCRT 各产出 27 个基础 `.slib`、19 个 GUI `.slib` 和四种 runtime。三个目标都从安装目录运行了普通程序和绘图样例，读回的白色像素通道值均为 255 |

通过官网的 PowerShell 引导安装后，同时添加 Windows 和鸿蒙的 GUI vendor 源码。移除 Windows 的选择时，安装器只删除 Windows 专用归档。移除鸿蒙的选择后，安装器才删除公共 Skia 源码。

完整索引覆盖 12 个目标和 39 个实际归档，其中 10 个是共享归档，包含一份 VSIX。汇总后核对了所有归档的文件大小与 SHA-256，并用此索引完成了官网镜像发布预演。
