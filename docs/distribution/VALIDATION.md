# 发行组件与跨宿主验收

## LLVM 23.1.8 与五个显式帧目标

[发行计划](LLVM23-ARMV7-WASI-PLAN.md)以 0.1.5 为基线。0.1.6 候选使用补丁版 LLVM 23.1.8。macOS ARM64 本地候选用 scoopup 0.7.0 默认安装，再逐项添加下表的目标。五项均通过离线文档、`scoop check`、release 构建、`scoop test --no-run` 和从 `.slib` 重链，重链产物与源码直链逐字节相同。各目标的开发 sysroot 独立运行 161 项 core 测试。

| 目标 | C SDK | 执行结果 |
| --- | --- | --- |
| armv7-unknown-linux-gnueabihf | Bootlin 2026.08-1，glibc 2.44 | QEMU ARM 动态 PIE、强制搬迁和 core 通过 |
| armv7-unknown-linux-musleabihf | Bootlin 2026.08-1，musl 1.2.6，64 位时间 | QEMU ARM 静态及动态 PIE、强制搬迁和静态 core 通过 |
| wasm32-wasip1 | wasi-sdk 35，P1 | Wasmtime 52.0.0 核心模块、core 和隔离测试通过 |
| wasm32-wasip2 | wasi-sdk 35，P2 | Wasmtime 52.0.0 命令组件 0.2.12、core 和隔离测试通过 |
| wasm32-wasip3 | wasi-sdk 35，P3 | Wasmtime 52.0.0 命令组件 0.3.2、core 和隔离测试通过 |

两套 ARM SDK 均由外部提供。glibc 动态 PIE 的最高符号版本为 GLIBC_2.38。使用 Ubuntu 23.10 的 glibc 2.38 和从源码构建的 musl 1.2.0 加载器分别复跑动态应用及各 161 项 core，事件记录完整且无失败。静态 musl 不依赖目标机的动态加载器。三套 WASI C 资源随相应目标安装。wasm-tools 1.264.0 校验核心模块及组件，P3 使用 `-f cm-threading`。驱动对 P3 运行器传入 `-S p3 -W component-model-threading`。跨 Cone 命令在输出就绪标记后等待输入，恢复时触发搬迁、读取保留的引用并捕获异常。P3 实测挂起前后的线性栈指针、TLS 基址和线程局部变量均保持一致。测试另检查退出码 7、测试事件及独立进程。

### 安装与链接矩阵

