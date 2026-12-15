# 开发 sysroot 与发行准备

开发与发行构建从三个源码根读取 Cone。`scoop.core` 和 `scoop.test` 位于 `sysroot/src`，含 std 和 platform 在内的 38 个基础库位于 `sysroot/libraries/base/src`，20 个图形及 UI 库位于 `sysroot/libraries/ui/src`。首次检出或更新 Scoop 提交后，在仓库根运行以下命令。

```sh
python3 scripts/checkout_libraries.py
```

[版本清单](../sysroot/libraries/versions.toml)记录随工具链构建的 Cone（按依赖顺序排列），以及两个外部库的远端与完整提交号。Scoop 使用 SHA-1，两个库使用 SHA-256，脚本分别检出到上述目录。已有兄弟仓库时可用 `python3 scripts/checkout_libraries.py --local ..` 从本地取得固定版本。维护者在对应库提交并推送后，更新清单中的提交号，再执行相同命令。源码及 vendor 归属见[基础库](https://github.com/scoop-lang/scoop-base-cones)与[UI 库](https://github.com/scoop-lang/scoop-ui)。现有 `prepare_sysroot.py`、native 配方与组件打包命令直接从对应仓库读取输入，旧 schema 2 的安装包在归档内合并各库的 `src/`、`vendor/`。安装的公共头中，平台接口来自固定版本的 `sysroot/libraries/base/src/scoop.platform/native`。开发请先准备公共头，供跨库 C 源码使用 `#include <scoop/platform/...>`。

维护脚本与 fixture runner 共用 [`compiler/target-data/targets.toml`](../compiler/target-data/targets.toml) 的目标和宿主事实；目录读取不运行编译器。第三方配置名仍由各自 recipe 按机器／native 环境选择，实际使用的配置进入普通更新记录。

维护者和 GitHub Actions 显式调用这些脚本准备测试环境和制作发行包。普通 `scoop` 命令与测试本身不会自动执行准备步骤。Python 脚本要求 Python 3.11 或更新版本；OpenSSL 解包使用 Python 3.12 或更新版本。

多个 target 可以并行准备到同一个 sysroot。公共 runtime 头文件共用 sysroot 内的更新记录，并通过已有文件锁协调发布；各 target 的 Cone、runtime 产物与工作目录仍独立。

发行配置集中在 `release.toml`。macOS 宿主工具基线为 27.0.1，两个 macOS 架构的目标库基线为 15.0，iOS 真机与模拟器的目标库基线为 17.0，Linux 构建环境为 Ubuntu 26.04.1、glibc 2.43／musl 1.2.5；只在相应环境完成验证后声明支持，不推定更老系统可用。LLVM 的固定版本取自同一文件的 `llvm` 字段，CPU 使用 AArch64 generic／x86-64。工具构建时写入默认 Darwin 最低版本，应用按 `--macos-deployment-target`／`--ios-deployment-target`、对应的 Xcode 部署环境变量、发行基线的顺序选择最低版本。该值贯通 Scoop 对象、C bridge、native、runtime 与最终链接。预编译 `.slib` 与 runtime 的最低版本均须兼容。OpenSSL 准备使用同一设置。

宿主 Rust 命令保留 rustc 对应目标的默认 CPU 基线，Darwin/AArch64 使用 Apple Silicon 平台特性，Linux/amd64 使用 x86-64；Scoop backend 的 generic CPU 设置不传给宿主 Cargo 构建，以免移除 Apple 平台依赖所需的 AES／SHA2 等特性。

OpenSSL 的 Darwin/AArch64 构建也保留 Apple Clang 的平台特性，不传 `-mcpu=generic`；x86-64 仍显式使用对应 CPU 基线。Windows 打包在 MSVC 开发环境中运行，Rust build script／proc macro 的 linker 使用 `VCToolsInstallDir` 下的 x64 `link.exe`，避免 Git／MSYS 的同名工具。Linux 收集共享库时保留已有 `LD_LIBRARY_PATH`，同时优先查找选定 LLVM 的库；随包 Python 等依赖仍复制进发行包并改写为相对加载路径。

`scoop-codec-generator`、`scoop-cli-generator` 和 `scoop-db-generator` 随 `scoopc` 安装在宿主工具链的 `bin/` 下。开发时用 `cargo build -p scoop-generators --bins` 将它们构建到同一 profile 的工具目录。使用 `@GenerateWith("scoop.db", …)` 的 Cone 需要引入提供 `scoop.db.row` 的数据库库。[数据库行映射用法](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.db)

五个命令（`scoop`、`scoopc`、`scoop-link`、`scoop-lsp`、`scoop-pm`）的 `--version` 显示相同发行版本与源码 revision。开发构建使用 [Cargo 工作区](../Cargo.toml)的版本和当前 Git revision。发行构建显式设置 `SCOOP_RELEASE_VERSION` 与 `SCOOP_SOURCE_REVISION`，不在运行时读取 Git 或发行清单。

Windows 安装包将主驱动命名为 `sco.exe`，其版本信息使用 `sco`；其他可执行程序保持原名，macOS／Linux 仍用 `scoop`。Cargo package 和内部输出名继续为 `scoop`／`scoop.exe`，`package_toolchain.py` 组装时只重命名 Windows 主驱动。维护脚本的 `--scoop` 接受实际路径：开发构建可传 `.../release/scoop.exe`，安装包验证传 `.../bin/sco.exe`；外部命令仍以 `scoop-` 开头。

`build_llvm.py` 从[对应版本的 LLVM 上游源码与补丁](../sysroot/vendor/llvm-project) 构建宿主 LLVM／Clang 动态库，仅启用 AArch64／X86 后端，并安装 Rust／LLDB 构建所需的 llvm-config、头文件、Clang resources 和 CMake 资料，以及 Clang／Clang++／clang-cl、LLD、LLVM 归档／资源工具和 dsymutil、llvm-objcopy、llvm-strip、llvm-symbolizer、llvm-nm、llvm-readobj。安装的 llc 供后端正确性 fixture 使用，确保测试与编译器使用同一套 LLVM 补丁。版本信息使用固定的上游版本，不附加源码解包目录上层仓库的 Git revision。关闭未使用的压缩、XML、编辑器、HTTP 和插件依赖，不移除 GC／EH 或 statepoint 后端。默认工作位置为 `tmp/llvm/<host>`，可用 `--source`、`--build-dir`、`--prefix` 选择其他位置。

Windows RC 构建使用 LLVM 22.1 的 `llvm-windres` 和 `llvm-cvtres`；前者是 LLVM RC 的 windres 入口，用于明确选择目标 Clang 预处理器并取得头文件依赖。默认从已选 Clang 的相邻目录查找，再检查所选 native prefix 的 `bin` 和 PATH，只有实际声明 RC 且需要更新时才调用。`build_llvm.py` 安装这两个工具，外部工具也必须可在宿主执行。

在 Darwin／Linux 开发树中使用此 SDK 时，将 `LLVM_SYS_221_PREFIX` 指向安装根，并为 Cargo 设置同一目录的动态库搜索路径，例如 `RUSTFLAGS="-C link-arg=-Wl,-rpath,${LLVM_SYS_221_PREFIX}/lib"`。发行脚本已使用相同配置；仅设置编译期 prefix 不能保证运行时加载该 LLVM。更新 LLVM 后重新构建 Scoop 命令并准备系统库，fixture 的 `--llc` 也选择此 SDK 的工具。

Darwin 的 `scoop` 与 `scoop-link` 最终链接使用已打包的 `libexec/llvm/bin/lld -flavor darwin`，包含 C++ 依赖时同样直接调用 LLD；无需新增 `ld64.lld` 别名。开发树没有随包 LLD 时，依次使用 `LLVM_SYS_221_PREFIX/bin/lld` 或 PATH 中的 `lld`，也可通过 `--linker /path/to/lld` 显式选择。Apple Clang 继续承担 native 编译及 SDK 选择；最终链接不回退到系统 ld。更换链接器不消除 compact unwind 的 personality 数量限制。

Linux／macOS 交叉编译 Microsoft target 使用配套宿主 Clang 和显式 `msvc.toml` 开发资源，布局见 [Windows 设计](../docs/windows-targets/DESIGN.md#22-安装布局与选择)。大小写敏感文件系统需要 SDK 文件可按源码的实际 include 拼写和链接库名定位；可在维护准备时为 `Windows.h`／`windows.h` 等差异补齐符号链接。Windows 上准备的 runtime schema 7 索引及相邻对象可直接传到其他宿主，配套 `.slib` 无需重编。

Windows x64 宿主使用 LLVM-MinGW `20260616` 的 UCRT 环境与支持 UTF-8 build file 的 Ninja（1.11+，`ninja -t wincodepage` 输出 UTF-8），以 `--cc`、`--cxx` 分别选择该 prefix 中的 `clang.exe`、`clang++.exe`。脚本安装 `.exe`、LLVM／Clang DLL 与 import library，并将其 C++／unwind DLL 放在同一 `bin`；Rust 编译使用 `x86_64-pc-windows-gnullvm` 与安装根的 `LLVM_SYS_221_PREFIX`。这些是宿主开发工具，与应用 target 的 Microsoft／MinGW、MSVCRT／UCRT 选择独立。首次完整构建包括 Clang／LLD；重复执行只在输入更新或所需输出缺失时构建。

Linux ARM64 的线程局部变量使用 DWARF TLS 地址操作。配套 SDK 回移了 LLVM 与 LLD 的 AArch64 TLS 调试修复，在最终链接时写入符号在模块 TLS 模板中的偏移。使用仓库打包的工具或把 `LLVM_SYS_221_PREFIX` 指向这一 SDK。

完整调试信息会为合并到异常处理分支的局部变量生成位置记录。异常入口补丁确保异常跳转先执行保留这些值所需的指令。未应用补丁的上游 LLVM 可以成功构建程序，但 `catch` 可能读到错误的局部值。脚本也应用 byval 参数调试修正与 dsymutil 重定位修正。

macOS 开发环境中，将 `LLVM_SYS_221_PREFIX` 指向脚本生成的安装目录。SDK 使用 `@rpath` 时，可在构建配套命令前设置 `export RUSTFLAGS="-C link-arg=-Wl,-rpath,$LLVM_SYS_221_PREFIX/lib"`。用 `otool -L target/release/scoopc` 检查依赖路径，使用 `@rpath` 时再用 `otool -l target/release/scoopc` 查看 `LC_RPATH`。构建驱动启动编译子进程时会重建环境，仅在终端设置 `DYLD_LIBRARY_PATH` 无法指定该子进程加载的 LLVM。

发射 Windows target 的宿主 LLVM 必须包含 statepoint 返回地址修正。`build_llvm.py` 在需要构建时通过 Git 将补丁应用到所选外部 source tree，已应用时保留原文件；未变化命中不读取补丁或源码内容。补丁将 stackmap 标签放在 WinEH NOP 之前，保留必要的 EH padding。更新宿主 LLVM 后重新构建配套 Scoop 命令和 Windows 系统库；不复用此前发射的错误 stackmap。

构建期间仅在子进程环境中将显式选择的 compiler 目录放到 PATH 前面，不修改用户全局环境。安装必须包含实际依赖的 `libclang-cpp.dll`，否则 PATH 上的 ESP32 等另一套 Clang DLL 可能被 Windows 加载并导致入口点错误。新构建完成后运行安装目录中的 llvm-config 与 Clang；命中缓存时不重复运行。需要排查当前会话的工具选择时，检查 PATH、`CC`／`CXX`、`CFLAGS`／`CXXFLAGS`、`CPATH`／`LIBRARY_PATH` 和 `LLVM_SYS_221_PREFIX`，不以清空全局配置代替正确安装依赖。

```sh
python3 scripts/build_llvm.py --jobs 6
python3 scripts/build_llvm_unwind.py --target x86_64-unknown-linux-gnu \
  --cc clang-22 --cxx clang++-22
python3 scripts/build_llvm_unwind.py --target x86_64-unknown-linux-musl \
  --cc clang-22 --cxx clang++-22 --musl-include /usr/include/x86_64-linux-musl
```

两个 LLVM 准备脚本在复制输入、补丁、工具探测和 CMake 之前检查输入 metadata 与所需输出；构建后从实际 Make depfile 或 Ninja 依赖记录保存头文件输入，更新时仍由 CMake 的普通增量构建处理。命中只检查保存的输入 metadata 和输出存在，不执行 Ninja 或读回 archive、对象或 LLVM 动态库。libunwind 的三个 Linux 链接模式可按 [M28 说明](https://github.com/scoop-lang/scoop/blob/aa937c52e02120837e78c9a0c8b9572fd318e3a1/docs/milestone28/BUILDING.md) 单独验证。

Windows 使用 `build_windows_unwind.py --target <完整目标> --source <LLVM-source> --cc <目标-Clang> --build-dir E:/scoop-work/unwind/<target>` 准备静态 LLVM libunwind。Microsoft 在 x64 SDK／MSVC 开发环境中使用同目录的 clang-cl 和 `/MD`；两个 LLVM-MinGW 目标使用各自 CRT prefix 的 Clang。脚本在工作目录中复制所需上游源码，Microsoft 配置应用限定为 Clang x64／静态 Level-I SEH 的 CMake 补丁，并保留 C unwind 函数的异常标记，关闭库自身的 C++ 异常／RTTI。头文件与 canonical `lib/libunwind.a` 发布到 `sysroot/lib/<target>/unwind`，可用 `--prefix` 覆盖；普通编译直接使用这些资源。命中更新记录时不复制源码、启动 CMake／Ninja或检查 archive 内容。

先构建配套的 `scoop`、`scoopc`、`scoop-link` 和依赖解析使用的 `scoop-pm`，并用以下维护脚本准备所需目标的 OpenSSL、URL 和压缩后端。ABI 或产物格式更新时，这些命令须使用同一份当前源码构建；仅更新编译器会使旧 package manager 拒绝新产物。Linux 还需要按 `build_llvm_unwind.py --help` 准备同目标的 unwind。然后准备开发 sysroot，例如：

```sh
python3 scripts/build_skia.py --target aarch64-apple-darwin --build-dir ../scoop-work/skia/aarch64-apple-darwin --gn /path/to/gn
python3 scripts/build_compression.py --target aarch64-apple-darwin --build-dir ../scoop-work/compression/aarch64-apple-darwin
python3 scripts/build_pcre2.py --target aarch64-apple-darwin --build-dir ../scoop-work/regex/pcre2-darwin
python3 scripts/prepare_sysroot.py \
  --target aarch64-apple-darwin \
  --scoop "$CARGO_TARGET_DIR/release/scoop" \
  --work-dir "$PWD/tmp/sysroot/aarch64-apple-darwin"
```

ARM64 Linux 宿主默认编译 `aarch64-unknown-linux-gnu`，显式传入 `--target aarch64-unknown-linux-musl` 可构建 musl 程序。两种目标分别准备 LLVM libunwind、OpenSSL（`linux-aarch64`）、文本与其他非图形库，再用同一 triple 运行 `prepare_sysroot.py`。GNU 使用配套的 C 或 C++ driver。musl 使用 C driver，默认静态链接，`--link-mode dynamic` 使用 musl loader。为 ARM64 GNU 和 musl 链接时，C／C++ driver 调用配套 LLVM 的 `ld.lld`。从其他宿主准备目标资源时，用 `--cc` 与 `--native-sysroot` 选择目标编译器、头文件和启动对象。开发命令与依赖解析所用的 `scoop-pm` 须来自同一次构建。[Linux ARM64 移植设计](../docs/linux-arm64/DESIGN.md)

图形目标的 Skia 构建使用仓库固定的 Wuffs 源码提供 GIF 解码，其源码和许可随 Skia vendor 分发。

Windows graphics／GUI 使用相同的 `build_skia.py` 入口。对 Microsoft UCRT、LLVM-MinGW UCRT 和 LLVM-MinGW MSVCRT 分别指定完整 `--target`、独立 `--build-dir`、`--gn` 与对应 `--cc`；Microsoft 使用 clang-cl 及当前 x64 SDK／MSVC 开发环境，toolset 与 SDK 版本取自该环境的 `VCToolsVersion`／`WindowsSDKVersion`，不在发行配置中固定，MinGW 使用所选 CRT prefix 的 clang。输出为 Ganesh D3D12、DirectWrite、段落和内嵌 ICU 数据的静态资源，不需要应用分发旁置 ICU 数据文件。完整 Windows 打包会按同一配置准备并收集这三套 Skia 资源。

Linux GNU 的 GUI 使用 GTK 4／libadwaita，支持 Wayland 和 X11；窗口标题栏、圆角和阴影由 GTK／libadwaita 绘制，内容仍使用 Skia Ganesh GLES，字体使用 Fontconfig／FreeType。需要 GTK 4.18 以上、libadwaita 1.4 以上，以及 EGL、GLES、Fontconfig、FreeType、zlib、X11 和 xkbcommon 开发包。Skia 构建还需要已有的 GN、Ninja、Clang／Clang++、llvm-ar 和 pkg-config。先准备 GTK 开发资源，再使用固定 vendor 源码构建 Skia：

```sh
target="$(uname -m)-unknown-linux-gnu"
python3 scripts/prepare_gtk.py --target "$target" --build-dir "../scoop-work/gtk/$target"
python3 scripts/build_skia.py --target "$target" \
  --build-dir "../scoop-work/skia/$target" --gn /path/to/gn \
  --cc /path/to/llvm/bin/clang --cxx /path/to/llvm/bin/clang++
```

`prepare_gtk.py --development-prefix /path/to/usr` 可选择单独解压的开发包目录；其 pkg-config 路径优先于系统目录，缺少的系统头文件和运行库仍从本机开发环境取得。脚本将头文件和七个链接输入（包括原生输入区域使用的 Cairo）放入目标 sysroot，输入未变化时直接复用。完整打包使用相同入口，`package_toolchain.py --gtk-prefix /path/to/usr` 传递该选择；GNU GUI 组件包含链接输入及许可，程序运行时使用系统安装的 GTK/libadwaita。musl 目标不包含 GUI。

独立的 `scoop.tray` 通过 StatusNotifierItem／DBusMenu 提供 Linux 托盘，额外使用发行版维护的 libdbusmenu-glib 0.4 开发包（Debian／Ubuntu：`libdbusmenu-glib-dev`），不依赖 GTK3。单独执行 `python3 scripts/prepare_tray.py --target "$target" --build-dir "../scoop-work/tray/$target"`；`--development-prefix /path/to/usr` 同样支持解压的开发包。它只准备 `include/tray`、libdbusmenu 链接输入和许可，不改变 `scoop.window` 的依赖。完整打包由 `package_toolchain.py --tray-prefix /path/to/usr` 选择来源。消费托盘的程序运行时需要系统 `libdbusmenu-glib.so.4` 和支持该协议的桌面宿主；未使用托盘的 window／UI 应用无需此额外运行库。注册成功不保证宿主显示了图标，Linux 不提供原生托盘矩形查询。

随后按普通 `prepare_sysroot.py` 流程构建 GUI Cones。Linux 完整打包使用 `--llvm-prefix` 的 Clang 准备 GNU Skia，发行只收集静态库，头文件留在维护 sysroot；运行时动态使用以上系统图形库，musl 目标不包含 GUI。显示后端由 `SCOOP_WINDOW_BACKEND=wayland`／`x11` 选择，默认优先环境中的 Wayland。测试和运行限制见 [Linux GUI 记录](../docs/linux-gui/PROGRESS.md)。

`--sysroot` 默认为仓库的 `sysroot`，`--runtime-root` 默认为仓库的 `runtime`；可显式选择 `--cache-dir`、`--scoopc` 和现有 native 工具参数。维护脚本默认将工作目录放在仓库已忽略的 `tmp` 下，避免占用 HOME 所在磁盘；也可显式指定其他磁盘。构建缓存、中间产物和辅助程序的 Rust target 目录保存在工作目录或显式 `CARGO_TARGET_DIR`，不要选择绝对路径 `/tmp`。目标输出为 `sysroot/lib/<triple>`，公开头文件为 `sysroot/include`。

脚本读取 `src/*/Cone.toml` 的生产依赖确定顺序，逐个执行普通 release library 构建；测试源码不进入发布库，各库的 lock 保存到工作目录的 `locks/`，不写入随包源码。`runtime_builder` 是独立于 Cargo 主 workspace 的脚本内部辅助程序，复用已有的 O2 runtime 编译与索引实现，不安装到发行包的 `bin`。每个目标的四种 runtime 配置各输出 `index.cbor` 和一份 `runtime.a`（Mach-O／ELF）或 `runtime.lib`（COFF）；C 编译的独立对象只留在临时目录，缓存与安装包不保留 `objects/*.o`。准备过程不重新读取归档以核对摘要或复验产物；重复运行使用已有构建记录，输入发生变化时更新对应结果。runtime 与公开头文件先复制完整输出，再替换准备目录；复制失败保留原目录。

`--runtime-only` 只准备公开头文件和四种 runtime 配置，不选择或构建系统 Cone，也不要求 `--scoop`。发行打包现在构建并打包系统 `.slib`，不再使用这个选项；它仅用于只需要 runtime 与头文件的开发场景。

HarmonyOS ARM64 使用独立目标 `aarch64-unknown-linux-ohos`，准备 core / std / test、platform / concurrent / asyncio、cli / json / math / regex、log / log.console、text.backend / idna / charset / url / crypto、compression / http 和四种 runtime。宿主使用配套 LLVM 22，目标数据来自维护者选择的 OHOS Native SDK。`--native-sysroot` 指向 SDK 的 `native/sysroot`，相邻的 `native/llvm` 提供 C++ 头、CRT、compiler-rt、libc++ 和 unwind。开发命令可通过 `LLVM_SYS_221_PREFIX` 选择 LLVM；无需为 hmos 构建单独的 Linux unwind。先准备 Native SDK，再用下列依赖脚本准备该目标的 OpenSSL、PCRE2 和压缩后端，最后准备系统库。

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
python3 scripts/build_openssl.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/openssl
python3 scripts/build_pcre2.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/pcre2
python3 scripts/build_compression.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/compression
python3 scripts/build_skia.py --target aarch64-unknown-linux-ohos --build-dir ../scoop-work/hmos/skia --gn /path/to/gn
```

HMOS 图形库使用固定 Skia、FreeType、HarfBuzz 和内嵌 ICU，以配套 LLVM 22 生成 OHOS ELF 静态资源。`build_skia.py` 同样接受 `--native-sysroot` 和 `--prefix`，在 macOS、Linux、Windows 上均按目标选择 EGL / GLES 与 FreeType，不依赖宿主 GTK / Fontconfig。`scoop.graphics.native.hmos.GLESContext.create()` 提供窗口及离屏目标；系统字体通过 OHOS 的公开目录、别名、字重和语言回退配置加载。图形、文字、SVG、Lucide、窗口、Surface、异步桥、UI / 组件及五套主题共 15 库由 GUI 组件分发，base 仍保持原有的 27 库；完整窗口与 UI 集成见 [UI 移植方案](../docs/harmonyos/UI-PLAN.md)。

这些入口均区分目标与实际宿主，可在 macOS、Linux 或 Windows 上准备 HMOS 资源。C 库通过 `--cc` 或 `LLVM_SYS_221_PREFIX` 使用 LLVM Clang，配合 OHOS sysroot、PIC、原生 TLS 和相邻 LLVM archive 工具；Windows 的 CMake 构建使用 Ninja，OpenSSL 使用 MSYS Perl / Make / shell。OpenSSL 的 `linux-aarch64` 是 ELF 构建规则，实际 compiler target 仍为 OHOS；`libcrypto` 可用不代表 TLS 系统信任已接通。Rust 使用 OHOS target 的 `no_std + alloc` 静态库与 PIC，不复用 Linux musl archive。HTTP/1 与 HTTP/2 协议核心使用普通 Scoop；压缩库保留全部五种公开格式、流与预共享字典功能，Zstd 的未公开训练器通过上游选项关闭。验证与限制见[基础库接入记录](../docs/harmonyos/BASE-LIBRARIES.md)。

普通程序和 `native-app` 使用相同的 `--target`、`--sysroot` 与 `--native-sysroot` 选择。此目标生成动态 PIE 或共享库，系统库由鸿蒙提供；显式 `--link-mode static` 不适用。HMOS asyncio 使用 epoll / eventfd / timerfd；文件和 DNS 复用 managed blocking pool。当前支持压缩、TLS / HTTP transport，GUI 组件提供自绘 UI；process、TTY 和 PTY 保留后续。普通 HAP 网络须声明 `ohos.permission.INTERNET`。设备端验证见 [HMOS 原生验证](../tests/hmos-native-app/README.md)及[asyncio 验证](../docs/harmonyos/ASYNCIO.md)。

维护者可用 `python3 scripts/prepare_hmos.py --native-sdk /path/to/openharmony/native --sysroot ./sysroot` 将所选 SDK 的 ARM64 目标头、CRT、libc、C++、compiler-rt、许可和原始 SDK 清单放入 `lib/aarch64-unknown-linux-ohos/native/`。这一步不构建 Scoop 库，也不复制 SDK 的宿主程序。之后开发准备和普通编译可省略 `--native-sysroot`，从所选 Scoop sysroot 定位目标资源；显式覆盖仍有效。

`build_nghttp2.py` 从 vendor 的固定 1.70.0 tag 归档构建纯静态协议库，保留完整上游核心，不构建应用、工具、测试或文档。使用同一目标部署／CPU 配置；工作目录默认为 `tmp/nghttp2/<triple>`，支持 `--build-dir`、`--prefix`、`--cc`。更新判断先于解包和 CMake，命中不读取或复验 archive。该脚本只供显式 HTTP/2 独立对端测试准备 nghttp2；正常目标准备和发行包不包含它。HTTP/1／HTTP/2 协议后端使用 Scoop，标准 Huffman 表的再生成见 [HTTP 表说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/vendor/http-tables/README.md)。三个 Windows target 使用 Ninja；Microsoft 在 x64 SDK／MSVC 开发环境中使用 clang-cl／cl 和 `/MD`，两个 LLVM-MinGW target 通过 `--cc` 指定其 CRT prefix 的 Clang。可用 `--build-dir E:/scoop-work/nghttp2/<target>` 将构建文件放在另一磁盘。

`build_openssl.py` 使用固定 OpenSSL 3.5.9 的上游构建。Windows 的 Microsoft target 在 x64 SDK／MSVC 开发环境中以 clang-cl／cl、原生 Windows Perl、NASM、NMake 构建 `VC-WIN64A`，使用动态 CRT `/MD`。两个 MinGW target 必须通过 `--cc` 选择各自 CRT prefix 的 Clang，并使用完整的 MSYS Perl、GNU Make 和 Unix shell 构建 `mingw64`；`--perl`、`--make`、`--shell` 可显式指定维护工具。`--jobs` 控制 GNU Make 并发，NMake 串行执行。构建目录可用 `--build-dir E:/scoop-work/openssl-msvc`；目标资源位于 `sysroot/lib/<triple>/openssl`，普通应用无需 Perl／Make／MSYS。输入未变化时在解包和工具调用之前复用；`--rebuild` 可显式重新准备。

文本算法由普通 Scoop Cone `scoop.text.backend`、`scoop.charset` 和 `scoop.idna` 构建，Unicode 数据统一为 18.0.0。维护者用 `python3 sysroot/libraries/base/scripts/generate_text_data.py` 显式转换已固定的本地标准输入；可通过 `--component unicode|encoding|segmenter|width|idna` 只更新所属数据。生成的静态表随 Cone 源码提交，开发准备通过既有系统库构建发布 `.slib`。普通应用不运行生成器，也无需文本 Cargo 构建或独立文本原生归档。采用的标准、参考源码与许可见 [text vendor](https://github.com/scoop-lang/scoop-base-cones/blob/main/vendor/text_backend/README.md)。


`build_compression.py` 使用 CMake 依次准备 Zstandard 1.5.7、zlib-ng 2.3.3 和 Brotli 1.2.0；参数与目录布局同上。只发布静态库和头文件，不构建命令行程序、测试、benchmark 或并行压缩线程池；zlib-ng 保留原生命名前缀和运行时 CPU 检测。内存、同步与异步 API 共用同一个 `scoop.compression` Cone 和同一套后端。Windows 的目标编译器、Ninja、动态 CRT 与 E: 工作目录配置同 nghttp2；zstd 的 C++ 探测使用同一个编译器 prefix。zlib-ng 补丁在 Windows 通过 Git 应用，Unix 使用 patch。所有后端均先检查更新，命中时不启动工具；同一工作目录的并发准备使用已有文件锁串行协调。

`build_pcre2.py` 从固定 PCRE2 10.49 源码准备 `libpcre2-8.a` 和 `include/pcre2.h`，启用 Unicode，只构建 8-bit 静态引擎；桌面启用 JIT，iOS 与 HMOS 显式关闭 JIT；不构建 POSIX wrapper、工具、上游测试或 benchmark。必须显式指定仓库外 `--build-dir`，目标和 C 编译器参数同上。输入未变化且输出存在时直接复用；PCRE2 和 SLJIT 许可随现有 vendor／发行流程收集。该 C 库独立于 Rust 文本后端。 HMOS 使用 `--target aarch64-unknown-linux-ohos`；通过 `--cc` 或 `LLVM_SYS_221_PREFIX` 选择宿主 LLVM 22，`--native-sysroot` 指向 OHOS SDK 的 `sysroot`，缺省为目标 prefix 内的 `native/sysroot`。macOS、Linux 和 Windows 均可使用这一交叉构建入口；Windows 需要 Ninja。

`build_skia.py` 为两个 Darwin 目标准备 `libscoop_skia.a` 和 `include/skia`，使用固定 Skia 及配套 HarfBuzz、Apple Unicode 后端、ICU Bidi 子集与 PNG／JPEG 依赖。需要 GN、Ninja、Xcode 和 Apple Clang；`--gn` 选择已有 GN，`--sdk` 可指定 Xcode SDK 名称，默认 macosx。CPU 与最低部署系统来自发行配置；工作目录和目标资源按其他 native 准备脚本的方式显式选择。发行目标使用 `release.toml` 中的最低部署版本。源码、选项及必要部署补丁见 [vendor 说明](https://github.com/scoop-lang/scoop-ui/blob/main/vendor/skia/README.md)。普通应用只消费预编译 Cone 和资源；完整 Darwin 发行准备同样接受 `package_toolchain.py --gn ...`，发行包含所需静态库及许可，头文件保留在维护 sysroot。

PCRE2 的三个 Windows target 在 Windows 构建，使用原生 Ninja；Microsoft 环境以 `--cc` 选择 clang-cl 或 cl，并在所选 x64 SDK／MSVC 开发环境运行，使用 `/MD`。两个 MinGW target 分别传入对应 CRT 的 LLVM-MinGW `bin/clang.exe`，不能共用另一 CRT 的 prefix。构建目录可放到其他盘，例如 `--build-dir E:/scoop-work/pcre2-msvc`。PCRE2 的生成头和静态 archive 发布到完整 target 的 sysroot 目录，普通 Cone 不执行准备脚本。Windows 构建与脚本测试使用支持 UTF-8 build file 的 Ninja；可用 `ninja -t wincodepage` 确认。

`generate_public_suffix.py` 将 `sysroot/libraries/base/vendor/publicsuffix/public_suffix_list.dat` 的固定 PSL 规则、分区和版本注释生成普通 C 静态数据，供 HTTP Cone 打包。只有维护者更新快照时显式执行；脚本不下载数据，日常构建直接使用提交的 `.inc`。同步保留上游许可和同 revision 的测试向量，运行公共后缀的库测试及正式消费者；分发沿既有 vendor／license 收集路径携带这些资料。

开发 sysroot 准备完成后，设置 `SCOOP_SYSROOT="$PWD/sysroot"`，再运行相关的正式 CLI fixture 和库测试。Cargo 输出目录中的命令也遵守显式参数、环境变量、执行文件所属安装根的选择顺序，不再回退到编译时仓库。普通 build／run／test 和两个 link 命令默认使用目标 runtime 索引；`--runtime-root` 只用于明确需要源码构建的开发请求。准备 sysroot 不要求构建发行 LLVM、压缩归档或运行全套测试。

维护脚本共用 `compiler/target-data/targets.toml` 的目标与宿主事实。CMake 的 Apple 架构名及 C/C++ CPU 参数从所选架构产生，Darwin 不隐含 arm64；OpenSSL Configure 和 Rust 标准库仍选择各自实际需要的 recipe／Rust target。宿主工具默认目标与发行包携带的目标资源分别配置，fixture 的执行能力也不从发行组合推导。

Apple Silicon macOS 上执行 `scoop-install component add ios`，一次安装 iPhone／iPad 真机和 arm64 模拟器的全部 iOS 系统 Cone、UI、原生后端与 runtime。两种目标分别使用对应的 Xcode SDK。组件还包含前台 HTTP 客户端与服务端使用的 OpenSSL、zstd、zlib-ng 和 Brotli 静态库，以及 Unix 文件、终端编解码和行编辑的预编译 Cone。

本地开发 iOS 图形应用时，可用下列命令准备模拟器专用的原生库。Skia 从仓库的固定归档构建，文字后端使用 vendored Rust 依赖。设备资源将目标改为 `aarch64-apple-ios` 并选择单独的工作目录。下例用 rustup 安装目标标准库，已有该标准库时可直接构建。

```sh
rustup target add aarch64-apple-ios-sim
python3 scripts/build_skia.py --target aarch64-apple-ios-sim --build-dir tmp/ios-skia-sim --gn /path/to/gn
```

准备完整的 iOS 开发 sysroot 时，先运行 `build_host.py`，再按发行组件的构建顺序执行 `vendor-base`、`base`、`vendor-gui`、`gui`。四步都传 `--sysroot sysroot` 和同一个 `--target`，模拟器选 `aarch64-apple-ios-sim`，真机选 `aarch64-apple-ios`。其中 `base` 和 `gui` 会编译 `release.toml` 中对应的系统库。用 `package_ios_xcframework.py` 将 iOS `native-app` Mach-O 和 C 头打成宿主可导入的 XCFramework。[iOS native-app 示例](../tests/ios-native-app/README.md)

需要重新配置已有 CMake 构建目录时，若其缓存的 `CMAKE_<LANG>_COMPILER` 与本次选择不同，准备脚本先删除 `CMakeCache.txt` 和 `CMakeFiles`（等同 `cmake --fresh`）；否则 CMake 会自行清空缓存并丢弃脚本传入的其余 `-D` 选项。编译器未变化时仍使用普通增量构建。

## 准备可选 profiling 系统库

将目标对应的 LLVM 22.1 compiler-rt profile archive 传给开发 sysroot 准备脚本。

```sh
python3 scripts/prepare_sysroot.py \
  --target aarch64-apple-darwin --scoop target/debug/scoop \
  --profiling --profile-runtime /path/to/llvm/lib/clang/22/lib/darwin/libclang_rt.profile_osx.a
```

该模式在 `lib/<target>/profiling/instrumented/` 生成 Profiling/full 库，在 `profiling/release/` 生成 Release/full 库；覆盖目标支持的全部系统 Cone，包括 GUI。另在 `profiling/` 下准备四种 runtime 配置及其 `profile.a`。`--runtime-only` 可只准备所选普通或 profiling runtime。native、base、GUI 的第三方资源沿原准备步骤复用，脚本不下载工具或自动生产缺失的 native 依赖。

## 独立构建与打包发行组件

```sh
python3 scripts/checkout_libraries.py
python3 scripts/package_toolchain.py --target aarch64-apple-darwin
python3 scripts/release_smoke.py --dist tmp/dist/scoop-0.1.0-alpha.5 --work-dir tmp/release-smoke
```

`--scope shared` 生产一次 skill 与 VSIX 的 `tooling` 归档。`--scope host` 构建当前 host 的二进制、扩展命令、生成器、公共头及示例，然后为负责的每个 triple 生产一个完整的 `target-<triple>`。示例模板取自固定的库仓库。各目标的日常与 profiling 库构建只使用 Scoop 仓库的两个系统 Cone。维护者准备其他库时仍可显式使用 `build_target.py --part vendor-base/base/vendor-gui/gui` 对应的单个步骤。

`build_target.py --part target-native` 准备目标原生资源；`--part system` 和支持平台的 `--part profiling` 准备 runtime、四库及变体。鸿蒙传 `--hmos-native-sdk`，MinGW 传对应 CRT 的 SDK，Linux musl 传 `--musl-cc` 与 `--musl-include`。Windows 作业使用一个 gnullvm Rust 宿主。MSVC C++ 与 Windows SDK、两套 LLVM-MinGW 前缀分别服务三个目标。

各入口共享 `--version`、`--revision`、`--work-dir`、`--output-dir`。可用 `--llvm-prefix`、`--llvm-source`、`--debugger-prefix` 和 `--vscode-extension` 复用既有构建。用 `--prepared-sysroot` 时目标目录须已有全部必需变体；打包入口使用所选目标与四库生成 API 站点。`package_component.py target --target T --prepared-sysroot PATH` 可单独归档已经准备好文档和库的目标。

正式发行的所有生产作业和合并步骤都传入同一组 `--release-host`。每个作业只构建本机负责的组件，宿主包内的目标说明覆盖本次完整计划。三宿主示例可在每台机器上分别执行打包命令，将各自 `packages-<host>.list` 所列文件和共享 tooling 收集到 `DIST` 后再合并。

```sh
set -- --release-host aarch64-apple-darwin --release-host x86_64-unknown-linux-gnu --release-host x86_64-pc-windows-gnullvm
python3 scripts/package_toolchain.py --scope host "$@"
python3 scripts/package_manifest.py "$@" --output DIST/manifest.toml DIST/manifest-*.toml
```

本机只组装部分目标时使用 `--local` 代替整组 `--release-host`。合并局部清单会保留所有实际提供的 triple。从源码安装若继承其他作业的目标，提供包含全部选中资源的 `--prepared-sysroot`。可以使用配套目标的构建目录，也可把各目标归档解压到同一目录，保留库、SDK 及 `share/licenses/`。缺少该目录时在构建前列出无法本地生产的目标，原安装保持不变。组件字段见[发行索引](../docs/distribution/MANIFEST.md)。

`release_smoke.py` 解包当前宿主、tooling 和清单所列的目标，检查宿主元数据与离线 API。它按宿主选择本地链接、移动平台链接与可执行测试。包中含 MinGW 时，macOS 和 Linux 也检查调用 Windows API 的 x64 PE 及 CRT。追加 `--regex-version 0.1.0` 会从默认 registry 取用该版 `scoop.regex`，验证共享源码、每个目标的 PCRE2 归档以及冻结构建。GitHub 发布工作流把各宿主生成的两种 EXE 送到 Windows 运行。数据库生成器用同一份 `sysroot/libraries/versions.toml` 指定的基础库源码离线测试。发行包随附库由这份清单的 `bundled_cones` 选择，安装测试检查工具链清单中声明的目标库能否找到。

## 从源码更新本地工具链

可以从仓库根目录运行脚本。

```sh
python3 scripts/install_toolchain.py
python3 scripts/install_toolchain.py --install-dir "$HOME/.scoop-dev" --jobs 6
```

默认安装根为 `~/.scoop`。使用支持 schema 3 的配套安装器。默认安装宿主和默认目标，更新时保留所选目标及 tooling。使用 `--target T` 可在本地索引中另外提供可供安装的目标。

`--work-dir`、`--download-dir`、`--llvm-prefix` 和 `--debugger-prefix` 可显式选择资源。未指定时，本地入口复用相邻的 `scoop-dep/downloads`和已准备的 LLVM／LLDB。自动发现的 LLVM SDK 要包含当前宿主打包所需的工具。若候选 SDK 都缺少工具（如 `llvm-profdata`），安装脚本会在所选工作目录构建 LLVM，可复用其中已有的 CMake 对象。Cargo 和 npm 使用调用方的缓存配置。各个本地版本的归档和 manifest 供后续追加组件使用。用 `--skip-docs` 暂缓离线文档入口索引生成，之后用 `scoop-install docs` 补齐。

## GitHub Actions

[CI](../.github/workflows/ci.yml) 在拉取请求和推送到 `main` 时运行。它检查工作流、Rust 格式和 Python 脚本，运行维护脚本与 fixture runner 单测。Windows x64 运行编译器前端、各层 lowering 和 fixture runner 测试。macOS ARM64、Linux x86_64 和 Linux ARM64 在原生宿主上准备补丁版 LLVM、两个系统库和 runtime，运行 Clippy、Rust 工作区测试、core 测试及选定的 CLI fixture。Linux 另准备 GNU 和 musl 的展开库，ARM64 还运行 AAPCS64 参数传递用例。完整 fixture 验收仍按 [runner 说明](../tests/fixture_runner/README.md)单独执行。

[发布工作流](../.github/workflows/release.yml) 仅在推送 `v*` 标签时运行。标签去掉开头的 `v` 后作为打包版本，例如 `v0.1.0-alpha.5` 生成预发布版，`v0.1.0` 生成正式版。工作流从标签提交读取版本和矩阵，直接并行制作共享的编程 skill 和 VSIX 以及四个宿主的工具链和目标包。发版不会再次调用 CI，也不查询 `main` 的 CI 状态。两个 Linux 宿主分别构建并烟测本架构的 GNU 和 musl 目标。独立验收机安装 `musl-tools`，用 `musl-gcc` 编译测试程序，再运行静态程序和动态 PIE。四个宿主全部通过安装烟测、各自生成的两种 MinGW 程序都在 Windows 上运行通过后，发布作业合并并检查归档清单，将组件和 `manifest.toml` 上传至 GitHub Release 草稿，再发布到 R2，最后公开 GitHub Release。

在 Scoop 仓库的 **Settings → Secrets and variables → Actions** 配置以下 R2 设置，名称与安装器仓库一致：

| 类型 | 名称 | 内容 |
| --- | --- | --- |
| Variable | `R2_ACCOUNT_ID` | Cloudflare Account ID |
| Variable | `R2_BUCKET_NAME` | 发布 bucket，现有约定为 `scoop-releases` |
| Secret | `R2_ACCESS_KEY_ID` | 具有该 bucket 对象读写权限的 R2 S3 API Access Key ID |
| Secret | `R2_SECRET_ACCESS_KEY` | 对应的 R2 S3 API Secret Access Key |

发布步骤通过 AWS CLI 使用 `https://<R2_ACCOUNT_ID>.r2.cloudflarestorage.com` 和 region `auto`。`scripts/publish_release.py` 消费已合并的清单，上传同一批归档并生成 `versions/<version>.toml`。发布工作流对稳定版和预发布版都传入 `--latest`，在固定索引上传成功后更新 [`latest.toml`](https://release.scoop-lang.org/latest.toml)。归档路径、索引格式及缓存策略见[发行索引](../docs/distribution/MANIFEST.md#r2-发布入口)。R2 上传失败时保留 GitHub 草稿，重新运行发布作业即可重试。

发布前在仓库的 Actions 变量 `SCOOP_HMOS_NATIVE_SDK` 中填写华为 [Command Line Tools 26.0.0 Release](https://developer.huawei.com/consumer/cn/download/command-line-tools-for-hmos) 的 macOS ARM64 ZIP 下载直链。当前使用 `commandline-tools-mac-arm64-26.0.0.865.zip`，内含 Native SDK `26.0.0.105`。macOS 作业只解压 `command-line-tools/sdk/default/openharmony/native`，为所有宿主准备鸿蒙目标。也可指定构建机上的 native SDK 目录，或以该目录内容为根的 HTTPS 归档。日常 CI 不需要此变量。

## 独立示例命令

`python3 scripts/build_external_command.py scoop-api` 构建无 LLVM 执行依赖的 `scoop-api` 并安装到开发 sysroot 的 `libexec/scoop/commands/`；使用 workspace lockfile，可指定 `--sysroot` 与 `--target-dir`。完整发行流程也包含该命令。API 数据由目标构建使用 `scoop doc` 随同页面生成，查询不触发生成。用法和格式见 [API 查询](../docs/scoop-doc/API.md)。

`python3 scripts/build_external_command.py scoop-pgo` 构建并安装独立 `scoop-pgo`，同样使用 workspace lockfile，接受 `--sysroot` 与 `--target-dir`。正式入口为 `scoop pgo instrument/optimize`，从当前目标包选择训练或反馈库；训练数据与普通构建缓存分开。开发时可用 `--llvm-profdata` 指向配套 LLVM 22.1，完整发行流程会安装该工具。Linux x86_64 GNU 还可用普通 Release 程序配合 perf 采样，Linux 宿主包内的 `llvm-profgen` 负责转换。使用方式见 [PGO 命令](../tooling/scoop-pgo/README.md)。

`python3 scripts/build_scoop_example.py` 仅构建 `tooling/scoop-example` 并将命令安装到开发 sysroot，不调用编译器。它使用独立 Cargo lockfile；新增示例与正文位于 `sysroot/share/scoop/examples`，已有库示例保持原文件。可用 `--sysroot` 安装到另一份配套工具链，用 `--target-dir` 指定构建缓存。完整打包入口自动完成这一步，并复制所有主题材料。内容维护和独立测试见[阅读器说明](../tooling/scoop-example/README.md)。


## 应用打包外部命令

`python3 scripts/build_external_command.py scoop-bundle` 独立构建 `tooling/scoop-bundle` 并安装到开发 sysroot 的 `libexec/scoop/commands/`，不构建 LLVM。`--sysroot` 与 `--target-dir` 分别选择安装位置和构建缓存。完整工具链打包自动包含该命令及其 Rust 依赖许可；应用本身的打包用 `scoop bundle`，配置与示例见 [工具说明](../tooling/scoop-bundle/README.md)。各格式的系统打包工具由维护环境显式准备。

`python3 scripts/build_external_command.py scoop-hmos` 在 macOS、Linux、Windows 构建并安装 `libexec/scoop/commands/scoop-hmos[.exe]`。开发环境设置 `SCOOP_EXECUTABLE`、`SCOOP_SYSROOT`、配套的 `LLVM_SYS_221_PREFIX` 和 `SCOOP_HMOS_HOME` 后，用 `scoop hmos new hello --group dev.example` 创建最小 ArkTS / NAPI / Scoop 动态库工程；Windows 对应 `sco hmos`。构建、HDC 运行、IDE 配置和 SDK 路径限制见 [工具说明](../tooling/scoop-hmos/README.md)。生成项目无需 SDK，构建前须显式准备正式 hmos target 的基础库和 native SDK。 `new --template ui` 生成 Scoop 自绘控件宿主，还需同目标 GUI 组件；UI 库共 15 个，base 保持 27 个，原生资源不混用 Linux target。

macOS 上运行 `python3 scripts/build_external_command.py scoop-ios` 可将 iOS 项目工具安装到开发 sysroot 的 `libexec/scoop/commands/`，也可用 `--sysroot` 选择安装位置、`--target-dir` 复用 Cargo 构建目录。开发布局中先设置 `SCOOP_EXECUTABLE="$PWD/target/release/scoop"`、`SCOOP_SYSROOT="$PWD/sysroot"` 和配套的 `LLVM_SYS_221_PREFIX`，再通过 `"$SCOOP_EXECUTABLE" ios new counter --group dev.example` 创建项目。标准安装由 macOS 宿主包提供配套命令。[iOS 应用工程设计](../docs/scoop-ios/DESIGN.md)

## 调试器发行资源

`package_toolchain.py` 在 LLVM／Clang SDK 后调用 `build_lldb.py`，两者使用发行配置指定的同一 LLVM 版本，
启用 Python，构建 lldb、lldb-dap、lldb-argdumper 和 debugserver／lldb-server。
Darwin 开发安装在 CMake 调整加载路径后重新签名 debugserver，并保留调试 entitlements。
源码兼容修补保留 Scoop 的 DW_AT_name 与精确 linkage identity，将同源文件的独立编译单元全局量放回当前栈帧，并支持在 Linux amd64 和 ARM64 静态程序中定位当前线程的 TLS。llvm-sources 包内附有此补丁。
可用 `--debugger-prefix` 复用匹配的已构建调试器，`--debugger-python` 指定构建时所用 Python；
只有 LLVM SDK 时仍正常构建 LLDB，要求 SDK 包含 Clang headers／CMake targets／clang-cpp、构建用 `llvm-tblgen` 以及 TableGen／Support／Demangle／Debuginfod 静态库；`build_llvm.py` 会安装这些资源。
Linux 构建的 LLDB 安装 RUNPATH 同时包含所选 Python 的 `LIBDIR`；复用既有 LLDB 时，打包也会从选定 Python 查询该目录以收集 libpython。共享库复制后改写为相对路径，附带解释器与其他 ELF 命令统一使用 Scoop 宿主命令的系统 loader，不保留 Homebrew 的绝对 interpreter 路径。

`package_debugger.py` 收集匹配的 Python 标准库、原生模块和解释器，排除用户 site-packages、
测试、Tk／IDLE 与 pip；包中不依赖用户 Python。Python 许可证随包保留，安装中缺失时可用
`--python-license` 明确提供。所有实际非系统动态依赖统一收集并改为相对加载路径；
Darwin 对最终文件重新签名，保留 debugserver 的 entitlements。
发行包公开 `bin` 中的 LLVM／LLDB 命令统一带 `scoop-` 前缀，不保留无前缀别名；例如 `scoop-lldb`、`scoop-lldb-dap`、`scoop-dsymutil` 与 `scoop-llvm-symbolizer`。构建 SDK 和安装根内私有 `libexec` 目录保留上游命名。
`bin/scoop-lldb` 和 `bin/scoop-lldb-dap` 通过相对安装根设置 Python 与 helper 路径，`scoop-lldb` 自动加载 formatter。
Windows 对应的入口是 `bin/scoop-lldb.exe` 和 `bin/scoop-lldb-dap.exe`，由原生启动程序设置随包 Python 路径，保留 Unicode 参数、标准流与子进程退出码；无需 POSIX shell。Windows LLDB 与宿主 LLVM 使用同一个 LLVM-MinGW UCRT C/C++ 工具链，独立运行 `build_lldb.py` 时以 `--cc`／`--cxx` 指定它。维护构建需 SWIG 4、Python 开发文件和 Ninja；应用使用发行包无需这些构建工具。

随包 LLDB 优先使用 PE 的匹配 PDB，避免 LLVM-MinGW CRT 的 DWARF 遮蔽 Scoop 程序的调试信息；没有匹配 PDB 时保留 DWARF 回退。相关修正在 `patches/lldb-scoop-source-names.patch`，与源码名称、类型布局和线程 TLS 修正一起应用。

Linux ARM64 glibc 的动态 TLS 查找从当前线程的 TPIDR_EL0 取得 DTV 指针，再按模块 ID 查表。配套调试器采用了 [LLVM 的 ARM TLS 修复](https://github.com/llvm/llvm-project/commit/a4d786630c4757ce91aef65fc2744fbde650632d) 在 AArch64 上的取址规则。

本地调试器专项验证使用启用 Python 的真实 LLDB 构建：将打包目录移动到含空格的路径，
以仅保留系统 PATH 的环境启动 LLDB，验证 formatter、Python 标准模块和动态库加载。
未移走或隐藏原工具；通过 dyld 加载记录确认没有引用原 Homebrew／构建目录的私有动态库。
Linux 的同类检查还包括 ELF loader 记录、GNU／musl 实际 DAP 会话及静态 TLS；可重复入口见[调试器验收说明](../tooling/vscode-scoop/test/debugger/README.md)，本轮结果见[实施记录](../docs/debugging/IMPLEMENTATION.md)。

发行完成后输出 `packages-<host>.list`，只列出本次成功生成的组件文件名。Release workflow 据此准备上传目录，避免重复构建时把已退役的旧组件重新发布。

发行 base／GUI 包不复制第三方开发头、源码或完整工具链；runtime 的 index.cbor 和 objects/*.o 必须成组保留，Linux GUI 继续包含实际链接用共享库。最终链接默认从 bin 读取公共 unwind 头，从所选 sysroot 读取目标 libunwind.a；显式 --unwind-prefix 和 runtime 源码准备仍使用各自完整维护 prefix。

发行目录同时包含 `manifest.toml`、本宿主 `manifest-<host>.toml` 与 `manifest-shared.toml`。本地 manifest 只选择本次实际生产的目标；非 HMOS 生产者须与同一发行的生产者片段及归档合并，才能安装 HMOS。CI 合并各宿主片段及一份全局片段后，将同一 HMOS base / GUI / native 组件登记到全部已收集宿主；缺少公共目标资源时报错。格式与发布规则见 [发行索引 schema 1](../docs/distribution/MANIFEST.md)。
