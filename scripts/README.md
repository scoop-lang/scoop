# 开发 sysroot 与发行准备

开发与发行构建从三个源码根读取 Cone。`scoop.core` 和 `scoop.test` 位于 `sysroot/src`，含 std 和 platform 在内的基础库位于 `sysroot/libraries/base/src`，图形及 UI 库位于 `sysroot/libraries/ui/src`。开发构建跳过版本清单中各仓库 `exclude` 列出的目录。`scoop.printing` 和 `scoop.printing.ui` 依赖独立的 PDF 工程，需在相应库的工作区构建。首次检出或更新 Scoop 提交后，在仓库根运行以下命令。

```sh
python3 scripts/checkout_libraries.py
```

[版本清单](../sysroot/libraries/versions.toml)记录随工具链构建的 Cone（按依赖顺序排列），以及两个外部库的远端与完整提交号。Scoop 使用 SHA-1，两个库使用 SHA-256，脚本分别检出到上述目录。已有兄弟仓库时可用 `python3 scripts/checkout_libraries.py --local ..` 从本地取得固定版本。维护者在对应库提交并推送后，更新清单中的提交号，再执行相同命令。现有 `prepare_sysroot.py`、native 配方与组件打包命令直接从对应仓库读取输入，旧 schema 2 的安装包在归档内合并各库的 `src/`、`vendor/`。安装的公共头中，平台接口来自固定版本的 `sysroot/libraries/base/src/scoop.platform/native`。开发请先准备公共头，供跨库 C 源码使用 `#include <scoop/platform/...>`。

维护脚本与 fixture runner 共用 [`compiler/target-data/targets.toml`](../compiler/target-data/targets.toml) 的目标和宿主事实；目录读取不运行编译器。第三方配置名仍由各自 recipe 按机器／native 环境选择，实际使用的配置进入普通更新记录。

维护者和 GitHub Actions 显式调用这些脚本准备测试环境和制作发行包。普通 `scoop` 命令与测试本身不会自动执行准备步骤。Python 脚本要求 Python 3.11 或更新版本；OpenSSL 解包使用 Python 3.12 或更新版本。

多个 target 可以并行准备到同一个 sysroot。公共 runtime 头文件共用 sysroot 内的更新记录，并通过已有文件锁协调发布；各 target 的 Cone、runtime 产物与工作目录仍独立。

发行配置集中在 `release.toml`。macOS 宿主工具基线为 27.0.1，两个 macOS 架构的目标库基线为 15.0，iOS 真机与模拟器的目标库基线为 17.0，Linux 的 x86_64 和 AArch64 宿主在 Ubuntu 22.04（glibc 2.35）容器中构建。GNU 命令行应用选用 Ubuntu 20.04 开发文件时可部署到 glibc 2.31 环境。musl 构建基线为 1.2.2。详见 [Linux 部署与验证](../docs/distribution/LINUX-COMPATIBILITY.md)。LLVM 的固定版本取自同一文件的 `llvm` 字段，CPU 使用 AArch64 generic／x86-64。工具构建时写入默认 Darwin 最低版本，应用按 `--macos-deployment-target`／`--ios-deployment-target`、对应的 Xcode 部署环境变量、发行基线的顺序选择最低版本。该值贯通 Scoop 对象、C bridge、native、runtime 与最终链接。预编译 `.slib` 与 runtime 的最低版本均须兼容。OpenSSL 准备使用同一设置。

Linux 打包使用同一发行版的 LLVM、LLDB 和 CPython 3.13，容器内使用独立的 Python 工具目录。Ubuntu 22.04 上链接 `scoopc` 需要 `libffi-dev`，打包 Python 的 readline 模块需要 `libreadline8`。用 `python -m pip install patchelf==0.19.3.0` 安装发行流程采用的版本，确认该命令所在目录优先于系统 PATH 中的旧版。对已经解包并完成 post-install 的目录执行 `bash scripts/check_linux_deployment.sh "$SCOOP_SYSROOT"`，用 Docker 验证 22.04 宿主、默认编译与 20.04 上的 GNU、C++ 程序。

宿主 Rust 命令保留 rustc 对应目标的默认 CPU 基线，Darwin/AArch64 使用 Apple Silicon 平台特性，Linux/amd64 使用 x86-64；Scoop backend 的 generic CPU 设置不传给宿主 Cargo 构建，以免移除 Apple 平台依赖所需的 AES／SHA2 等特性。

OpenSSL 的 Darwin/AArch64 构建也保留 Apple Clang 的平台特性，不传 `-mcpu=generic`；x86-64 仍显式使用对应 CPU 基线。Windows 打包在 MSVC 开发环境中运行，Rust build script／proc macro 的 linker 使用 `VCToolsInstallDir` 下的 x64 `link.exe`，避免 Git／MSYS 的同名工具。Linux 收集共享库时保留已有 `LD_LIBRARY_PATH`，同时优先查找选定 LLVM 的库；随包 Python 等依赖仍复制进发行包并改写为相对加载路径。

