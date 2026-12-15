# 50 个 Cone 的 registry 迁移清单

当前工具链随目标交付 `scoop.core` 和 `scoop.test`。在下表首批之前，先从 scoop-base-cones 发布 `scoop.std` 0.1.0，再发布 `scoop.platform` 0.1.1。platform 对 std 的依赖必须指向 registry。切换站点前，按依赖顺序重新打包所有把这两个库标为 sysroot 的依赖方，并重建相应索引。PM 会校验索引中的每个版本，旧条目仍在时仅追加新版本也会失败。下表保留首轮迁移时各库的分批记录。

这份清单用于[发布组件重构](DESIGN.md#2026-12-发布组件与标准库迁移)的迁库阶段。迁移前的单仓库有 54 个顶层 Cone，坐标均为 `scoop:<目录名>:0.1.0`。`scoop.core`、`scoop.std`、`scoop.platform`、`scoop.test` 随各 target 交付，余下 50 个各自发版。表中的目标是首发拟承诺的范围，依据当前目标构建计划推导，实际发布须具备该 triple 的输入和验收结果。[当前系统 Cone](../../sysroot/src) · [目标选择与依赖筛选](../../scripts/prepare_sysroot.py) · [移动目标系统库集合](../../scripts/release.toml)

基础仓库已接收 30 个 Cone，UI 仓库已接收 20 个。库源码、测试、示例、对应 vendor 及生成器已迁出 Scoop。当前作为源码工作区可运行 `scoop pm package --workspace --list --offline`，正式的逐目标静态库归档仍按下列批次发布。[基础库仓库](https://github.com/scoop-lang/scoop-base-cones) · [UI 仓库](https://github.com/scoop-lang/scoop-ui)

## 支持的目标

| 平台 | 写入 `supported-targets` 的 canonical triple | 每个 triple 迁移的 Cone 数 |
| --- | --- | ---: |
| macOS | `aarch64-apple-darwin`、`x86_64-apple-darwin` | 47 |
| iOS | `aarch64-apple-ios`、`aarch64-apple-ios-sim` | 41 |
| Linux GNU | `aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu` | 47 |
| Linux musl | `aarch64-unknown-linux-musl`、`x86_64-unknown-linux-musl` | 26 |
| Windows | `x86_64-pc-windows-msvc-ucrt`、`x86_64-w64-windows-llvm-mingw-msvcrt`、`x86_64-w64-windows-llvm-mingw-ucrt` | 46 |
| 鸿蒙 | `aarch64-unknown-linux-ohos` | 40 |

清单用分组缩短每行。**全目标**为上表 12 个，**图形**为 macOS、iOS、Linux GNU、Windows、鸿蒙共 10 个，**桌面**为 macOS、Linux GNU、Windows 共 7 个，**类 Unix** 为 macOS、iOS、Linux GNU、Linux musl、鸿蒙共 9 个，**Linux** 为 GNU 和 musl 共 4 个。macOS、iOS、Windows 单列时取上表相应行。写清单时展开为完整 triple 数组，真机与模拟器、GNU 与 musl、三个 Windows ABI 各自声明。个别发行如暂缺某个目标的产物，应先缩小该库版本的支持范围，并重算使用它的上层库在该目标的闭包，再发布版本。[canonical 目标目录](../../compiler/target-data/targets.toml)

## 原生静态库归属

| 提供 Cone | 每个适用 triple 的归档成员 | 目标 | 谁使用 |
| --- | --- | --- | --- |
| `scoop.regex` | `libpcre2-8.a` | 全目标 | 正则、Markdown 及其上层。 |
| `scoop.crypto` | `libcrypto.a` | 全目标 | crypto、TLS、HTTP 等，TLS 通过依赖取得同一份 OpenSSL crypto。 |
| `scoop.graphics` | `libscoop_skia.a` | 图形 | graphics、graphics.svg、graphics.text，以及 surface、UI 等传递消费者。 |
| `scoop.compression` | `libzstd.a`、`libz-ng.a`、`libbrotlienc.a`、`libbrotlidec.a`、`libbrotlicommon.a` | 全目标 | 压缩库拥有全部五份。HTTP 使用其中的 zlib-ng。 |
| `scoop.tls` | `libssl.a` | 全目标 | TLS 和上层网络库。和 `scoop.crypto` 使用同一套 OpenSSL 上游版本、配置、目标与 CRT 构建。 |

现有八个 Cone 声明了逻辑静态库，迁移后由表中五个 Cone 提供归档，其余三个消费它们的绑定。五个提供方合计九种文件名。按首发矩阵，每个 Cone 发一份共享源码归档，另有 `4 × 12 + 10 = 58` 份目标归档，压缩库每个目标的五份 `.a` 装在同一归档。相应的第三方许可证及声明随提供方分发。上游构建脚本可复用，CI 先为实际目标 SDK／ABI 产出静态对象，Windows MSVC 的上游静态 `.lib` 按现有配方交付为对应 `.a`，检查实际目标和 CRT。系统 DLL 的导入库仍由目标 SDK 提供。[压缩配方](../../scripts/compression_backends.py) · [当前目标产物路径](../../scripts/package_libraries.py)

**随包静态库的声明。** 提供方在 `[[native.libraries]]` 写逻辑名、`kind = "static"` 和 `[native.libraries.files]`。每个有效 triple 映射到该 Cone 的包内路径，如 `native/<triple>/libpcre2-8.a`。若有 `when`，须覆盖其与版本支持集合的交集。消费者保留所需逻辑库名，由生产依赖引入绑定。`scoop.graphics.svg` 和 `scoop.graphics.text` 复用 `scoop.graphics` 的 Skia。`scoop.http` 现已声明逻辑 `z-ng`，其生产依赖 `scoop.compression` 为当前目标提供归档。这样 HTTP 和压缩库同图时只有一个 `z-ng` 提供方，代价是单用 HTTP 也要获取该目标完整的 compression 归档。验收时同时检查链接输入和两库的行为。[按 triple 声明与归档示例](../package-manager/REGISTRY-V1.md#34-按-triple-发布静态库) · [HTTP 现有清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/Cone.toml)

例如，按此方案发布 `scoop:scoop.regex:0.1.0` 后，`packages/scoop/scoop.regex.json` 指向所有目标共用的 `archives/scoop/scoop.regex/0.1.0.tar.zst`。iOS 模拟器的 `native-archives` 项指向 `archives/scoop/scoop.regex/0.1.0/aarch64-apple-ios-sim.tar.zst`，里面只装这一目标的 `libpcre2-8.a`。

**原生归档的生产。** 复用现有构建作业。Apple Silicon 宿主产出两种 macOS、iOS 真机／模拟器及鸿蒙 NDK 对应的归档。Linux 两个架构的作业各自生产本架构的 GNU 和 musl 归档，Windows 作业为 MSVC UCRT、MinGW MSVCRT、MinGW UCRT 分别构建。每个提供方按上表收集其支持目标的成品和生成头文件，使用同一套上游配置生成头与库。例如 Skia 的发布作业只收集合计十个图形目标。Apple 归档还须满足目标最低部署版本。[现有生产矩阵](../../.github/workflows/release.yml) · [原生配方入口](../../scripts/build_target.py)

**源码和系统库。** 普通 Scoop 库与随源码编译的 C／C++／Objective-C 胶水直接发布其编译输入。`scoop.audio` 的 miniaudio 头和 `scoop.asyncio` 的 Linux liburing 源码归各自共享源码包。构建 Linux musl 的 liburing 还需要目标 Linux UAPI 开发头；使用发行环境配置的 musl C 编译器，见[安装说明](../../scripts/distribution/README.md)。Apple frameworks、Windows 系统库、鸿蒙 NDK 库沿用目标 SDK。Linux GNU 的 GTK4、libadwaita、libdbusmenu 等动态库与开发头由目标系统或交叉 SDK 提供，须列明开发包及运行要求，并让使用这些头的编译配方接收目标的 include 和链接目录。可复用现有目标 `pkg-config` 配方，交叉编译须指向目标 SDK。第三方静态库的 `files` 一旦声明，链接使用该精确文件。[GTK 开发输入](../../scripts/prepare_gtk.py) · [tray 开发输入](../../scripts/prepare_tray.py)

nghttp2 用于维护者重新生成 HPACK Huffman 表，以及给 HTTP/2 互操作 fixture 提供独立 C 对端。`scoop.url` 用 Scoop 实现 URI 解析与相对引用合并，点段处理沿用了 uriparser 的部分规则。HTTP 和 URL 的共享源码归档分别携带采用的 MIT 和 BSD-3-Clause 许可。两者的逐目标归档清单均无需 `libnghttp2.a` 或 `liburiparser.a`。[HPACK 生成器](https://github.com/scoop-lang/scoop-base-cones/blob/main/scripts/generate_http_tables.py) · [互操作对端](../../tests/fixtures/libraries/http2-consumer/consumer/Cone.toml) · [URL 实现](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.url/src/resolve.scoop)

## 逐库生产依赖与批次

同一批可并行发布。每行给出直接生产依赖，省略四个系统 Cone，短名均省略 `scoop:scoop.` 前缀。最后一列列出本行整个生产闭包里的静态库提供方，上表给出具体文件。破折号表示该列为空。`scoop.window → scoop.text.backend` 仅在 Linux GNU 生效。依赖图取各目标有效生产边的并集，并计入上述 HTTP 调整。

| 批次 | Cone（链接到现有清单） | 支持目标 | 直接生产依赖 | 随包静态库提供方（含传递） |
| --- | --- | --- | --- | --- |
| W1 | [scoop.audio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/Cone.toml) | 桌面 | — | — |
| W1 | [scoop.cli](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.cli/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.concurrent](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.concurrent/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.json](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.json/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.log](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.log/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.math](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.math/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.os.ios](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.ios/Cone.toml) | iOS | — | — |
| W1 | [scoop.os.linux](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.linux/Cone.toml) | Linux | — | — |
| W1 | [scoop.os.macos](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.macos/Cone.toml) | macOS | — | — |
| W1 | [scoop.os.nix](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.nix/Cone.toml) | 类 Unix | — | — |
| W1 | [scoop.os.windows](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.windows/Cone.toml) | Windows | — | — |
| W1 | [scoop.regex](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.regex/Cone.toml) | 全目标 | — | 自带 `regex` |
| W1 | [scoop.terminal](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/Cone.toml) | 全目标 | — | — |
| W1 | [scoop.text.backend](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.text.backend/Cone.toml) | 全目标 | — | — |
| W2 | [scoop.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/Cone.toml) | 全目标 | `concurrent` | — |
| W2 | [scoop.charset](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/Cone.toml) | 全目标 | `text.backend` | — |
| W2 | [scoop.crypto](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.crypto/Cone.toml) | 全目标 | `json` | 自带 `crypto` |
| W2 | [scoop.graphics](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/Cone.toml) | 图形 | `math` | 自带 `graphics` |
| W2 | [scoop.idna](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.idna/Cone.toml) | 全目标 | `text.backend` | — |
| W2 | [scoop.log.console](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.log.console/Cone.toml) | 全目标 | `log` | — |
| W2 | [scoop.window](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/Cone.toml) | 图形 | `text.backend`（仅 GNU） | — |
| W3 | [scoop.compression](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.compression/Cone.toml) | 全目标 | `asyncio` | 自带 `compression` |
| W3 | [scoop.desktop](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.desktop/Cone.toml) | 桌面 | `window` | — |
| W3 | [scoop.graphics.svg](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics.svg/Cone.toml) | 图形 | `graphics` | `graphics` |
| W3 | [scoop.graphics.text](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics.text/Cone.toml) | 图形 | `graphics` | `graphics` |
| W3 | [scoop.readline](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.readline/Cone.toml) | 全目标 | `charset`、`terminal` | — |
| W3 | [scoop.surface](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.surface/Cone.toml) | 图形 | `graphics`、`math`、`window` | `graphics` |
| W3 | [scoop.terminal.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal.asyncio/Cone.toml) | 全目标 | `asyncio`、`terminal` | — |
| W3 | [scoop.tls](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/Cone.toml) | 全目标 | `crypto` | 自带 `tls`，另用 `crypto` |
| W3 | [scoop.tray](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.tray/Cone.toml) | 桌面 | `window` | — |
| W3 | [scoop.url](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.url/Cone.toml) | 全目标 | `idna` | — |
| W3 | [scoop.window.asyncio](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window.asyncio/Cone.toml) | 图形 | `asyncio`、`window` | — |
| W4 | [scoop.http](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/Cone.toml) | 全目标 | `charset`、`compression`、`crypto`、`idna`、`url` | `compression`、`crypto` |
| W4 | [scoop.icons.lucide](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.icons.lucide/Cone.toml) | 图形 | `graphics.svg` | `graphics` |
| W4 | [scoop.markdown](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/Cone.toml) | 全目标 | `charset`、`regex`、`url` | `regex` |
| W4 | [scoop.tls.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls.asyncio/Cone.toml) | 全目标 | `asyncio`、`crypto`、`tls` | `crypto`、`tls` |
| W4 | [scoop.ui](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/Cone.toml) | 图形 | `charset`、`graphics`、`graphics.text`、`math`、`surface`、`window` | `graphics` |
| W5 | [scoop.http.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.asyncio/Cone.toml) | 全目标 | `asyncio`、`compression`、`concurrent`、`http` | `compression`、`crypto` |
| W5 | [scoop.ui.style](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style/Cone.toml) | 图形 | `graphics`、`graphics.text`、`math`、`surface`、`ui` | `graphics` |
| W6 | [scoop.http.client](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/Cone.toml) | 全目标 | `asyncio`、`charset`、`compression`、`concurrent`、`crypto`、`http`、`http.asyncio`、`json`、`tls`、`tls.asyncio`、`url` | `compression`、`crypto`、`tls` |
| W6 | [scoop.http.server](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/Cone.toml) | 全目标 | `asyncio`、`charset`、`compression`、`concurrent`、`http`、`http.asyncio`、`json`、`tls`、`tls.asyncio`、`url` | `compression`、`crypto`、`tls` |
| W6 | [scoop.ui.component](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/Cone.toml) | 图形 | `charset`、`graphics`、`graphics.svg`、`graphics.text`、`icons.lucide`、`math`、`surface`、`ui`、`ui.style`、`window` | `graphics` |
| W6 | [scoop.ui.style.fluent](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style.fluent/Cone.toml) | 图形 | `graphics`、`graphics.text`、`surface`、`ui.style` | `graphics` |
| W6 | [scoop.ui.style.liquidglass](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style.liquidglass/Cone.toml) | 图形 | `graphics`、`graphics.text`、`surface`、`ui.style` | `graphics` |
| W6 | [scoop.ui.style.macos](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style.macos/Cone.toml) | 图形 | `graphics`、`graphics.text`、`surface`、`ui.style` | `graphics` |
| W6 | [scoop.ui.style.material](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style.material/Cone.toml) | 图形 | `graphics`、`graphics.text`、`surface`、`ui.style` | `graphics` |
| W6 | [scoop.ui.style.shadcn](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.style.shadcn/Cone.toml) | 图形 | `graphics`、`graphics.text`、`surface`、`ui.style` | `graphics` |
| W7 | [scoop.ui.component.desktop](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component.desktop/Cone.toml) | 桌面 | `desktop`、`graphics`、`graphics.svg`、`ui`、`ui.component`、`window` | `graphics` |
| W7 | [scoop.ui.component.tray](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component.tray/Cone.toml) | 桌面 | `tray`、`ui`、`ui.component`、`window` | `graphics` |
| W7 | [scoop.ui.markdown](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.markdown/Cone.toml) | 桌面 | `graphics`、`graphics.text`、`json`、`markdown`、`math`、`regex`、`surface`、`ui`、`ui.component`、`ui.style`、`url`、`window` | `graphics`、`regex` |

## 发布前补齐的输入

1. **包内路径。** 源码拆分前，对 50 份清单运行 `scoop pm package --list --offline`，28 份直接通过。为发布配置提供默认 registry 后，46 份可以列出文件。迁移时已给剩余四份补上 `[[publish.files]]` 映射以处理越出 Cone 根的输入。`scoop.asyncio` 映射 liburing 的源文件与 include 树，`scoop.audio` 映射 miniaudio，`scoop.http` 映射 publicsuffix 数据／头，`scoop.surface` 映射 `scoop.window/native/hmos` 中使用的头。保留源文件的相对 include 关系，用解包后的文件实际编译。[打包文件规则](../package-manager/REGISTRY-V1.md#33-文件与-native-输入)
2. **第三方头文件。** 现有 50 份清单中有 14 份使用 `native.include` 的 `sysroot` 路径，分别为 asyncio、compression、crypto、desktop、graphics、graphics.svg、graphics.text、http、regex、surface、tls、tray、window、window.asyncio。迁移时逐项判断头由谁交付。OpenSSL、PCRE2、压缩库和 Skia 等编译头进入实际使用它们的 Cone 共享源码包。目标相关的配置头按目录区分，以 `native.include` 的 `when` 选择。每个编译 Skia 胶水的 Cone 都应能找到自己的头。系统 SDK 头和 Scoop 公共 runtime 头用发布设计给出的路径。`package --list` 仍会接受旧 sysroot 相对头路径，实际闭环要用只有四库的候选安装来编译。
3. **辅助测试包。** 50 份顶层清单共引用 11 个 `scoop.tests` 组的 path 测试依赖。发布时展开为带正式 registry URL 与版本要求的测试依赖。可在 W1 前准备 `asyncio-native`、`crypto-certificates`、`graphics-native`、`readline-native`、`registry-native`、`text-fonts`、`tray-native`、`window-native`。W2 后再准备 `desktop-native`（需 window）、`surface-native`（需 graphics、window、window-native）和 `tls-system-native`（需 asyncio、crypto、crypto-certificates）。`window-native` 和 `surface-native` 的源码只覆盖 macOS、GNU/Linux 和 Windows，五个父库用平台条件引入相应的测试依赖。这 11 个按自己的生产依赖发版，另行统计。库的发布索引只含生产依赖。HTTP 和 compression 的字节范围组合测试位于 HTTP 的测试目录，W4 可同时消费两个已发布的库。
4. **输入齐备后一次发布。** 当前 50 份顶层清单都需要补 `supported-targets`，五个提供方要补齐对应 `files` 及实际字节。CI 先收集提供方本版本所有目标的成品，再在相应目标工具链执行 `scoop pm package --check --target <triple>` 并链接使用其符号的应用。`--target` 选择检查目标，一次完整打包仍生成该版本全部目标归档。用同一组候选文件执行 `scoop pm registry add --root <目录> <源码归档>` 和 `scoop pm registry check --root <目录> --against <上一版目录>`。正式打包时把正式 registry URL 写入清单和索引，再用这组归档完成验收。先部署共享及目标归档，再更新单包索引，最后刷新浏览页。手动上传 R2 时按同样对象路径和顺序，保留已有版本和其他包索引。新增目标或更换任一已发布归档均发布新版本。[registry 管理和 R2 更新顺序](../package-manager/REGISTRY-V1.md#5-向-r2-发布版本)

## 每批验收

每批先验证本批所有 Cone 的清单、支持范围和依赖闭包，再用只含四库的 target 与该批的真实归档做消费者链接。对每个声称支持的 triple 记录 SDK／CRT、链接结果和可执行环境下的测试结果。代表性上层项目覆盖共享的编译与链接路径，普通库行为测试沿用库内 `scoop.test`。需较晚发布的测试依赖列为待补验项目，在切换默认发行前完成。

| 批次 | 数量 | 本批代表性验收 |
| --- | ---: | --- |
| W1 | 14 | 从空缓存分别消费 JSON 和正则。JSON 只有源码，正则 fetch 一份本目标 PCRE2。各 OS 包在适用目标能解析，对不支持的 triple 以精确版本求解应失败。桌面 audio 从包内 miniaudio 编译。 |
| W2 | 7 | 从解包后的 liburing 源码编译 Linux asyncio。crypto 做摘要，graphics 创建离屏画布，GNU window 从目标 GTK 开发环境链接。检查同一程序在两个 Windows CRT 上锁定不同的原生归档。 |
| W3 | 11 | 压缩往返覆盖 zlib-ng、zstd 和 Brotli。TLS consumer 链接 `libssl.a` 与 `libcrypto.a`。SVG 和文字组合绘制只取一次 Skia。鸿蒙 surface 用包内映射编译，桌面 tray 用系统开发包链接。 |
| W4 | 5 | 把 HTTP 和 compression 放入同一 consumer，链接输入中 `libz-ng.a` 唯一，HTTP 使用包内 publicsuffix 数据。运行 HTTP 的压缩表示字节范围测试。另测 Markdown 正则、异步 TLS 和带 Lucide 图标的 UI。 |
| W5 | 2 | 运行异步 HTTP 流和使用基础样式的 UI。已抓取的上游归档由相同 triple 的两个项目复用，离线可复现。 |
| W6 | 8 | 用本批 client／server 做本地 HTTP 往返，在 TLS 路径实际链接对应两份 OpenSSL 库。实例化 UI 组件及五种主题，共用上游 Skia 绑定，按图形目标集编译链接。 |
| W7 | 3 | 在 macOS、Linux GNU 和 Windows 上验证 desktop、tray 集成与 UI Markdown 渲染。对 iOS、Linux musl 或鸿蒙请求仅支持桌面的版本，在下载归档前得到目标诊断。 |

清单总数为 `14 + 7 + 11 + 5 + 2 + 8 + 3 = 50`。首次正式切换前以一个空缓存从正式 R2 完成选定版本的 `resolve`、`fetch --locked` 和 `build --frozen`，再检查只有四库的项目可离线运行和测试。组件安装与升级另按[发行切换验收](DESIGN.md#实施顺序与验收)执行。
