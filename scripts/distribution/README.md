# Scoop 工具包

Windows 的主驱动名为 `sco.exe`，在 PowerShell 中使用 `sco --version`、`sco run main.scoop`、`sco pm` 和 `sco example`。macOS／Linux 仍使用 `scoop`；下文示例中的 `scoop` 在 Windows 上替换为 `sco`。其余程序名不变：`scoopc.exe`、`scoop-link.exe`、`scoop-lsp.exe`、`scoop-pm.exe` 以及 `commands/scoop-example.exe`。Windows 工具包不提供 `scoop.exe` 别名，避免与同名包管理器冲突。

发行按组件分包：每个 release 提供每宿主的 `scoop-<version>-bin-<host>.tar.xz`、全局一份的 `scoop-<version>-sources.tar.xz`，以及每个桌面目标的 `scoop-<version>-lib-base-<target>.tar.xz`（非 GUI 系统库与 runtime）和 `scoop-<version>-lib-gui-<target>.tar.xz`（`scoop.window`、`scoop.graphics`、`scoop.ui` 等 GUI 系统库及 Skia 等 native 库）。不开发 GUI 程序时可以只安装 lib-base 包；lib-gui 包须与同目标的 lib-base 包一起安装。各归档直接包含安装根内容，将同一版本的组件归档解压到同一安装根（默认 `~/.scoop`）即为完整安装，再运行 post-install 生成离线 API 文档，最后把 `~/.scoop/bin` 加入 PATH。同一 release 的包按相同版本号成组安装，不跨版本混装；bin 包包含所需 LLVM／LLDB 工具、Python 和动态依赖；完整开发 SDK 不进入运行包。macOS／Linux 可以使用官网安装脚本自动完成：

Apple Silicon macOS 的可选 `scoop-<version>-ios.tar.xz` 同时提供设备与模拟器的系统库、UI、配套原生静态库和四种 runtime。使用 `scoop-install component add ios` 追加，首次安装也可用 `scoop-install toolchain install latest --component ios`。


```sh
curl -fsSL https://scoop-lang.org/install.sh | sh
```