编解码、命令行和数据库行映射生成器由 [scoop-generators](https://github.com/scoop-lang/scoop-generators) 单独发布。准备 sysroot 后，用刚构建的 `scoop` [安装测试所需的生成器](../README.md#开发与验证)。使用 `@GenerateWith("scoop.db", …)` 的 Cone 还需要引入提供 `scoop.db.row` 的[数据库库](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.db)。

五个命令（`scoop`、`scoopc`、`scoop-link`、`scoop-lsp`、`scoop-pm`）的 `--version` 显示相同发行版本与源码 revision。开发构建使用 [Cargo 工作区](../Cargo.toml)的版本和当前 Git revision。发行构建显式设置 `SCOOP_RELEASE_VERSION` 与 `SCOOP_SOURCE_REVISION`，不在运行时读取 Git 或发行清单。

Windows 安装包将主驱动命名为 `sco.exe`，其版本信息使用 `sco`；其他可执行程序保持原名，macOS／Linux 仍用 `scoop`。Cargo package 和内部输出名继续为 `scoop`／`scoop.exe`，`package_toolchain.py` 组装时只重命名 Windows 主驱动。维护脚本的 `--scoop` 接受实际路径：开发构建可传 `.../release/scoop.exe`，安装包验证传 `.../bin/sco.exe`；外部命令仍以 `scoop-` 开头。

## 预编译原生依赖

[**scoop-support**](https://github.com/scoop-lang/scoop-support) 维护 LLVM、Clang、LLD、LLDB、libunwind 和 compiler-rt 的[补丁与构建脚本](https://github.com/scoop-lang/scoop-support/tree/main/patches)。Scoop 的 CI、本地打包和标签发行共用 [`release.toml`](release.toml) 的 `support_tag`，LLVM 上游版本由 `llvm` 指定。更新补丁时先发布新支持包，再改 Scoop 的标签。原生依赖发版与 Scoop 工具链发版分开执行。

在 macOS／Linux 开发树中，以下命令取得宿主 SDK 并让 Rust 命令在构建和运行时使用同一套 LLVM。

```sh
LLVM_SYS_231_PREFIX=$(python3 scripts/prepare_support.py)
export LLVM_SYS_231_PREFIX
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$LLVM_SYS_231_PREFIX/lib"
```

Windows x64 在 PowerShell 中用 `$env:LLVM_SYS_231_PREFIX = python scripts/prepare_support.py`，并将该目录的 `bin` 加入当前会话的 PATH。宿主使用 `x86_64-pc-windows-gnullvm`。Windows SDK 含宿主 DLL、import library、clang-cl、llvm-rc、llvm-windres 和 llvm-cvtres。

| 归档 | 何时使用 |
| --- | --- |
| `llvm-<host>.tar.xz` | Cargo 需要 llvm-config、开发头和动态库。Clang、LLD、llc、llvm-profdata 和配套工具来自同一 SDK，Linux 还带 llvm-profgen |
| `lldb-<host>.tar.xz` | 宿主打包自动取用。单独准备时运行 `python3 scripts/prepare_support.py --debugger` |
| `target-<triple>.tar.xz` | 按需取用静态 libunwind、AArch64 musl builtins 和支持 PGO 目标的 profile.a。单独查看路径时运行 `python3 scripts/prepare_support.py --target <triple>` |

默认从 [GitHub Releases](https://github.com/scoop-lang/scoop-support/releases) 下载到 `<download-dir>/scoop-support/<tag>/`，首次下载按同版 `SHA256SUMS` 校验。下载根依次由 `--download-dir`、`SCOOP_DOWNLOAD_DIR`、`tmp/downloads` 选择。解包结果保存在 `<work-dir>/support/<tag>/`。归档未变化且所需文件存在时直接复用。

离线或测试本地新包时，将 `--support-dir ../scoop-support/dist` 传给准备、安装或打包入口，也可设置 `SCOOP_SUPPORT_DIR`。该目录直接包含上述归档，缺包即报错。显式 `--llvm-prefix` 和 `--debugger-prefix` 分别选择解包后的完整 SDK，需保留随包许可、公共头及 Python 版本文件。仅修改 Scoop 代码无需重编 LLVM 或 LLDB。

Darwin 的 `scoop` 与 `scoop-link` 最终链接使用已打包的 `libexec/llvm/bin/lld -flavor darwin`，包含 C++ 依赖时同样直接调用 LLD；无需新增 `ld64.lld` 别名。开发树没有随包 LLD 时，依次使用 `LLVM_SYS_231_PREFIX/bin/lld` 或 PATH 中的 `lld`，也可通过 `--linker /path/to/lld` 显式选择。Apple Clang 继续承担 native 编译及 SDK 选择；最终链接不回退到系统 ld。更换链接器不消除 compact unwind 的 personality 数量限制。

Linux／macOS 交叉编译 Microsoft target 使用配套宿主 Clang 和显式 `msvc.toml` 开发资源，布局见 [Windows 设计](../docs/windows-targets/DESIGN.md#22-安装布局与选择)。大小写敏感文件系统需要 SDK 文件可按源码的实际 include 拼写和链接库名定位；可在维护准备时为 `Windows.h`／`windows.h` 等差异补齐符号链接。Windows 上准备的 runtime schema 7 索引及相邻对象可直接传到其他宿主，配套 `.slib` 无需重编。

补丁修复了 WinEH statepoint 返回地址、异常入口的调试记录顺序、byval 参数调试信息、dsymutil 重定位、AArch64 TLS 和静态 musl 链接脚本。开发测试也应选择配套的 `llc`。

Linux 在准备开发 sysroot 前，按目标安装 libunwind 和配套头。以下示例针对 x86_64，ARM64 将架构改为 `aarch64`。安装 musl-tools 后可运行实际展开测试。

```sh
for target in x86_64-unknown-linux-gnu x86_64-unknown-linux-musl; do
  python3 scripts/build_target.py --part target-native --sysroot sysroot --target "$target"
done
python3 scripts/check_linux_unwind.py
```

Windows 同样按完整 triple 运行 `build_target.py --part target-native --sysroot sysroot --target <triple>`。两个 MinGW 目标另传 `--mingw-ucrt` 或 `--mingw-msvcrt`，用于准备各自的 CRT 和目标 SDK。三个 Windows 环境的 libunwind 分别发布，使用对应的头和 `lib/libunwind.a`。Darwin 和鸿蒙使用各自系统 SDK 的展开库。

## 开发 sysroot

先构建配套的 `scoop`、`scoopc`、`scoop-link` 和 `scoop-pm`。只准备随工具链交付的系统库时用 `prepare_sysroot.py --part system`。开发基础库和 UI 时按所选 Cone 的需求另外准备原生后端。

图形目标用 `build_target.py --part vendor-gui` 准备 Skia。先运行 `python3 scripts/checkout_libraries.py` 检出固定版本，再用 Python 3.12 或更新版本运行以下命令。脚本把静态库和头文件安装到 `sysroot/lib/<target>`。构建选项见检出后的 `sysroot/libraries/ui/scripts/README.md`，图形与 Surface 规范位于 `sysroot/libraries/ui/docs/specs/`。

```sh
python3 scripts/build_target.py --part vendor-gui --target aarch64-apple-darwin \
  --work-dir ../scoop-work --sysroot sysroot --gn /path/to/gn
python3 scripts/build_compression.py --target aarch64-apple-darwin --build-dir ../scoop-work/compression/aarch64-apple-darwin
python3 scripts/build_pcre2.py --target aarch64-apple-darwin --build-dir ../scoop-work/regex/pcre2-darwin
python3 scripts/prepare_sysroot.py \
  --target aarch64-apple-darwin \
  --scoop "$CARGO_TARGET_DIR/release/scoop" \
  --work-dir "$PWD/tmp/sysroot/aarch64-apple-darwin"
```

ARM64 Linux 宿主默认编译 `aarch64-unknown-linux-gnu`，显式传入 `--target aarch64-unknown-linux-musl` 可构建 musl 程序。两种目标分别准备 LLVM libunwind、OpenSSL（`linux-aarch64`）、文本与其他非图形库，再用同一 triple 运行 `prepare_sysroot.py`。GNU 使用配套的 C 或 C++ driver。musl 使用 C driver，默认静态链接，`--link-mode dynamic` 使用 musl loader。为 ARM64 GNU 和 musl 链接时，C／C++ driver 调用配套 LLVM 的 `ld.lld`。从其他宿主准备目标资源时，用 `--cc` 与 `--native-sysroot` 选择目标编译器、头文件和启动对象。开发命令与依赖解析所用的 `scoop-pm` 须来自同一次构建。[Linux ARM64 移植设计](../docs/linux-arm64/DESIGN.md)

Windows 的 `vendor-gui` 按目标选择编译器。Microsoft UCRT 使用 `--llvm-prefix` 下的 clang-cl 及当前 x64 SDK／MSVC 开发环境。LLVM-MinGW 目标使用 `--mingw-ucrt` 或 `--mingw-msvcrt` 指定目录下的 clang。

Linux GNU 的 GUI 使用 GTK 4／libadwaita，支持 Wayland 和 X11。需要 GTK 4.18 以上、libadwaita 1.4 以上，以及 EGL、GLES、Fontconfig、FreeType、zlib、X11、xkbcommon 和 libdbusmenu-glib 0.4 开发包。准备好 GN、Ninja、Clang／Clang++、llvm-ar 和 pkg-config 后，以下命令会一起准备 Skia、GTK 和托盘资源。

```sh
target="$(uname -m)-unknown-linux-gnu"
python3 scripts/build_target.py --part vendor-gui --target "$target" \
  --work-dir ../scoop-work --sysroot sysroot --gn /path/to/gn --llvm-prefix /path/to/llvm
```

`prepare_gtk.py --development-prefix /path/to/usr` 可选择单独解压的开发包目录；其 pkg-config 路径优先于系统目录，缺少的系统头文件和运行库仍从本机开发环境取得。脚本将头文件和七个链接输入（包括原生输入区域使用的 Cairo）放入目标 sysroot，输入未变化时直接复用。完整打包使用相同入口，`package_toolchain.py --gtk-prefix /path/to/usr` 传递该选择；GNU GUI 组件包含链接输入及许可，程序运行时使用系统安装的 GTK/libadwaita。musl 目标不包含 GUI。

独立的 `scoop.tray` 通过 StatusNotifierItem／DBusMenu 提供 Linux 托盘，额外使用发行版维护的 libdbusmenu-glib 0.4 开发包（Debian／Ubuntu：`libdbusmenu-glib-dev`），不依赖 GTK3。单独执行 `python3 scripts/prepare_tray.py --target "$target" --build-dir "../scoop-work/tray/$target"`；`--development-prefix /path/to/usr` 同样支持解压的开发包。它只准备 `include/tray`、libdbusmenu 链接输入和许可，不改变 `scoop.window` 的依赖。完整打包由 `package_toolchain.py --tray-prefix /path/to/usr` 选择来源。消费托盘的程序运行时需要系统 `libdbusmenu-glib.so.4` 和支持该协议的桌面宿主；未使用托盘的 window／UI 应用无需此额外运行库。注册成功不保证宿主显示了图标，Linux 不提供原生托盘矩形查询。

随后按普通 `prepare_sysroot.py` 流程构建 GUI Cones。运行时动态使用以上系统图形库。显示后端由 `SCOOP_WINDOW_BACKEND=wayland`／`x11` 选择，默认优先环境中的 Wayland。测试和运行限制见 [Linux GUI 记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/linux-gui/PROGRESS.md)。

`--sysroot` 默认为仓库的 `sysroot`，`--runtime-root` 默认为仓库的 `runtime`；可显式选择 `--cache-dir`、`--scoopc` 和现有 native 工具参数。维护脚本默认将工作目录放在仓库已忽略的 `tmp` 下，避免占用 HOME 所在磁盘；也可显式指定其他磁盘。构建缓存、中间产物和辅助程序的 Rust target 目录保存在工作目录或显式 `CARGO_TARGET_DIR`，不要选择绝对路径 `/tmp`。目标输出为 `sysroot/lib/<triple>`，公开头文件为 `sysroot/include`。

脚本读取 `src/*/Cone.toml` 的生产依赖确定顺序，逐个执行普通 release library 构建；测试源码不进入发布库，各库的 lock 保存到工作目录的 `locks/`，不写入随包源码。`runtime_builder` 是独立于 Cargo 主 workspace 的脚本内部辅助程序，复用已有的 O2 runtime 编译与索引实现，不安装到发行包的 `bin`。每个目标的四种 runtime 配置各输出 `index.cbor` 和一份 `runtime.a`（Mach-O／ELF）或 `runtime.lib`（COFF）；C 编译的独立对象只留在临时目录，缓存与安装包不保留 `objects/*.o`。准备过程不重新读取归档以核对摘要或复验产物；重复运行使用已有构建记录，输入发生变化时更新对应结果。runtime 与公开头文件先复制完整输出，再替换准备目录；复制失败保留原目录。

`--runtime-only` 只准备公开头文件和四种 runtime 配置，不选择或构建系统 Cone，也不要求 `--scoop`。发行打包现在构建并打包系统 `.slib`，不再使用这个选项；它仅用于只需要 runtime 与头文件的开发场景。

Android ARM64 目标 `aarch64-linux-android` 使用 API 30。准备目标资源时传入 `--android-ndk` 或设置 `ANDROID_NDK_HOME`。正式发行在 Linux x86-64 上从 NDK r30 选取 ARM64 头、系统桩、CRT 与运行库，所有宿主共用。详见 [Android 构建与设备验证](../docs/android/README.md)。

HarmonyOS ARM64 使用独立目标 `aarch64-unknown-linux-ohos`，准备 core / std / test、platform / concurrent / asyncio、cli / json / math / regex、log / log.console、text.backend / idna / charset / url / crypto、compression / http 和四种 runtime。宿主使用配套 LLVM 23，目标数据来自维护者选择的 OHOS Native SDK。`--native-sysroot` 指向 SDK 的 `native/sysroot`，相邻的 `native/llvm` 提供 C++ 头、CRT、compiler-rt、libc++ 和 unwind。开发命令可通过 `LLVM_SYS_231_PREFIX` 选择 LLVM；无需为 hmos 构建单独的 Linux unwind。先准备 Native SDK，再用下列依赖脚本准备该目标的 OpenSSL、PCRE2 和压缩后端，最后准备系统库。

```sh
python3 scripts/prepare_sysroot.py \
  --target aarch64-unknown-linux-ohos \
  --scoop "$PWD/target/debug/scoop" \
  --native-sysroot /path/to/openharmony/native/sysroot \
  --work-dir ../scoop-work/sysroot/hmos
```

维护者的 HMOS 依赖准备命令如下；普通应用直接消费发行资源。C 库省略 `--native-sysroot` 时使用目标目录内已准备的 `native/sysroot`，Rust 后端需要对应的目标标准库。下例用 rustup 安装它，已有该标准库时可直接运行构建脚本。

```sh
rustup target add aarch64-unknown-linux-ohos
python3 scripts/prepare_hmos.py --native-sdk /path/to/openharmony/native --sysroot sysroot
python3 scripts/build_openssl.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/openssl
python3 scripts/build_pcre2.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/pcre2
python3 scripts/build_compression.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/compression
python3 scripts/build_target.py --part vendor-gui --target aarch64-unknown-linux-ohos \
  --work-dir ../scoop-work --sysroot sysroot --gn /path/to/gn --llvm-prefix "$LLVM_SYS_231_PREFIX"
```

HMOS 图形库使用已准备的 OHOS sysroot 和配套 LLVM 23 构建，使用 EGL / GLES 与 FreeType。`scoop.graphics.native.hmos.GLESContext.create()` 提供窗口及离屏目标；系统字体通过 OHOS 的公开目录、别名、字重和语言回退配置加载。图形、文字、SVG、Lucide、窗口、Surface、异步桥、UI / 组件及五套主题共 15 库由 GUI 组件分发，base 仍保持原有的 27 库；完整窗口与 UI 集成见 [UI 移植方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PLAN.md)。

这些入口均区分目标与实际宿主，可在 macOS、Linux 或 Windows 上准备 HMOS 资源。C 库通过 `--cc` 或 `LLVM_SYS_231_PREFIX` 使用 LLVM Clang，配合 OHOS sysroot、PIC、原生 TLS 和相邻 LLVM archive 工具；Windows 的 CMake 构建使用 Ninja，OpenSSL 使用 MSYS Perl / Make / shell。OpenSSL 的 `linux-aarch64` 是 ELF 构建规则，实际 compiler target 仍为 OHOS；`libcrypto` 可用不代表 TLS 系统信任已接通。Rust 使用 OHOS target 的 `no_std + alloc` 静态库与 PIC，不复用 Linux musl archive。HTTP/1 与 HTTP/2 协议核心使用普通 Scoop；压缩库保留全部五种公开格式、流与预共享字典功能，Zstd 的未公开训练器通过上游选项关闭。验证与限制见[基础库接入记录](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/BASE-LIBRARIES.md)。

普通程序和 `native-app` 使用相同的 `--target`、`--sysroot` 与 `--native-sysroot` 选择。此目标生成动态 PIE 或共享库，系统库由鸿蒙提供；显式 `--link-mode static` 不适用。HMOS asyncio 使用 epoll / eventfd / timerfd；文件和 DNS 复用 managed blocking pool。当前支持压缩、TLS / HTTP transport，GUI 组件提供自绘 UI；process、TTY 和 PTY 保留后续。普通 HAP 网络须声明 `ohos.permission.INTERNET`。设备端验证见 [HMOS 原生验证](../tests/hmos-native-app/README.md)及[asyncio 验证](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/harmonyos/ASYNCIO.md)。

维护者可用 `python3 scripts/prepare_hmos.py --native-sdk /path/to/openharmony/native --sysroot ./sysroot` 将所选 SDK 的 ARM64 目标头、CRT、libc、C++、compiler-rt、许可和原始 SDK 清单放入 `lib/aarch64-unknown-linux-ohos/native/`。这一步不构建 Scoop 库，也不复制 SDK 的宿主程序。之后开发准备和普通编译可省略 `--native-sysroot`，从所选 Scoop sysroot 定位目标资源；显式覆盖仍有效。

HTTP/1／HTTP/2 协议后端使用 Scoop，标准 Huffman 表的再生成见 [HTTP 表说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/vendor/http-tables/README.md)。

`build_openssl.py` 使用固定 OpenSSL 3.5.9 的上游构建。Windows 的 Microsoft target 在 x64 SDK／MSVC 开发环境中以 clang-cl／cl、原生 Windows Perl、NASM、NMake 构建 `VC-WIN64A`，使用动态 CRT `/MD`。两个 MinGW target 必须通过 `--cc` 选择各自 CRT prefix 的 Clang，并使用完整的 MSYS Perl、GNU Make 和 Unix shell 构建 `mingw64`；`--perl`、`--make`、`--shell` 可显式指定维护工具。`--jobs` 控制 GNU Make 并发，NMake 串行执行。构建目录可用 `--build-dir E:/scoop-work/openssl-msvc`；目标资源位于 `sysroot/lib/<triple>/openssl`，普通应用无需 Perl／Make／MSYS。输入未变化时在解包和工具调用之前复用；`--rebuild` 可显式重新准备。

文本算法由普通 Scoop Cone `scoop.text.backend`、`scoop.charset` 和 `scoop.idna` 构建，Unicode 数据统一为 18.0.0。维护者用 `python3 sysroot/libraries/base/scripts/generate_text_data.py` 显式转换已固定的本地标准输入；可通过 `--component unicode|encoding|segmenter|width|idna` 只更新所属数据。生成的静态表随 Cone 源码提交，开发准备通过既有系统库构建发布 `.slib`。普通应用不运行生成器，也无需文本 Cargo 构建或独立文本原生归档。采用的标准、参考源码与许可见 [text vendor](https://github.com/scoop-lang/scoop-base-cones/blob/main/vendor/text_backend/README.md)。


`build_compression.py` 使用 CMake 依次准备 Zstandard 1.5.7、zlib-ng 2.3.3 和 Brotli 1.2.0；参数与目录布局同上。只发布静态库和头文件，不构建命令行程序、测试、benchmark 或并行压缩线程池；zlib-ng 保留原生命名前缀和运行时 CPU 检测。内存、同步与异步 API 共用同一个 `scoop.compression` Cone 和同一套后端。Windows 使用目标编译器、Ninja 和动态 CRT，zstd 的 C++ 探测使用同一个编译器 prefix。zlib-ng 补丁在 Windows 通过 Git 应用，Unix 使用 patch。所有后端均先检查更新，命中时不启动工具；同一工作目录的并发准备使用已有文件锁串行协调。

`build_pcre2.py` 从固定 PCRE2 10.49 源码准备 `libpcre2-8.a` 和 `include/pcre2.h`，启用 Unicode，只构建 8-bit 静态引擎；桌面启用 JIT，iOS 与 HMOS 显式关闭 JIT；不构建 POSIX wrapper、工具、上游测试或 benchmark。必须显式指定仓库外 `--build-dir`，目标和 C 编译器参数同上。输入未变化且输出存在时直接复用；PCRE2 和 SLJIT 许可随现有 vendor／发行流程收集。该 C 库独立于 Rust 文本后端。 HMOS 使用 `--target aarch64-unknown-linux-ohos`；通过 `--cc` 或 `LLVM_SYS_231_PREFIX` 选择宿主 LLVM 23，`--native-sysroot` 指向 OHOS SDK 的 `sysroot`，缺省为目标 prefix 内的 `native/sysroot`。macOS、Linux 和 Windows 均可使用这一交叉构建入口；Windows 需要 Ninja。

两个 Darwin 目标都需要 GN、Ninja、Xcode 和 Apple Clang。`vendor-gui` 通过 `--gn` 选择 GN，按 `release.toml` 的目标配置传入最低部署版本。普通应用通过对应的 registry Cone 消费预编译资源。

PCRE2 的三个 Windows target 在 Windows 构建，使用原生 Ninja；Microsoft 环境以 `--cc` 选择 clang-cl 或 cl，并在所选 x64 SDK／MSVC 开发环境运行，使用 `/MD`。两个 MinGW target 分别传入对应 CRT 的 LLVM-MinGW `bin/clang.exe`，不能共用另一 CRT 的 prefix。构建目录可放到其他盘，例如 `--build-dir E:/scoop-work/pcre2-msvc`。PCRE2 的生成头和静态 archive 发布到完整 target 的 sysroot 目录，普通 Cone 不执行准备脚本。Windows 构建与脚本测试使用支持 UTF-8 build file 的 Ninja；可用 `ninja -t wincodepage` 确认。

`generate_public_suffix.py` 将 `sysroot/libraries/base/vendor/publicsuffix/public_suffix_list.dat` 的固定 PSL 规则、分区和版本注释生成普通 C 静态数据，供 HTTP Cone 打包。只有维护者更新快照时显式执行；脚本不下载数据，日常构建直接使用提交的 `.inc`。同步保留上游许可和同 revision 的测试向量，运行公共后缀的库测试及正式消费者；分发沿既有 vendor／license 收集路径携带这些资料。

开发 sysroot 准备完成后，设置 `SCOOP_SYSROOT="$PWD/sysroot"`，再运行相关的正式 CLI fixture 和库测试。Cargo 输出目录中的命令也遵守显式参数、环境变量、执行文件所属安装根的选择顺序，不再回退到编译时仓库。普通 build／run／test 和两个 link 命令默认使用目标 runtime 索引；`--runtime-root` 只用于明确需要源码构建的开发请求。准备 sysroot 不要求构建发行 LLVM、压缩归档或运行全套测试。

维护脚本共用 `compiler/target-data/targets.toml` 的目标与宿主事实。CMake 的 Apple 架构名及 C/C++ CPU 参数从所选架构产生，Darwin 不隐含 arm64；OpenSSL Configure 和 Rust 标准库仍选择各自实际需要的 recipe／Rust target。宿主工具默认目标与发行包携带的目标资源分别配置，fixture 的执行能力也不从发行组合推导。

Apple Silicon macOS 上执行 `scoopup component add ios`，一次安装 iPhone／iPad 真机和 arm64 模拟器的全部 iOS 系统 Cone、UI、原生后端与 runtime。两种目标分别使用对应的 Xcode SDK。组件还包含前台 HTTP 客户端与服务端使用的 OpenSSL、zstd、zlib-ng 和 Brotli 静态库，以及 Unix 文件、终端编解码和行编辑的预编译 Cone。

本地开发 iOS 图形应用时，可用下列命令准备模拟器专用的原生库。文字后端使用 vendored Rust 依赖。设备资源将目标改为 `aarch64-apple-ios` 并选择单独的工作目录。下例用 rustup 安装目标标准库，已有该标准库时可直接构建。

```sh
rustup target add aarch64-apple-ios-sim
python3 scripts/build_target.py --part vendor-gui --target aarch64-apple-ios-sim \
  --work-dir ../scoop-work --sysroot sysroot --gn /path/to/gn
```

准备完整的 iOS 开发 sysroot 时，先运行 `build_host.py`，再按发行组件的构建顺序执行 `vendor-base`、`base`、`vendor-gui`、`gui`。四步都传 `--sysroot sysroot` 和同一个 `--target`，模拟器选 `aarch64-apple-ios-sim`，真机选 `aarch64-apple-ios`。其中 `gui` 编译 `release.toml` 中 `gui_root_cones` 列出的根库以及按目标选入的所有依赖它们的库，`base` 编译其余库。根库用清单坐标 `group:name` 指定。用 `package_ios_xcframework.py` 将 iOS `native-app` Mach-O 和 C 头打成宿主可导入的 XCFramework。[iOS native-app 示例](../tests/ios-native-app/README.md)

需要重新配置已有 CMake 构建目录时，若其缓存的 `CMAKE_<LANG>_COMPILER` 与本次选择不同，准备脚本先删除 `CMakeCache.txt` 和 `CMakeFiles`（等同 `cmake --fresh`）；否则 CMake 会自行清空缓存并丢弃脚本传入的其余 `-D` 选项。编译器未变化时仍使用普通增量构建。

## 显式根帧交叉目标

四个宿主的 [scoop-support v23.1.8-2](https://github.com/scoop-lang/scoop-support) 均含 X86、AArch64、ARM、WebAssembly 后端和配套的 Clang、LLD、llvm-objcopy 与 wasm-component-ld。使用已安装的发行包时，按[安装说明](distribution/README.md#armv7-linux-和-wasi)添加目标即可。若要用相邻仓库的本地候选包联调，在 Scoop 根目录执行以下命令。

```sh
(cd ../scoop-support && python3.13 scripts/build_release.py --part llvm)
LLVM_SYS_231_PREFIX=$(python3 scripts/prepare_support.py --support-dir ../scoop-support/dist --work-dir tmp/explicit-sdk)
export LLVM_SYS_231_PREFIX
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$LLVM_SYS_231_PREFIX/lib"
export PATH="$LLVM_SYS_231_PREFIX/bin:$PATH"
llvm-config --targets-built
```

发行脚本用 [explicit_sdk.py](explicit_sdk.py) 固定输入。在运行 `python3 scripts/build_host.py` 后，下面的命令按目标准备 SDK、runtime、系统库及文档。

```sh
for t in armv7-unknown-linux-gnueabihf armv7-unknown-linux-musleabihf wasm32-wasip1 wasm32-wasip2 wasm32-wasip3; do
  for part in target-native system; do
    python3 scripts/build_target.py --target "$t" --part "$part" --sysroot "$PWD/tmp/explicit-sysroot"
  done
done
```

- ARMv7 用 Bootlin 2026.08-1 两种硬浮点 sysroot，分别位于工作目录的 `armhf/armv7-eabihf--glibc--stable-2026.08-1` 和 `armhf/armv7-eabihf--musl--stable-2026.08-1`。将 `ARMHF_SYSROOT` 和 `ARMHF_MUSL_SYSROOT` 指向对应目录。它们含 C 头、启动对象、libgcc、libc、链接脚本与加载器。使用其他 SDK 时也要为硬浮点，musl 需支持 64 位时间。两种 SDK 均通过 `--native-sysroot` 指定，不随目标包分发。
- WASI 的已准备目标在 `lib/<triple>/native/sysroot` 自带对应的 C 资源。使用外部 SDK 时，将 `WASI_SYSROOT` 指向 wasi-sdk 35 的 `share/wasi-sysroot`。每个预览版从同名目录选择命令 CRT、libc 和 builtins，或从该 SDK 的 Clang 资源目录取 builtins。只有 P1 可用旧目录名 `wasm32-wasi`。P2 和 P3 使用 LLVM 包里的 `wasm-component-ld` 与 `wasm-ld`。在 PATH 放置 Wasmtime 52.0.0，P3 的运行参数由驱动添加。

在仓库根目录执行。`SCOOP_SYSROOT` 存放生成的目标资源，`--native-sysroot` 提供目标 C 开发文件。可只准备其中一个目标。

```sh
cargo build --locked -p scoop -p scoopc -p scoop-pm -p scoop-linker -p scoop-runtime-builder --bins
tools="${CARGO_TARGET_DIR:-target}/debug"
export PATH="$tools:$PATH"
export SCOOP_SYSROOT="$PWD/tmp/explicit-sysroot"
cc="$LLVM_SYS_231_PREFIX/bin/clang"
arm=armv7-unknown-linux-gnueabihf
wasi=wasm32-wasip1

prepare_cross_system() {
  python3 scripts/prepare_sysroot.py --part system --target "$1" \
    --native-sysroot "$2" --cc "$cc" --runtime-root "$PWD/runtime" \
    --source-sysroot "$PWD/sysroot" --sysroot "$SCOOP_SYSROOT" \
    --work-dir "$PWD/tmp/cross-$1" --scoop "$tools/scoop" --scoopc "$tools/scoopc" \
    --runtime-builder "$tools/scoop-runtime-builder"
}
prepare_cross_system "$arm" "$ARMHF_SYSROOT"
prepare_cross_system armv7-unknown-linux-musleabihf "$ARMHF_MUSL_SYSROOT"
for t in "$wasi" wasm32-wasip2 wasm32-wasip3; do
  prepare_cross_system "$t" "$WASI_SYSROOT"
done
```

基础库的原生依赖也使用同一套 Clang 和目标 C sysroot。ARMv7 glibc 与 WASI P1 可另行构建 PCRE2、zstd、zlib-ng 和 Brotli。OpenSSL 使用 ARMv7 Linux 配置。归档安装在各自的目标目录，发布目标列表由宿主发行计划单独选择。

```sh
prepare_cross_libraries() {
  for recipe in pcre2 compression; do
    python3 "scripts/build_$recipe.py" --target "$1" --cc "$cc" --native-sysroot "$2" \
      --build-dir "$PWD/tmp/cross-$1/$recipe" --prefix "$SCOOP_SYSROOT/lib/$1"
  done
}
prepare_cross_libraries "$arm" "$ARMHF_SYSROOT"
prepare_cross_libraries "$wasi" "$WASI_SYSROOT"
python3 scripts/build_openssl.py --target "$arm" --cc "$cc" --native-sysroot "$ARMHF_SYSROOT" \
  --build-dir "$PWD/tmp/cross-$arm/openssl" --prefix "$SCOOP_SYSROOT/lib/$arm/openssl"
```

下面的用例在递归过程中触发 GC，在异常捕获后再次回收并读取子树。各次运行都应打印 `256`。

```sh
scoop build tests/explicit-frames/moving.scoop --release --enable-gc-stress \
  --target "$arm" --cc "$cc" --native-sysroot "$ARMHF_SYSROOT" -o "$PWD/tmp/tree-arm"
qemu-arm -L "$ARMHF_SYSROOT" -E SCOOP_GC_STRESS_MOVE=1 "$PWD/tmp/tree-arm"
for t in wasm32-wasip1 wasm32-wasip2 wasm32-wasip3; do
  SCOOP_GC_STRESS_MOVE=1 scoop run tests/explicit-frames/moving.scoop --release --enable-gc-stress \
    --target "$t" --cc "$cc" --native-sysroot "$WASI_SYSROOT"
done
```

独立的 [fixture](../tests/explicit-frames) 覆盖 release 构建、消费 .slib 重链、产物逐字节比较和 debug 文件。WASI 同时执行强制搬迁，ARMv7 的运行步骤如上。跨库用例还会检查参数、泛型、回调、异常和协程取消，预期依次输出 `共享`、`46`、`42`、`9`。

```sh
python3 tests/run_fixtures.py --suite tests/explicit-frames --filter explicit-frames-armv7 \
  --scoop "$tools/scoop" --scoopc "$tools/scoopc" --cc "$cc" --native-sysroot "$ARMHF_SYSROOT"
python3 tests/run_fixtures.py --suite tests/explicit-frames --filter explicit-frames-wasi \
  --scoop "$tools/scoop" --scoopc "$tools/scoopc" --cc "$cc" --native-sysroot "$WASI_SYSROOT"
scoop run tests/fixtures/driver/wasm-gc/app --target "$wasi" --release \
  --cc "$cc" --native-sysroot "$WASI_SYSROOT" -- 共享
scoop test tests/fixtures/driver/wasm-gc-test/program --target "$wasi" --release \
  --cc "$cc" --native-sysroot "$WASI_SYSROOT" --filter standalone
```

这五个目标使用 Scoop 的 C runtime、scoop.core 和 scoop.test，无需 LLVM 栈图与 libunwind。物理栈回溯不可用，调试构建仍产生独立 `.debug` 文件。WASI 使用非共享线性内存，支持 C 调用。P1 输出核心模块，P2、P3 输出命令组件，独立调试文件均为带 DWARF 的核心模块。P3 的协作式挂起保持单个 Scoop 命令的栈与 TLS 上下文。测试时只映射临时报告目录，输出按实例捕获。普通程序没有预先打开的宿主目录。发布包和完整外部基础库的目标列表独立维护。

## Wasm GC 开发环境

纯 Scoop 不依赖 Emscripten。使用 C/C++ 源或 SDK 库时激活 Emscripten 7.0.5，确保 `emcc` 和需要时的 `em++` 可执行。构建、检查及独立重链都可用 `--cc`、`--cxx` 指定驱动。准备以下系统库后，在仓库根运行 `python3 tests/run_fixtures.py --suite tests/wasm` 验证混合构建和增量更新。浏览器加载见[部署说明](distribution/README.md#wasm-web)。

从仓库根目录构建配套命令。构建宿主编译器仍需上文的 LLVM SDK。生成 Wasm 目标资源仅使用 Scoop 源码和配套工具，无需目标 C 编译器、原生库或 profiling runtime。

```sh
cargo build --locked -p scoop -p scoopc -p scoop-linker -p scoop-pm --bins
export SCOOP_SYSROOT="$PWD/sysroot"
toolbin="${CARGO_TARGET_DIR:-target}/debug"
target=wasm32-unknown-wasmgc
python3 scripts/prepare_sysroot.py --part system --target "$target" --scoop "$toolbin/scoop"
"$toolbin/scoop" run --target "$target" --release tests/fixtures/driver/wasm-gc/app -- 共享
"$toolbin/scoop" test --target "$target" --release sysroot/src/scoop.core/consumer-tests
```

`run` 和 `test` 调用 PATH 中的 `node`。使用支持 Wasm GC、类型化函数引用、多值、块内存操作和标准异常处理的版本，例如 Node.js 26。应用依次输出 `共享`、`46`、`42`、`9`。Rust 的定向引擎测试可设置 `SCOOP_TEST_WASM_JS`，用系统路径分隔符列出从标准输入执行脚本的命令。目标的[安装与嵌入](distribution/README.md#wasm-gc)和[验证记录](../docs/wasm/VALIDATION.md)另列。

本地准备 Wasm 图形库需在同一 Emscripten 环境中提供 GN、Ninja 和 vendored Skia 源码。构建工具会准备共享的 Skia 静态归档与配套头文件，供 graphics、graphics.text 和 graphics.svg 的发布流程使用。使用已发布的 Cone 时只需要 SDK。

```sh
python3 scripts/build_target.py --part vendor-gui --target wasm32-unknown-wasmgc \
  --work-dir ../scoop-work --sysroot sysroot
```

发布带 Wasm 目标的库时，用 [base 的共享工作流](https://github.com/scoop-lang/scoop-base-cones/blob/main/.github/workflows/publish-cone.yml)选择同一版 Scoop 命令、目标清单和构建脚本。CI 从官网发行索引读取版本号，经 `scoop-version` 传给共享工作流。原生归档作业的稀疏检出需要 `scripts`、`compiler/target-data` 和 `sysroot/libraries` 下的版本清单。先准备含此支持的工具链发行，再发布相应库。本地验证不要求向远端发版。

### 浏览器集成测试

准备上述目标系统库、Wasm Skia 和配套命令后，从仓库根执行以下命令。要求本地已检出配套的 base 与 UI 库。脚本用与发行一致的选源、归档及暂存逻辑在临时目录准备本地 registry，再在工作区之外按版本离线构建。示例启动不需要本机安装 UI 服务，也不会向公开 registry 发布。

```sh
export PATH="$toolbin:$PATH"
web=$(mktemp -d)
uv run --with tomli-w==1.2.0 python tests/web/prepare.py "$web/apps"
npm install --prefix "$web" --no-save playwright@1.66.1
"$web/node_modules/.bin/playwright" install chromium firefox webkit
cp tests/web/*.mjs "$web/"
for engine in chromium firefox webkit; do
  node "$web/browser.mjs" "$engine" "$web/apps"
done
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$web/apps"
```

可把 `CHROME` 设为已有 Chrome 的可执行文件。浏览器测试仅在回环地址提供测试页面，包含资源加载失败、同页两实例、重绘、焦点、组合编辑、辅助功能与关闭。使用 `--ui-root`、`--base-root` 可以指定候选工作树。Chromium 在两种后端逐一验证 Gallery 全目录，三个引擎都测试主题、任务、输入、丢失恢复和静态部署。可在应用目录参数后加用例名，例如 `galleryGpu`、`galleryTasks`、`redraw`。缺少 WebGL 2 时明确报告，不能算作 GPU 验收通过。最后一条命令提供[编辑器](http://127.0.0.1:8080/)和 [Gallery](http://127.0.0.1:8080/gallery.html) 预览。示例使用的测试字体中文覆盖有限。发布多语言应用时请按实际文本选择字体。页面挂载和退出契约见[部署说明](distribution/README.md#挂载浏览器窗口)。CI 手动运行在 Linux amd64 的 Emscripten 步骤之后执行这套测试。普通 CI 只执行不需要浏览器和 Skia 的部分。

可在启动预览服务器前另行运行 `node "$web/browser.mjs" chromium "$web/apps" measureEditor measureGallery`。该命令输出五轮 JSON 采样，包含新建页面、同页重挂和 Gallery 交互。采样口径及限制见 [Web UI 验收记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/wasm/web-ui/VALIDATION.md)。

## 准备可选 profiling 系统库

将目标对应的 LLVM 23.1 compiler-rt profile archive 传给开发 sysroot 准备脚本。

```sh
support=$(python3 scripts/prepare_support.py --target aarch64-apple-darwin)
python3 scripts/prepare_sysroot.py --part system \
  --target aarch64-apple-darwin --scoop target/debug/scoop \
  --profiling --profile-runtime "$support/profile/profile.a"
```

该模式在 `lib/<target>/profiling/instrumented/` 生成 Profiling/full 库，在 `profiling/release/` 生成 Release/full 库；上例只构建随工具链发布的系统 Cone。另在 `profiling/` 下准备四种 runtime 配置及其 `profile.a`。`--runtime-only` 可只准备所选普通或 profiling runtime。native、base、GUI 的第三方资源沿原准备步骤复用，脚本不下载工具或自动生产缺失的 native 依赖。

## 独立构建与打包发行组件

```sh
python3 scripts/checkout_libraries.py
python3 scripts/package_toolchain.py --target aarch64-apple-darwin
python3 scripts/release_smoke.py --dist tmp/dist/scoop-0.1.10 --work-dir tmp/release-smoke
```

`--scope host` 构建当前 host 的二进制、扩展命令、公共头及示例，然后为负责的每个 triple 生产一个完整的 `target-<triple>`。示例模板取自固定的库仓库。各目标的日常与 profiling 库构建只使用 Scoop 仓库的两个系统 Cone。维护者准备其他库时仍可显式使用 `build_target.py --part vendor-base/base/vendor-gui/gui` 对应的单个步骤。

`build_target.py --part target-native` 准备目标原生资源；`--part system` 和支持平台的 `--part profiling` 准备 runtime、随附库及变体。鸿蒙传 `--hmos-native-sdk`，MinGW 传对应 CRT 的 SDK，Linux musl 可用 `--musl-cc` 选择驱动。Windows 作业使用一个 gnullvm Rust 宿主。MSVC C++ 与 Windows SDK、两套 LLVM-MinGW 前缀分别服务三个目标。

各入口共享 `--version`、`--revision`、`--work-dir`、`--output-dir`。支持包与 SDK 的选择见[预编译原生依赖](#预编译原生依赖)。用 `--prepared-sysroot` 时目标目录须已有全部必需变体；打包入口使用所选目标与随附库生成 API 站点。`package_component.py target --target T --prepared-sysroot PATH` 可单独归档已经准备好文档和库的目标。

正式发行的所有生产作业和合并步骤都传入同一组 `--release-host`。每个作业只构建本机负责的组件，宿主包内的目标说明覆盖本次完整计划。四宿主示例可在每台机器上分别执行打包命令，将各自 `packages-<host>.list` 所列文件 收集到 `DIST` 后再合并。

```sh
set -- --release-host aarch64-apple-darwin --release-host x86_64-unknown-linux-gnu --release-host aarch64-unknown-linux-gnu --release-host x86_64-pc-windows-gnullvm
python3 scripts/package_toolchain.py --scope host "$@"
python3 scripts/package_manifest.py "$@" --output DIST/manifest.toml DIST/manifest-*.toml
```

本机只组装部分目标时使用 `--local` 代替整组 `--release-host`。合并局部清单会保留所有实际提供的 triple。从源码安装若继承其他作业的目标，提供包含全部选中资源的 `--prepared-sysroot`。可以使用配套目标的构建目录，也可把各目标归档解压到同一目录，保留库、SDK 及 `share/licenses/`。缺少该目录时在构建前列出无法本地生产的目标，原安装保持不变。组件字段见[发行索引](../docs/distribution/MANIFEST.md)。

`release_smoke.py` 解包当前宿主和清单所列的目标，检查宿主元数据、随附命令和离线 API 文件。它按宿主选择本地链接、移动平台链接与可执行测试。包中含 MinGW 时，macOS 和 Linux 也检查调用 Windows API 的 x64 PE 及 CRT。追加 `--registry-probes` 会用固定版本的基础库和已发布的工具源码准备本地 registry，验证 `scoop.regex` 的共享源码、两个目标的 PCRE2 归档、锁定获取以及冻结构建。GitHub 发布工作流把各宿主生成的两种 EXE 送到 Windows 运行。发布检查还会用解包后的驱动从这个本地 registry 安装三个生成器和仓库内的 `test.tools:report`，验证子命令输出，再对 `sysroot/libraries/versions.toml` 指定的基础库源码离线运行行映射测试。发行包随附库由这份清单的 `bundled_cones` 选择，安装测试检查工具链清单中声明的目标库能否找到。

效应行改变了旧版基础库中外部函数和回调的契约。CI 用独立的 `SCOOP_HOME` 和 `tomli-w==1.2.0`，先运行 `python scripts/checkout_libraries.py --only base`。普通 CI 通过 `scripts/release_registry.py --scoop target/debug/scoop` 准备生成器，发布检查还准备 MinGW 依赖。基础库按固定提交的发布规则打包，沿用其指定的 PCRE2 原生归档。工具从公开 registry 取用 0.1.0 源码，暂存时把外部依赖指向同一测试仓库。此步骤只验证候选库与工具链的组合，不更新公开 registry。下游包完成迁移后，手动触发 CI 的 `published_tools` 检查，从公开 registry 安装生成器、`scoop-api` 和 `scoop-bundle` 并运行 `api show String --cone scoop.core` 和 `bundle --help`。

## 从源码更新本地工具链

可以从仓库根目录运行脚本。

```sh
python3 scripts/install_toolchain.py
python3 scripts/install_toolchain.py --install-dir "$HOME/.scoop-dev" --jobs 6
```

默认安装根为 `~/.scoop`。请先准备 [scoopup 0.7.0 或更新版本](https://github.com/scoop-lang/scoopup)。脚本依次查找所选安装目录的 `bin`、`~/.scoop/bin` 和 PATH，Windows 使用 `scoopup.exe`。默认安装宿主和默认目标，更新时保留所选目标。使用 `--target T` 可在本地索引中另外提供可供安装的目标。

本地入口默认复用相邻的 `scoop-dep/downloads`（如果存在），按标签选择支持包。可用 `--work-dir`、`--download-dir` 和 `--support-dir` 指定其他位置。打包使用与 LLDB 匹配的 Python，可通过 `--debugger-python` 指定。Cargo 使用调用方的缓存配置。各个本地版本的归档和 manifest 供后续追加组件使用。用 `--skip-docs` 暂缓离线文档入口索引生成，之后用 `scoopup docs` 补齐。

## GitHub Actions

[CI](../.github/workflows/ci.yml) 在拉取请求和推送到 `main` 时运行。它检查工作流、Rust 格式和 Python 脚本，运行维护脚本与 fixture runner 单测。Windows x64 分别运行 MSVC 前端和 fixture runner 检查，以及使用 LLVM-MinGW UCRT 的完整工作区测试，后者为三种 Windows 环境准备各自的展开库。macOS ARM64、Linux x86_64 和 Linux ARM64 在原生宿主上准备补丁版 LLVM、两个系统库和 runtime，运行 Clippy、Rust 工作区测试、core 测试及选定的 CLI fixture。Linux 另准备 GNU 和 musl 的展开库，ARM64 还运行 AAPCS64 参数传递用例。完整 fixture 验收仍按 [runner 说明](../tests/fixture_runner/README.md)单独执行。

涉及发行目标和打包的同仓拉取请求将构建候选包。Linux x86_64 作业生产五个显式帧目标，四个宿主通过 `release_smoke.py --fragments` 合并完整清单，用 scoopup 逐项安装、检查、构建及重链。Linux x86_64 还用 QEMU ARM、wasm-tools 1.264.0 和 Wasmtime 52.0.0 执行专项测试。拉取请求不发布归档或更新索引。

[发布工作流](../.github/workflows/release.yml) 在推送 `v*` 标签时运行。标签去掉开头的 `v` 后作为打包版本，例如 `v0.1.1-rc.1` 生成预发布版，`v0.1.1` 生成正式版。工作流从标签提交读取版本和矩阵，直接并行制作四个宿主的工具链和目标包。发版不会再次调用 CI，也不查询 `main` 的 CI 状态。两个 Linux 宿主分别构建并烟测本架构的 GNU 和 musl 目标。独立验收机安装 `musl-tools`，用 `musl-gcc` 编译测试程序，再运行静态程序和动态 PIE。四个宿主全部通过安装烟测、各自生成的两种 MinGW 程序都在 Windows 上运行通过后，发布作业合并并检查归档清单，将组件和 `manifest.toml` 上传至 GitHub Release 草稿，再发布到 R2，最后公开 GitHub Release。

如果打包环境缺少依赖且版本尚未发布，可以在 `main` 修复工作流后，用 `gh workflow run release.yml --ref main -f tag=v0.1.5` 重试相应标签。工作流仍从该标签读取源码和提交号，重新执行全部打包和烟测。已公开的发行版不可覆盖。

在 Scoop 仓库的 **Settings → Secrets and variables → Actions** 配置以下 R2 设置，名称与安装器仓库一致：

| 类型 | 名称 | 内容 |
| --- | --- | --- |
| Variable | `R2_ACCOUNT_ID` | Cloudflare Account ID |
| Variable | `R2_BUCKET_NAME` | 发布 bucket，现有约定为 `scoop-releases` |
| Secret | `R2_ACCESS_KEY_ID` | 具有该 bucket 对象读写权限的 R2 S3 API Access Key ID |
| Secret | `R2_SECRET_ACCESS_KEY` | 对应的 R2 S3 API Secret Access Key |

发布步骤通过 AWS CLI 使用 `https://<R2_ACCOUNT_ID>.r2.cloudflarestorage.com` 和 region `auto`。`scripts/publish_release.py` 消费已合并的清单，上传同一批归档并生成 `versions/<version>.toml`。发布工作流对稳定版和预发布版都传入 `--latest`，在固定索引上传成功后更新 [`latest.toml`](https://release.scoop-lang.org/latest.toml)。归档路径、索引格式及缓存策略见[发行索引](../docs/distribution/MANIFEST.md#r2-发布入口)。R2 上传失败时保留 GitHub 草稿，重新运行发布作业即可重试。

发布前在仓库的 Actions 变量 `SCOOP_HMOS_NATIVE_SDK` 中填写华为 [Command Line Tools 26.0.0 Release](https://developer.huawei.com/consumer/cn/download/command-line-tools-for-hmos) 的 macOS ARM64 ZIP 下载直链。当前使用 `commandline-tools-mac-arm64-26.0.0.865.zip`，内含 Native SDK `26.0.0.105`。macOS 作业只解压 `command-line-tools/sdk/default/openharmony/native`，为所有宿主准备鸿蒙目标。也可指定构建机上的 native SDK 目录，或以该目录内容为根的 HTTPS 归档。日常 CI 不需要此变量。

## 独立外部命令

[scoop-api](https://github.com/scoop-lang/scoop-api) 在独立仓库发布。使用 0.1.0 时先运行 `scoop install scoop:scoop-codec-generator`，再用 `scoop install scoop:scoop-api` 安装到用户命令目录。也可以用 `scoop install --path ../scoop-api` 从相邻源码目录安装。目标构建用 `scoop doc` 生成[离线 API 数据](../docs/scoop-doc/API.md)，无需安装阅读器。

`python3 scripts/build_external_command.py scoop-pgo` 使用 workspace lockfile 构建 `scoop-pgo` 并安装到开发 sysroot 的 `libexec/scoop/commands/`，接受 `--sysroot` 与 `--target-dir`。正式入口为 `scoop pgo instrument/optimize`，从当前目标包选择训练或反馈库；训练数据与普通构建缓存分开。开发时可用 `--llvm-profdata` 指向配套 LLVM 23.1，完整发行流程会安装该工具。Linux x86_64 GNU 还可用普通 Release 程序配合 perf 采样，Linux 宿主包内的 `llvm-profgen` 负责转换。使用方式见 [PGO 命令](../tooling/scoop-pgo/README.md)。

[scoop-example](https://github.com/scoop-lang/scoop-example) 的命令和示例由独立仓库发布。在本仓库根目录运行 `scoop install --path ../scoop-example` 即可从相邻的源码目录安装阅读器。

## 应用打包外部命令

[scoop-bundle](https://github.com/scoop-lang/scoop-bundle) 在独立仓库构建、测试和发布。用 `scoop install scoop:scoop-bundle` 安装到用户命令目录。0.1.0 需要先运行 `scoop install scoop:scoop-cli-generator`。调试相邻源码时可用 `scoop install --path ../scoop-bundle`。配置示例和各平台需要的打包工具见[工具说明](https://github.com/scoop-lang/scoop-bundle#打包项目)。

## 移动应用工程工具

[scoop-hmos](https://github.com/scoop-lang/scoop-hmos) 和 [scoop-ios](https://github.com/scoop-lang/scoop-ios) 由各自的可执行 Cone 发布和测试。用 `scoop install scoop:scoop-hmos` 或 `scoop install scoop:scoop-ios` 安装。调试相邻源码仓库时，分别使用 `scoop install --path ../scoop-hmos` 和 `scoop install --path ../scoop-ios`。用户命令位于 `$SCOOP_HOME/commands/`，缺省为 `~/.scoop/commands/`。仍随附同名命令的旧工具链会优先运行随附版本。

鸿蒙应用用 `scoop hmos new hello --group dev.example` 创建，`--template ui` 选择 Scoop UI。Windows 的主命令是 `sco`。开发环境设置 `SCOOP_HMOS_HOME` 指向 HarmonyOS Command Line Tools。`scoopup target add aarch64-unknown-linux-ohos` 提供原生目标资源。

在 Apple Silicon Mac 上运行 `scoopup component add ios` 安装设备和模拟器目标，再用 `scoop ios new counter --group dev.example` 创建 Xcode 工程。构建需要完整 Xcode。[iOS 应用工程设计](../docs/scoop-ios/DESIGN.md)

使用源码构建的驱动和开发 sysroot 时，先按上文准备对应资源并设置 `LLVM_SYS_231_PREFIX`，再运行 `target/release/scoop --sysroot "$PWD/sysroot" ios new counter --group dev.example` 或对应的 `hmos` 命令。驱动向用户命令传入 `SCOOP_DRIVER` 和 `SCOOP_SYSROOT`。

## 调试器发行资源

`package_toolchain.py` 取用同一版的宿主 LLVM 和 LLDB 归档。LLDB 启用 Python，包含 lldb、lldb-dap、lldb-argdumper 和 debugserver／lldb-server。打包使用 `--debugger-python` 指定的解释器或当前 Python，主次版本须与 `python-version.txt` 一致。正式支持包使用 CPython 3.13，本地制作的支持包可以使用其他配套版本。Scoop 维护入口不需要 SWIG 或 LLDB 构建目录。

macOS 打包将 LLDB 的 Python 依赖重定位到选定解释器对应的 Python.framework 或 libpython 动态库。可用 `--debugger-python "$(uv python find 3.13)"` 选择本机已安装的 CPython 3.13。

Linux 构建的 LLDB 安装 RUNPATH 同时包含所选 Python 的 `LIBDIR`。复用既有 LLDB 时，打包也会从选定 Python 查询该目录以收集 libpython。共享库复制后改写为相对路径，附带解释器与其他 ELF 命令统一使用 Scoop 宿主命令的系统 loader，不保留 Homebrew 的绝对 interpreter 路径。

`package_debugger.py` 收集匹配的 Python 标准库、原生模块和解释器，排除用户 site-packages、
测试、Tk／IDLE 与 pip；包中不依赖用户 Python。Python 许可证随包保留，安装中缺失时可用
`--python-license` 明确提供。所有实际非系统动态依赖统一收集并改为相对加载路径；
Darwin 对最终文件重新签名，保留 debugserver 的 entitlements。启动时优先选择当前 Xcode 或 Command Line Tools 签名的 debugserver，以便控制被调试进程。
发行包公开 `bin` 中的 LLVM／LLDB 命令统一带 `scoop-` 前缀，不保留无前缀别名；例如 `scoop-lldb`、`scoop-lldb-dap`、`scoop-dsymutil` 与 `scoop-llvm-symbolizer`。构建 SDK 和安装根内私有 `libexec` 目录保留上游命名。
`bin/scoop-lldb` 和 `bin/scoop-lldb-dap` 通过相对安装根设置 Python 与 helper 路径，`scoop-lldb` 自动加载 formatter。
Windows 对应的入口是 `bin/scoop-lldb.exe` 和 `bin/scoop-lldb-dap.exe`，由原生启动程序设置随包 Python 路径，保留 Unicode 参数、标准流与子进程退出码；无需 POSIX shell。Windows LLDB 与宿主 LLVM 使用同一个 LLVM-MinGW UCRT C/C++ 工具链。

随包 LLDB 优先使用 PE 的匹配 PDB，避免 LLVM-MinGW CRT 的 DWARF 遮蔽 Scoop 程序的调试信息；没有匹配 PDB 时保留 DWARF 回退。相关修正在 [LLDB 补丁](https://github.com/scoop-lang/scoop-support/blob/main/patches/lldb-scoop-source-names.patch)，与源码名称、类型布局和线程 TLS 修正一起应用。

Linux ARM64 glibc 的动态 TLS 查找从当前线程的 TPIDR_EL0 取得 DTV 指针，再按模块 ID 查表。配套调试器采用了 [LLVM 的 ARM TLS 修复](https://github.com/llvm/llvm-project/commit/a4d786630c4757ce91aef65fc2744fbde650632d) 在 AArch64 上的取址规则。

本地调试器专项验证使用启用 Python 的真实 LLDB 构建：将打包目录移动到含空格的路径，
以仅保留系统 PATH 的环境启动 LLDB，验证 formatter、Python 标准模块和动态库加载。
未移走或隐藏原工具；通过 dyld 加载记录确认没有引用原 Homebrew／构建目录的私有动态库。
发行烟测用 `--debugger-tests ../scoop-vscode-extension/test/debugger` 运行源码名、链接名与实际 DAP 启动检查。支持 PGO 的原生目标另行采集并应用反馈。Linux 的同类检查还包括 ELF loader 记录、GNU／musl 实际 DAP 会话及静态 TLS。可重复入口见[调试器验收说明](https://github.com/scoop-lang/scoop-vscode-extension/blob/main/test/debugger/README.md)，本轮结果见[实施记录](../docs/debugging/IMPLEMENTATION.md)。

发行完成后输出 `packages-<host>.list`，只列出本次成功生成的组件文件名。Release workflow 据此准备上传目录，避免重复构建时把已退役的旧组件重新发布。

发行 base／GUI 包不复制第三方开发头、源码或完整工具链；runtime 的 index.cbor 和 objects/*.o 必须成组保留，Linux GUI 继续包含实际链接用共享库。最终链接从所选 sysroot 或显式 `--unwind-prefix` 读取 libunwind.a。runtime 源码构建还需要配套头文件。

发行目录为每份工具链和目标包提供独立的 `manifest-toolchain-<host>.toml` 与 `manifest-target-<triple>.toml` 片段。本地 `manifest.toml` 只选择实际组装的目标。正式清单合并四个宿主和 18 个目标包，缺少目标、重复生产或默认目标错误均会阻止发布。格式与发布规则见 [发行索引 schema 1](../docs/distribution/MANIFEST.md)。