[首轮发行作业](https://github.com/scoop-lang/scoop/actions/runs/50962965660)用 Linux x86-64 生产的同五份目标包逐项安装，四个宿主均通过离线文档、检查、构建、独立重链、调试信息分离和测试链接。ARMv7 均外接上表 SDK，WASI 直接使用已安装资源。下表列出每个作业通过的步骤。只有 Linux x86-64 作业执行了交叉产物，每个目标各通过 161 项 core，三种 WASI 另各通过两项进程隔离测试。

| 宿主 | ARMv7 GNU | ARMv7 musl | WASI P1 | WASI P2 | WASI P3 |
| --- | --- | --- | --- | --- | --- |
| [Linux x86-64](https://github.com/scoop-lang/scoop/actions/runs/50962965660/job/157368088594) | 安装、链接、执行 | 安装、链接、执行 | 安装、链接、执行 | 安装、链接、执行 | 安装、链接、执行 |
| [Linux ARM64](https://github.com/scoop-lang/scoop/actions/runs/50962965660/job/157368088629) | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 |
| [macOS ARM64](https://github.com/scoop-lang/scoop/actions/runs/50962965660/job/157368088647) | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 |
| [Windows x86-64](https://github.com/scoop-lang/scoop/actions/runs/50962965660/job/157368088572) | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 | 安装、链接 |

首轮 Windows 和 macOS 在后续桌面调试环节失败。[候选 9991a1c26](https://github.com/scoop-lang/scoop/actions/runs/50977219234) 的四宿主产物按发布规则合成一份 schema 3 清单，4 份宿主包、18 份目标包的长度和 SHA-256 均相符。四组 targets.list、toolchain.toml 和清单的目标顺序与默认项一致。

### 后端与调试

在 macOS ARM64 上对照 LLVM 23.1.8 原版与补丁版，复现并消除了 Windows 返回 PC、异常入口复制、byval 地址、dSYM TLS 偏移和 LLD 只读段问题。上游 LLDB 不能按 `inspectValues` 定位函数，DAP 缺少全局变量。安装包使用配套 LLDB，通过[编辑器的验收程序](https://github.com/scoop-lang/scoop-vscode-extension/tree/6aa3d385b3274528c2ab59109648fdbea50177de/test/debugger)检查源码名、链接名、断点、TLS 和搬迁前后的变量。Rosetta x86_64 在 O0 的首个断点丢失了 byval 参数。全局禁用 FastISel 可以恢复它，却使 Windows 闭包中的两次加法合并，导致中间变量不可见。修复 FastISel 及其切换到 SelectionDAG 时的栈槽定位后，沿用目标默认的指令选择，两种架构均通过 DAP。两者的 debug 异常程序、PGO 训练和反馈优化程序都输出 `256`。

Windows 的 Win64 间接枚举参数在 GC 调用处出现 PDB 位置空档。O0 使用完整的被调方根槽后，用发行版 LLDB 在 GC 前后两行均能定位该枚举和接口参数。第二轮 Windows DAP 暴露了调用者的过期引用。[支持仓修复](https://github.com/scoop-lang/scoop-support/pull/4)改为从同一范围起点计算各空档，已用实际 PDB 验证调用期间的失效和回填后的恢复。闭包中间变量在下一行也可定位。

[macOS 云端运行器](https://github.com/scoop-lang/scoop/actions/runs/50977219234/job/157395536451)上系统 LLDB 启动独立 Rosetta C 程序也超时。云端通过 ARM64 DAP、两种架构的离线 LLDB、dSYM 与 Mach-O TLS 描述符地址核对、程序执行与 PGO。Rosetta x86_64 的进程调试另在本机验证。

Linux ARM64 上用有、无展开信息的函数分别查询同一 ELF 索引，原版 libunwind 对未命中的地址继续扫描整段，补丁版在索引处结束。原版的 Windows MSVC 交叉配置直接拒绝 libunwind，静态 SEH 补丁版通过 clang-cl 配置并保留 `/MD` 和展开表。AArch64 的 Linux 和 OHOS 对象用上游 TLS 选项验证重定位。用 0.1.5 生成的 `.slib` 在原工具链重链成功，0.1.6 以 E2404 拒绝 LLVM 22 的后端标识。

在 Debian ARM64 容器内用[支持仓候选归档](https://github.com/scoop-lang/scoop-support/actions/runs/50868101211/job/157051866481)构建编译器。GNU 动态和 musl 静态程序均通过 161 项 core、完整调试信息下的断点和移动 GC 检查。LLD 链接后，LLDB DAP 在两个程序中均读到 `threadCounter = 12`。另验 GNU 动态、musl 静态和动态三种异常展开。GCC 14 在 `-O2` 下将测试用的模拟栈帧内联到外部回调，导致帧地址越界。保留独立调用帧后原用例通过。

macOS ARM64 使用组合补丁重跑 Rust 工作区，6,745 项通过，4 项忽略。临时 LLVM 开启 zlib 而发行版 llvm-profdata 关闭 zlib 时，10 项 PGO 无法合并。按发行配置统一关闭后，用 release 命令和配套开发 sysroot 在新缓存目录完整运行 CLI fixture，4,305 项通过，31 项不适用，共 4,573 个变体。调试器和 WASI 诊断调整后全量复跑结果一致。

### 与 0.1.5 的本机对照

macOS ARM64 上用公开的 0.1.5 和本地 0.1.6 候选交替构建 [release 基准](../../tests/benchmarks/README.md)。每项预热一次，随后三次使用独立的空缓存与输出目录。程序再预热两次，用 `compare.py` 交替运行 11 轮。下表列中位数，运行时间包含进程启动。同期有其他测试运行，毫秒级差异只作为本次样本记录。

| 程序 | 两版输出 | 0.1.5 构建 | 候选构建 | 0.1.5 运行 | 候选运行 |
| --- | --- | --- | --- | --- | --- |
| aggregate | 2000000 | 932 ms | 924 ms | 5.33 ms | 5.14 ms |
| arrays | 393216 | 972 ms | 962 ms | 4.97 ms | 5.23 ms |
| allocation | 1599960000 | 933 ms | 949 ms | 3.95 ms | 4.01 ms |

## 2026-12-10 共享目标候选

本次按[跨宿主设计](SHARED-TARGETS.md)构建三份宿主工具链、十个目标和一份 tooling。候选沿用工作区版本号 `0.1.0-alpha.1`，通过本地 HTTP 服务分发工具链，安装在独立目录。已发布版本及 `latest` 保持原样。官网生成器重放既有三宿主清单后，归档地址、大小和摘要与原发布索引相同。

按正式发布规则合并清单时，检查了全部十四份归档。官网生成的十个目标 URL 都在 `<版本>/targets/` 下，三种宿主各自的默认目标排在首位。每个文件的 SHA-256 与索引相符。四宿主、十二目标方案通过清单测试，本轮未实际生产 Linux ARM64 包，也未触发 GitHub 的标签发布。

### 安装与按需下载

在 macOS ARM64、Linux x86_64 GNU 和 Windows x64 上分别用本地构建的 `scoop-install 0.5.0` 安装候选版本。三台宿主各自完成十个目标的安装与移除。对比 HTTP 请求记录，三台机器的目标归档路径集合完全一致。每台初装只请求版本清单、宿主工具链和默认目标，整个过程每份目标归档只下载一次。

逐项检查 `target list --installed`、项目指定目标、重复添加、iOS 组合安装后分开移除、自动生成与显式重建离线文档。清单外的目标在发起下载前即被拒绝。安装器 CLI 测试另验证了升级时一次列出新版本缺少的全部已选目标，失败后保留原默认版本和组件选择。

### 构建与运行范围

| 目标 | macOS ARM64 宿主 | Linux x86_64 GNU 宿主 | Windows x64 宿主 |
| --- | --- | --- | --- |
| macOS ARM64、x86_64 | 运行通过，x86_64 用 Rosetta | 未验证链接 | 未验证链接 |
| iOS ARM64 真机、模拟器 | 两份 Mach-O 的架构、平台和最低版本通过 | 未验证链接 | 未验证链接 |
| 鸿蒙 ARM64 | 共享库链接通过 | 共享库链接通过 | 共享库链接通过 |
| Linux x86_64 GNU、musl | 需要目标 glibc 开发头、musl 驱动 | GNU、静态 musl、动态 musl 运行通过 | 未验证链接 |
| Windows MSVC UCRT | 需要配置 MSVC 和 Windows SDK | 未验证链接 | 运行通过 |
| Windows MinGW MSVCRT、UCRT | 两份交叉产物在 Windows 运行通过 | 两份交叉产物在 Windows 运行通过 | 两种 CRT 均运行通过 |

- 在 macOS 生成含两个 triple 的 `Cone.lock`，Linux 在独立包缓存中复用原文件。两台机器分别做 `fetch --locked`、`build --frozen`。每台只取一次 `scoop.regex` 源码及每个 CRT 各一份 PCRE2 归档。C FFI 调用 Windows API，检查 PE32+ x64、CRT 导入和实际运行输出。按 CRT 分组，两个宿主的 EXE 字节一致。先用已发布的 MinGW 目标包和公开 registry 验证，再换用本轮构建的目标包与 `scoop.regex 0.1.0` 的本地镜像复验。两轮各有四份交叉产物在 Windows 运行通过。Windows 本机构建的两种 CRT 版本也通过了 `scoop.regex` 运行测试。
- 鸿蒙检查 ELF 架构、唯一入口、动态依赖和 RUNPATH。未执行移动设备部署。Mac 上缺目标系统库、glibc 开发头、musl 驱动和 `msvc.toml` 均有对应诊断，尝试直接运行 Windows 程序时报出实际宿主和目标。
- 在 macOS 仅组装 Linux GNU 目标的局部清单，用真实安装器安装并查询 API。直接使用构建目录、使用已解压目标归档两条路径均能组包，libunwind 和 profiling 许可一致。恢复十目标计划时复用了原宿主编译器。

## 2026-12 组件拆分（schema 3）

- macOS ARM64 实际构建宿主、目标与 tooling 三个归档，用 0.4.0 候选安装器从本地清单安装。默认只取得宿主和目标，独立增删 tooling 后可继续查询四库 API。解包后的驱动离线编译并运行含 C FFI 的 Cone，示例命令、LSP 和 LLDB/Python 均可用。
- ARM64 macOS 目标包含四个普通系统库、四种 runtime，以及配套的训练库、映射、Release/full 库和 profiling runtime。清单合并和官网 R2 索引生成均通过本地验收。
- Apple Silicon 宿主使用同一套命令消费全部五个目标包。ARM64 macOS 程序已运行，x86_64 macOS 通过架构检查，iOS 真机和模拟器的 native-app 均链接成功。鸿蒙产物的入口导出、动态依赖和 RUNPATH 均符合约定。安装器通过 `component add ios` 和 `target add` 追加目标后能查询对应 API，移除模拟器目标会保留真机目标。再次执行同一发行构建复用了全部七份归档。
- 同一驱动在 macOS 上分别使用两份 MinGW SDK 交叉链接调用 Windows API 的程序。PE 导入表分别选择 MSVCRT 和 UCRT。三种 Windows 目标的原生编译、运行和 CRT 检查已加入发行验收。

## 之前的发行验收（schema 2）

日期：2026-11-09。对应[设计](DESIGN.md)。

本轮归档版本为 `0.0.0-distcleanup.20261109`，编译器构建基线为 `9b2631cb45d0c9b765a4459af8778addaab8faa9`，LLVM／LLDB 为 22.1.8。收尾时按用户要求将最新 `origin/main` 合入工作分支；该次合并不触发重打包，归档继续对应上述 revision。

## 组成与实际使用

- 每个宿主只生成一个 bin，包含 Scoop、外部命令、LLVM／LLDB、Python 和实际动态依赖；不再生成独立的 LLVM 宿主包。LLVM SDK include、CMake exports、llvm-config 和 llc 不在 bin 中。
- base／GUI 归档不含第三方开发头、executable、DLL 或完整 target toolchain。保留预编译 `.slib`、链接输入、四种 runtime 的对象与索引及许可证；Linux GUI 的必要共享库继续提供。
- Windows 的公共 MinGW／libc++ 头随 bin 提供；MSVCRT 与 UCRT 各有一个 native 包，包含配置头、目标链接库、启动对象和 compiler-rt，没有完整 Clang、Python 或其他架构资源。Microsoft SDK／MSVC 继续使用系统开发环境。
- 归档入口按 `--jobs` 并行压缩独立组件，全部成功后才写本次 `packages-<host>.list`。发布流程和官网索引只选择新组件集合。

## 覆盖范围

| 平台 | 环境与目标 | 实际验证 |
| --- | --- | --- |
| macOS | macOS 27.2／AArch64；AArch64 与通过 Rosetta 运行的 x86_64 目标 | 中文及空格路径、五个命令及两个外部命令、base 编译／运行／测试、GUI raster 与 AppKit 隐藏窗口生命周期、C/C++、复制安装目录、两阶段 API 文档、dSYM／DAP／String formatter、正常异常展开和源码栈诊断 |
| Linux | Ubuntu 26.04.1／x86_64，glibc 2.43；GNU 与 musl | 同样的安装路径、命令、base 和目录复制检查；GNU C/C++、musl C；GNU Skia raster 及 Xvfb／D-Bus 下的 GTK 窗口生命周期；两阶段 API 文档、GNU `.debug`／DAP／formatter；GNU 与 musl 的异常展开和源码栈诊断 |
| Windows | Windows 11 Pro 10.0.26300／x64；MSVC UCRT、MinGW MSVCRT、MinGW UCRT | 最终包组件及硬链接解包、宿主命令与 LLDB／Python、三 CRT 的 base 编译／运行／测试／异常展开、base-only API 文档、MSVC Skia raster；候选安装的 native 与调试覆盖见下文 |

实际 loader 输出确认 macOS 与 Linux 的 scoopc 使用安装目录内的 LLVM 动态库。LLDB 的 Python 路径也来自各自安装根，ssl、sqlite3 和 lldb 模块可导入。

Windows 拆分布局已在真实编译中检查：宿主 executable 与 `--sysroot` 分居两个目录；公共头更新使两个 MinGW 目标更新，单一目标配置头更新只影响该 CRT；输入不变时，最终程序与 native 工具探测记录复用。测试修改后恢复原输入，临时 SDK 与缓存已清理。

macOS／Linux 的 post-install 分别在仅安装 base、以及追加 GUI 后运行默认目标；Windows 最终包完成 base-only 文档生成。检查文档入口及库产物复用。实际 DAP 断点与 formatter 使用各宿主的默认目标，其中 Windows 使用候选安装；各目标的编译运行、native 链接及源码栈诊断另行覆盖。

Windows 窗口示例成功链接，但在当前 SSH 会话中创建应用返回 Win32 错误 5（ERROR_ACCESS_DENIED）。按本轮收尾要求停止调查，窗口生命周期没有记为通过。Windows 最终包的两个 MinGW GUI consumer、GUI 文档叠加、整目录复制及 DAP 复验未继续执行；此前候选安装已通过的三 CRT 原生专测、MSVC PDB／DAP／formatter 和三 CRT 栈诊断结果保留。本记录区分候选安装验证与最终归档验证，不将未执行项列为通过。

普通验收使用 release；调试使用显式 full 或 line-tables。必要的 Windows PDB 等既有编译器正确性 fixture 保留自身模式。未为本次包布局验收开启 GC stress。Linux musl C++ 不是已支持能力，对应 fixture 按目标声明跳过。Linux 当前维护 LLVM 未启用 zlib，LLDB 对部分系统库的压缩 DWARF 给出提示；Scoop 自身的源码断点、独立调试文件和 formatter 已通过。

## 自动检查与问题闭合

相关 Python 打包、依赖收集、组件筛选、post-install 和 fixture runner 检查均通过；Rust 已完成格式化、workspace／all-targets Clippy、47 项协议测试及定向 native 更新记录测试。官网仓库的安装与组件索引测试共 20 项通过，后续文案修改又复验安装测试；Windows 指定目标的文档命令已统一为脚本实际接受的 `--target`。

实际消费中修复了 Darwin 依赖重写时已有相对 rpath 的保留、Windows 显式 libc++ 头目录下的多余编译参数，以及 fixture 辅助 C／C++／DLL 工具仍依赖旧 target/bin、GCC runtime 和 target unwind 头的假设。候选安装中，三种 Windows CRT 的六项专测均通过，覆盖原生静态／DLL 数据、重叠导入库、PDB、资源文件、子系统选择和 Unicode 参数。手动安装说明中残留的独立 LLVM 解包命令也已移除。源码选择补充过滤 Finder 元数据；macOS 与 Linux 的源码文件和许可证内容一致，前者直接复用后者的公共 sources 归档。

## 体积

与 `/Volumes/N/homes/chenxu/scoop-dist/2026-11-08` 比较相同宿主和目标组合，不计两边的 sources／llvm-sources：macOS 只计 AArch64，Linux 只计 GNU，Windows 计三个 CRT，且新 Windows 组合包含两个 native 包。单位为 MiB（1,048,576 字节）；文件数据量按 tar 中实际保存的普通文件计，不重复计算硬链接别名。

| 组合 | 参考包压缩合计 | 新包压缩合计 | 参考文件数据量 | 新文件数据量 |
| --- | ---: | ---: | ---: | ---: |
| macOS AArch64 | 504.03 | 510.59 | 962.75 | 886.18 |
| Linux GNU | 547.29 | 547.22 | 1,172.46 | 1,074.78 |
| Windows 三 CRT | 1,715.99 | 1,488.89 | 3,945.03 | 2,485.12 |

Windows 三 CRT 组合的压缩量减少 13.2%，文件数据量减少 37.0%。Windows bin 中的 314 个硬链接别名共享约 557.7 MiB 的内容；两种 MinGW 目标各自的 native 资源约 62.9／62.3 MiB，公共头文件约 103.4 MiB 只随 bin 提供一次。

参考包来自不同 revision，重新生成的 `.slib` 大小也有变化：相同目标的 GUI `.slib` 在 macOS 与 Linux 分别增加 21.09／21.14 MiB。因此总压缩差异不能全部归因于包布局；macOS 的压缩合计略有增加，文件数据量则下降约 8%。本轮验证的是必要文件归属和真实消费；没有通过裁掉已支持功能或改变 `.slib` 格式追求压缩比例。

原始日志、逐包统计和归档保留在仓库外的本轮工作目录。仓库只保留本记录和设计，不提交解包目录或原始报告。