脚本默认读取[最新组件索引](https://release.scoop-lang.org/latest.txt)；指定 release 目录可用 `curl -fsSL https://scoop-lang.org/install.sh | sh -s -- --release 2026-11-09`。手动安装时，按索引下载所选平台的组件，或从 [GitHub Releases](https://github.com/scoop-lang/scoop/releases) 的同一 release 下载对应归档，再执行以下命令；将归档文件名替换为实际版本、宿主平台与所选目标：

```sh
mkdir -p "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-bin-aarch64-apple-darwin.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-sources.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-lib-base-aarch64-apple-darwin.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-lib-gui-aarch64-apple-darwin.tar.xz -C "$HOME/.scoop"
sh "$HOME/.scoop/post-install.sh"
export PATH="$HOME/.scoop/bin:$PATH"
cat "$HOME/.scoop/VERSION"
scoop --version
```

各组件归档内没有额外的版本目录、`.scoop` 或 `sysroot` 层，无需 `--strip-components`。五个命令通过实际执行文件定位相邻资源，也支持正常软链接启动。也可解压到其他安装根；移动整个目录后可以直接继续使用。追加目标时解压对应的 `scoop-<version>-lib-base-<target>.tar.xz`，Windows MinGW 目标还需同目标的 `native-<target>`，需要 GUI 时加上 `lib-gui-<target>`，然后为该目标重跑 post-install。之后追加 lib-gui 包同样重跑 post-install 即可补齐 GUI 库文档。

在 Apple Silicon Mac 上运行 `scoop-install component add ios`，即可为真机 `aarch64-apple-ios` 和模拟器 `aarch64-apple-ios-sim` 安装系统库、UI、主题及 runtime。用 `scoop ios new counter --group dev.example` 创建 Liquid Glass 计数器，打开生成的 `ios/App.xcodeproj` 运行，或用 `scoop ios run --simulator <UDID>` 安装并启动。用 `scoop ios generate` 更新已有工程。真机在项目 xcconfig 中选择开发团队和可用的 Bundle ID 后使用 `--device <UDID>`。

鸿蒙 ARM64 使用 `scoop-install target add aarch64-unknown-linux-ohos` 安装同版本的 `lib-base` 和 `native`；macOS、Linux、Windows 共用目标资源，各自使用本宿主的 LLVM 和 `commands/scoop-hmos`。手动安装需同时解压 `lib-base-aarch64-unknown-linux-ohos` 与 `native-aarch64-unknown-linux-ohos`，然后用 post-install 的 `--target aarch64-unknown-linux-ohos` 生成文档。首批提供 core / std / test 和 runtime，普通原生产物编译不要求另装完整鸿蒙 SDK。完整 HAP 构建还需要本宿主的 Command Line Tools，设置 `SCOOP_HMOS_HOME` 后用 `scoop hmos new hello --group dev.example` 创建 ArkTS / NAPI 外壳与 Scoop 动态库工程；Windows 对应 `sco hmos`。签名、SDK 配置和当前路径限制见[工具说明](https://github.com/scoop-lang/scoop/blob/main/tooling/scoop-hmos/README.md)。

Windows 在 PowerShell 中解压各组件归档并运行 post-install（默认目标为 MSVC UCRT），然后将安装根的 `bin` 加入用户 PATH：

```powershell
New-Item -ItemType Directory -Force "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-bin-x86_64-pc-windows-gnullvm.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-sources.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-lib-base-x86_64-pc-windows-msvc-ucrt.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-lib-gui-x86_64-pc-windows-msvc-ucrt.tar.xz -C "$HOME/.scoop"
& "$HOME/.scoop/post-install.ps1"
```

例如，向已有 Windows 安装追加 MinGW UCRT 目标：

```powershell
tar -xJf scoop-0.0.0-dev-lib-base-x86_64-w64-windows-llvm-mingw-ucrt.tar.xz -C "$HOME/.scoop"
tar -xJf scoop-0.0.0-dev-native-x86_64-w64-windows-llvm-mingw-ucrt.tar.xz -C "$HOME/.scoop"
& "$HOME/.scoop/post-install.ps1" --target x86_64-w64-windows-llvm-mingw-ucrt
```

post-install 使用 POSIX shell／PowerShell 直接调用随包编译器，只为已安装的目标生成离线 API 文档，不再构建系统库。LLDB 所需的配套 Python 仍随 bin 包提供，无需另装解释器。默认只处理宿主默认目标；用 `--target <triple>` 处理另一目标，或用 `--all-targets` 处理全部已安装的目标（未安装的目标跳过并提示）。所选目标的 `lib/<target>/` 未安装（缺少系统 `.slib`）时报错，并提示安装对应的 `scoop-<version>-lib-base-<target>.tar.xz`；GUI 库文档只在已安装 lib-gui 包时生成。支持 `--target`、`--all-targets`、`--jobs` 和 `--work-dir`；普通工作目录为安装根的 `build/post-install`。修正文档错误后可以重试；已有缓存按输入变化复用。

使用 `scoop-install` 切换版本时，默认和显式 `--cache-dir` 都按明确工具链发行身份选择独立目录；无需清理其他版本的缓存。目录内继续跟踪实际源码、有效清单配置和依赖产物，不监控工具文件或 SDK 状态。

安装根的 `VERSION` 随 bin 包提供，第一行为发行版本，随后记录源码 revision 与宿主平台。`scoop --version`、`scoopc --version`、`scoop-link --version`、`scoop-lsp --version`、`scoop-pm --version` 显示同一份发行版本和源码 revision。`share/scoop/toolchain.toml` 列出宿主、默认目标、各目标的有序内置 Cone 清单、native 版本、VSIX 和编程 skill 路径；`share/scoop/install/targets.list` 列出本 release 为该 host 提供的目标（默认目标在首行），`<target>.list` 与 `<target>.gui.list` 分别保存该目标非 GUI 与 GUI Cone 的顺序，供 post-install 读取。普通命令不把它作为启动验证清单。

Darwin/AArch64 包要求声明版本的 macOS、Xcode 或 Command Line Tools、Apple Clang、macOS SDK 和系统 linker。Linux/GNU 的 amd64 和 ARM64 宿主包默认使用 bin 组件中的 Clang／clang++，可用 `--cc`／`--cxx` 覆盖。GNU 目标需要声明版本的 glibc、GCC runtime、GNU C++ 标准库与系统开发文件。amd64 通过 driver 调用系统 GNU ld，ARM64 的 GNU 和 musl 目标调用 bin 组件内的配套 LLD。Linux GUI（按机器安装 `lib-gui-x86_64-unknown-linux-gnu` 或 `lib-gui-aarch64-unknown-linux-gnu`）另需 GTK 4.18 或更新版本、libadwaita 1.4 或更新版本及其运行库；只安装 lib-base 包时无需 GTK。musl 目标没有 GUI Cone，只发行 lib-base 包。生成 musl 程序还需要 musl-gcc 与匹配的 musl 开发文件。GNU 宿主工具不承诺在纯 musl 系统运行；musl C++ 不在当前范围。

Windows x64 发行的最低版本以 `toolchain.toml` 为准：bin 组件包包含宿主 Clang／LLD／RC 工具，三个 Windows target 各自的 lib-base／lib-gui 组件包包含该目标的预编译系统库、native 库与 runtime，两个 MinGW 目标分别另有 native-<target> 包，保存该 CRT 的配置头与机器库；公共 MinGW／libc++ 头随 bin 提供一次。默认 MSVC UCRT 目标需要本机 C++ Build Tools 和 Windows SDK，或显式 `--native-sysroot` 所指的 `msvc.toml`；不要求完整 Visual Studio IDE。两个 MinGW 目标同时解压对应的 lib-base 和 native 组件包后使用随包资源，例如 `sco run --target x86_64-w64-windows-llvm-mingw-ucrt main.scoop`。应用开发不需要维护构建使用的 Rust、CMake、Perl 或 MSYS。native MSVC C++ 应用按实际依赖部署 VCRuntime／MSVC STL DLL。

Windows 应用可在 `Cone.toml` 中选择 GUI 子系统并嵌入资源：

```toml
[windows]
subsystem = "gui"
rc = "app.rc"
```

`subsystem` 可为 `console` 或 `gui`，缺省为 `console`；`rc` 是可选的、相对 Cone 根目录的资源脚本路径。构建使用所选 Windows toolchain 的资源编译器，随包工具可直接使用，也可采用外部工具链提供的编译器。

内置库以预编译 release `.slib` 随 `lib-base-<target>`／`lib-gui-<target>` 组件包交付；debug 和 release 应用都直接使用 `~/.scoop/lib/<target-triple>/*.slib`，当前应用需要的泛型实例仍正常生成。空缓存也不触发系统库重编。普通 build、run、test 和 link 不重新编译内置 Cone 或 runtime；post-install 只生成文档，新增目标须解压对应 lib 组件包，MinGW 同时解压对应 native 包，再执行 post-install。应用构建缓存和输出写到各自正常位置，日常编译不要求安装目录可写。显式 `--sysroot` 或环境变量 `SCOOP_SYSROOT` 选择目标库与 Scoop 资源根；宿主 LLVM 工具及其公共头仍从实际执行文件所属安装根定位。使用普通安装时不需要设置这两项。

包管理器位于 `bin/scoop-pm`，可通过 `scoop pm` 调用。普通 `build/run` 在没有 `Cone.lock` 时自动解析依赖并创建 lock；`--locked` 要求已有匹配选择，`--frozen` 同时禁止联网。workspace 成员可用 `-p group:name` 或 `--workspace` 选择。

Git 和静态 registry 的源码默认共享在 `~/.scoop/packages/`，可用 `SCOOP_PACKAGE_CACHE_DIR` 或命令选项指定位置。PM 只按索引选中版本下载源码，构建输出仍留在项目 target 与构建缓存中。编辑器消费已有 lock；缺少输入时显式运行 `scoop pm resolve` 或 `scoop pm fetch`。当前发行提供 registry 读取/下载，源码打包与 publish 流程另行实施。

安装根的 `commands/` 用于外部子命令，包中提供 `scoop-example`。放入其他宿主可执行程序 `commands/scoop-somecommand` 后，运行 `scoop somecommand <args>` 即可调用它。内置子命令优先；外部子命令之后的所有参数（包括 `--help` 和 `--`）原样传递，Scoop 自身的选项应放在子命令之前，例如 `scoop --sysroot /path/to/scoop somecommand --help`。程序继承当前目录、环境和标准输入输出，退出码及终止信号保持。

`scoop example` 离线提供 24 个入门、语言、集合、文件、JSON、异步 HTTP、命令行和测试主题：

```sh
scoop example --list
scoop example --search "JSON 序列化"
scoop example language/option
scoop example http/get --format source --file client.scoop
scoop example json/typed --format json
```

默认输出完整程序、运行条件、操作步骤、预期结果和关键规则。把显示文件保存到可写目录后按说明运行；example 本身只读取材料。新示例和正文位于 `share/scoop/examples`，复用的库示例仍在 `src/`。指定其他安装根查询时，后续运行也使用同一 `--sysroot`。

面向 AI 的编程 skill 位于安装根的 [`tooling/scoop-programming/SKILL.md`](../../tooling/scoop-programming/SKILL.md)。它指导 AI 查询示例与库 API、正确处理语言差异和 Cone 依赖，并使用 fmt/check/test/build/run 验证程序。可向 AI 提供该文件，或按所用工具的方式自行添加整个 `scoop-programming/` 目录，保留 `references/` 与 `agents/`。工具包只分发这些文件，不自动安装、注册 skill 或修改 AI 工具的配置。

VS Code 扩展位于 `tooling/scoop-language-support-<extension-version>.vsix`，内含语法高亮、折叠和缩进所需代码及 WASM。在 VS Code 中选择“从 VSIX 安装”，或运行：

```sh
code --install-extension "$HOME"/.scoop/tooling/scoop-language-support-*.vsix
```

安装后使用扩展无需 Node.js、npm 或 WASM 构建工具。扩展默认启动 `~/.scoop/bin/scoop-lsp --stdio`，提供诊断、补全、签名、导航、符号、引用、重命名和快速修复；高亮、折叠与缩进由 Tree-sitter 提供。安装到其他位置时，在 VS Code 设置 `scoop.server.path` 为该安装根的 `bin/scoop-lsp` 绝对路径。`scoop.sysroot` 默认沿用服务器安装布局；工作区需受信任才能启动语言服务器。可用命令面板的 `Scoop: Restart Language Server` 重启，或 `Scoop: Show Language Server Output` 查看日志。

```sh
scoop run hello.scoop
scoop build my-cone --release
scoop test my-cone
scoop fmt my-cone
scoop fmt my-cone --check
scoop check my-cone
scoop check my-cone --tests
```

在 x86_64 或 ARM64 的 Linux GNU 宿主上，安装同架构的 musl 目标资源并准备 musl C 开发环境后，可以选择链接模式。

```sh
musl_target="$(uname -m)-unknown-linux-musl"
scoop build my-cone --release --target "$musl_target"
scoop build my-cone --release --target "$musl_target" --link-mode dynamic
```

第一条构建命令生成静态可执行文件。第二条生成动态 PIE，运行机器需要同架构的 musl 加载器及程序依赖的动态库。ARM64 的加载器路径为 `/lib/ld-musl-aarch64.so.1`。

非 core 库仍须在 `Cone.toml` 声明普通依赖；包中存在某个库不会自动导入它。默认 `sources` 组件保留内置 Cone、胶水、头与资源，支持 LSP 导航；按需的 `vendor` 组件保存上游源码和构建补丁，普通应用无需下载。显式 source／artifact 依赖和 `--sysroot` 可选用另一组兼容资源；`--runtime-root` 明确请求从另行提供的 runtime 源码构建。

`scoop fmt` 默认格式化当前 Cone 的生产、测试及各平台声明的源码，也接受多个 Cone 或显式 `.scoop` 文件。默认写回变化文件；`--check` 只检查格式，有差异时退出 1，可用于 CI。语法错误文件保留原文，其他已选文件继续处理。

`scoop check` 默认检查当前 Cone 的生产源码，也接受一个 Cone 或 single-file 输入。检查完成完整前端语义及必要的 generator，不生成根 Cone 的机器产物或执行程序；源码依赖需要更新时仍正常构建。`--tests` 选择测试用途，包含生产与测试源码，但不验证生产 main；CI 可分别运行默认检查与 `--tests`。两命令均支持 `--message-format json`，完整选项可用各自的 `--help` 查看。

post-install 同时生成所选目标的文档。用浏览器打开安装根的 `docs/index.html`，选择已经准备的目标，即可浏览全部内置库的 API、说明和源码。API 页面之间使用相对链接，搜索及库内资源均在本地，无需联网或启动服务器；设计与维护文档链接到本次源码版本的 GitHub 页面。追加准备其他目标会追加相应站点；源码直接嵌入 HTML，移动完整安装目录后仍可阅读。

自己的 Cone 可用 `scoop doc my-cone` 生成离线文档；多个 Cone 可同时作为参数传入。`--no-deps` 只展示显式选择的根，`--deny-doc-warnings` 将文档 warning 作为生成失败处理。只有预编译产物的依赖仍可参与类型检查；没有可用源码文本时不生成源码展示部分，`.slib` 不包含完整源码。

使用统一 HTTP client 时，在应用的 `Cone.toml` 中声明：

```toml
[dependencies]
"scoop:scoop.http.client" = "0.1.0"
```

完整的 client 入门程序及其直接依赖见安装目录中的 `src/scoop.http.client/README.md`；压缩内存操作、同步文件流和异步流示例见 `src/scoop.compression/README.md`。

`scoop.idna`、`scoop.url`、`scoop.charset` 和 `scoop.compression` 也可分别作为普通依赖使用。IDNA 和 NFC 使用 Rust ICU4X，不要求 ICU4C 或 C++；URL、文本和压缩所需的 native 静态库、头文件、源码与许可已经随工具包提供。压缩的同步与异步流共用一个 Cone。

`scoop.regex` 提供 PCRE2 原生模式语法，使用独立的 PCRE2-8 C 静态库。各发行目标的 archive、头文件与许可已随包提供，应用无需另行安装 PCRE2 或 Rust。查询、替换、分割、Unicode 标量索引和 close/use 的说明见 `src/scoop.regex/README.md`。

Darwin 默认最低版本由发行配置确定；`MACOSX_DEPLOYMENT_TARGET` 可显式选择兼容的部署版本。默认 runtime 的最低要求不能高于所选版本。较老系统的支持必须另经实际验证，不能通过降低此变量得到保证。

官网脚本升级时下载新版组件包并替换工具、系统源码、native 库、runtime 和文档目录，重新执行 post-install；保留 `packages` 下载缓存、`build` 工作结果和用户添加的外部命令。其他目标需要解压对应的新版 lib 组件包。手动升级可先备份旧安装，再将新版组件包解压到新目录并执行 post-install，避免旧 `.slib` 残留；无需删除整个用户缓存。第三方许可见 `../licenses/README.md`；Scoop 自身的许可状态也列在该文件中，应以维护者确定的项目许可为准。


工具包包含 Python-enabled LLVM 22 的 `scoop-lldb` 和 `scoop-lldb-dap`，以及 Python 和平台 helper。
公开 `bin` 中的 LLVM 工具均加 `scoop-` 前缀：`scoop-dsymutil`、`scoop-llvm-objcopy`、`scoop-llvm-strip`、`scoop-llvm-symbolizer`、`scoop-llvm-nm` 和 `scoop-llvm-readobj`；Windows 附加 `.exe`。该目录不提供无前缀别名，可与其他 LLVM 安装共存于 PATH。
使用 `scoop build --debug-info full`（Windows 为 `sco build`）后可运行 `scoop-lldb <program>`；调试文件跟随 executable 发布，
Darwin 使用 `.dSYM`，Linux 使用 `.debug`，Windows 使用 `.pdb`。debug 默认 full，release 默认 none；release 也可显式 full。
LLDB 自动导入只读 Scoop formatter，提供 String、数组和当前 enum 变体的展示。

在 VS Code 中按 F5 选择 Scoop，或执行 `Scoop: Debug Current File`，扩展可自动构建并启动调试。
`build.tests: true` 调试 Cone 测试，`build.filter` 选择测试名称；`program` 配合 `build: false` 调试已有产物。
`request: "attach"` 配合 `pid` 附加现有进程。移动到其他安装根时同时设置
`scoop.debug.adapterPath` 和 `scoop.debug.compilerPath`。源码映射使用
`sourceMap: [["/original/root", "/local/root"]]`。完整 Scoop 表达式求值和协程逻辑栈不在本版范围。

`scoop build/run/test --enable-stack-trace[=true|false]` 控制异常与 trap 的栈诊断，debug 默认开启、
release 默认关闭；仅消费产物的 `scoop link`／`scoop-link` 默认关闭，可显式开启。这个链接开关
与 `--debug-info` 独立：发布程序可用 `--release --enable-stack-trace --debug-info=line-tables`
同时保留优化与源码栈。开启时 Throwable 首次 throw 保存历史物理栈，重抛保留原快照；
`printStackTrace()`、未捕获异常和 trap 打印带模块身份的栈。有调试文件时显示源码函数与行号，
否则保留地址；关闭时不捕获快照，打印 `  <stack trace unavailable: disabled>`。
切换开关只需重新链接，预编译库也遵循程序的设置。该记录不保存局部值或堆快照。
