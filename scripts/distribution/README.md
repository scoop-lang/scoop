# 安装 Scoop 工具链

使用 [scoopup](https://github.com/scoop-lang/scoopup) 0.7.0 或更新版本管理工具链。按发行清单选择与本机匹配的 `toolchain-<host>` 和一个 `target-<triple>`。例如 Apple Silicon 上可使用以下命令。

```sh
scoopup toolchain install latest
scoopup target list
scoopup target add x86_64-apple-darwin
scoopup target list --installed
scoop --version
```

采用共享清单的发行在各宿主上列出同一组目标，初装只取本机工具和默认目标。已有版本的可安装范围以 `target list` 为准。可以在 macOS 或 Linux 上添加 `x86_64-w64-windows-llvm-mingw-ucrt`，执行 `scoop build . --release --target x86_64-w64-windows-llvm-mingw-ucrt -o app.exe`，再到 Windows 上运行程序。其他目标可能还要安装对应的 SDK 或交叉工具链。

手动安装时将同一发行的归档解压到同一目录，把 `bin` 加入 PATH。在 Unix 上运行 `sh post-install.sh --all-targets`，Windows 上运行 `.\post-install.ps1 --all-targets`，生成已装目标的离线文档入口 `docs/index.html`。每个目标自身的站点和 API 索引已随包提供。命令行查询使用[独立阅读器](https://github.com/scoop-lang/scoop-api)。安装 0.1.0 时需先安装 `scoop.codec` 生成器。Windows 使用 `sco`。

```sh
scoop install scoop:scoop-codec-generator
scoop install scoop:scoop-api
scoop api show String --cone scoop.core
```

宿主包包含驱动、编译器、链接器、PM、LSP、扩展命令、LLVM、LLDB、调试 Python、公共头和许可证。Windows 驱动名为 `sco.exe`。每个目标包包含 core、test、四种 runtime 及其链接资源。支持 profiling 的目标还包括训练和反馈变体。MinGW、Android ARM64 和鸿蒙目标的 SDK 文件在各自包内。[Android ARM64](../../docs/android/README.md) 从 API 30 起支持动态 PIE 与 native-app 共享库。Windows MSVC 目标使用已安装的 Visual Studio C++ 工具和 Windows SDK。

每次构建通过 `--target <triple>` 选择已装目标。Windows x64 的一个宿主工具链支持 MSVC UCRT、LLVM-MinGW MSVCRT 与 LLVM-MinGW UCRT。其他 Scoop 库在项目的 `Cone.toml` 中声明，由 PM 按目标从配置的 registry 获取，缺省为 `https://registry.scoop-lang.org/`。

## ARMv7 Linux 和 WASI

下面以 `main.scoop` 为例。安装前可用 `scoopup target list` 查看当前版本提供的包。Windows 将命令中的 `scoop` 换为 `sco.exe`。

```sh
scoopup target add armv7-unknown-linux-musleabihf
scoop build main.scoop --release --target armv7-unknown-linux-musleabihf --native-sysroot "$MUSL_ARMHF_SYSROOT" -o hello
qemu-arm ./hello

scoopup target add wasm32-wasip3
scoop build main.scoop --release --target wasm32-wasip3 -o hello.wasm
scoop run main.scoop --release --target wasm32-wasip3 -- hello
scoopup docs --target wasm32-wasip3
```

两个 ARMv7 目标均为硬浮点 ELF32。用 `--native-sysroot` 指定相应 armhf SDK，含 C 头、启动对象、链接脚本、libc 和 libgcc。验收环境使用 Bootlin 2026.08-1。上例的 musl 1.2.6 使用 64 位 time_t，默认静态。追加 `--link-mode dynamic` 后，运行需 musl 1.2.0 或更高版本的 `/lib/ld-musl-armhf.so.1`。选择 `armv7-unknown-linux-gnueabihf` 和 glibc 2.44 的 SDK 时生成动态 PIE，实测可在 glibc 2.38 上运行，解释器为 `/lib/ld-linux-armhf.so.3`。在 Linux 上可用 `qemu-arm -L "$ARMHF_SYSROOT" ./hello` 指定对应运行根。

WASI 目标包随附 wasi-sdk 35 的 C 开发文件，构建时无需额外指定 SDK。按需安装 `wasm32-wasip1`、`wasm32-wasip2` 或 `wasm32-wasip3`，分别生成 Preview 1 核心模块、WASI 0.2 或 0.3 命令组件。在 PATH 中准备 Wasmtime 52.0.0 后，`scoop run` 和 `scoop test` 自动选择运行选项。直接运行 P3 用 `wasmtime run -S p3 -W component-model-threading hello.wasm`。每个实例只有一个 Scoop mutator。程序可以使用标准流和命令参数，测试额外映射事件目录。三者都可用 `scoop test . --release --target <triple> --no-run` 只生成测试程序。

## Wasm GC

当 `scoopup target list` 列出 `wasm32-unknown-wasmgc` 时，可以为当前工具链添加该组件。以下命令假定已有 `main.scoop`，且 PATH 中提供 Node.js 26。

```sh
scoopup target add wasm32-unknown-wasmgc
scoop build main.scoop --target wasm32-unknown-wasmgc --release -o main.wasm
scoop run main.scoop --target wasm32-unknown-wasmgc --release
```

目标包提供预编译系统库和 `docs/wasm32-unknown-wasmgc` 离线 API。自定义宿主可以将 `lib/wasm32-unknown-wasmgc/host.mjs` 与模块一起部署到支持 Wasm GC 和标准异常处理的浏览器。以下代码在 ES 模块中执行，假定相同目录有这两个文件。

```js
import { runScoopAsync } from "./host.mjs"

const response = await fetch("./main.wasm")
const app = await response.arrayBuffer()
const streams = [null, new TextDecoder(), new TextDecoder()]
const code = await runScoopAsync(app, {
    argv: ["main.wasm"],
    write(fd, bytes) {
        const text = streams[fd].decode(bytes, { stream: true })
        if (text) (fd === 1 ? console.log : console.error)(text)
    },
    flush(fd) {
        const rest = streams[fd].decode()
        if (rest) (fd === 1 ? console.log : console.error)(rest)
    },
})
```

这里的控制台示例按片段显示文本。要精确保留标准流，请同步消费或复制每次回调收到的字节。`argv[0]` 是模块显示名，`code` 为本次运行的有符号 32 位返回值。每次调用都创建新实例。`runScoopAsync` 接受模块字节或已编译的 `WebAssembly.Module`，可在浏览器主线程加载大模块。在允许同步编译和实例化的环境中仍可使用 `runScoop`。普通应用通过 [Scoop 宿主接口](../../docs/wasm/DESIGN.md#62-模块和宿主之间的最小接口)取得参数和输出。

<a name="wasm-web"></a>
### 混合应用

在 PATH 中提供配套的 Emscripten，或用 `--cc`、`--cxx` 指定 emcc 与 em++。选中的源码含 C 或 C++ 时，冷构建会调用相应编译器。只有程序实际调用 C 时才需要再用 SDK 链接。此时默认输出 `<name>.web/`。显式 `-o` 指定整个目录，JSON 的 `entry` 指向装载入口。用可重复的 `--web-resource FILE` 添加字体等资源。同名输入会冲突。只换资源时可复用链接结果。请保留整个目录，包括 `resources.json` 和列表中的文件。使用 HTTP 为 `.mjs` 提供 JavaScript MIME，为 `.wasm` 提供 `application/wasm`。运行已有应用无需 SDK。

```js
import run from "./demo.web/app.mjs"

const decoder = new TextDecoder()
const code = await run({
    argv: ["demo", "3"],
    write(fd, bytes) {
        const message = decoder.decode(bytes, { stream: true })
        if (message) (fd === 1 ? console.log : console.error)(message)
    },
})
```

### 挂载浏览器窗口

混合应用的 `run({ canvas, renderer })` 接受 `raster`（默认）、`webgl2` 或 `auto`。窗口实现通过本次实例获取请求值，挂载句柄的只读 `renderer` 在后端确定前为 `null`，之后反映实际选择。未提供此能力的窗口库不报告实际后端。无窗口应用保持数值退出码。

Wasm GC 的 `[[native.libraries]]` 默认库名直接交给 Emscripten 解析。例如可以使用 `name = "GL"` 与 `when = { env = "wasmgc" }`。混合程序可用的最高 WebGL 版本为 2。该声明也可在无 DOM 的 Node.js 中链接和加载，应用按需创建浏览器上下文。

浏览器中的 `scoop.ui` 应用使用同一个入口。页面提供一张画布并设置 CSS 宽高，Scoop 通过 `runUiApplication` 挂载。下例与[编辑器](https://github.com/scoop-lang/scoop-ui/tree/main/examples/wasm-editor)使用相同的目录结构。

```html
<canvas id="profile" style="display:block;width:100%;height:320px"></canvas>
<script type="module">
  import run from "./editor.web/app.mjs"
  const app = await run({
    canvas: document.querySelector("#profile"),
    write(fd, bytes) {
      const text = new TextDecoder().decode(bytes)
      if (fd === 1) console.log(text)
      else console.error(text)
    },
  })
  if (typeof app === "number") throw Error("Application exited with code " + app)
  window.addEventListener("pagehide", event => {
    if (!event.persisted) app.close()
  })
  await app.done
</script>
```

- 每个实例关联一张画布。和上面的一次性程序一样，初始化失败会产生异常或立即返回退出码。挂载成功时 `run` 返回持有 `close()` 和 `done` 的对象。单页应用在移除画布前也应主动调用 `close()`，可重复调用。`done` 在正常关闭时解析为 0，显式退出时返回给定退出码，未处理的回调异常、宿主错误和引擎 trap 会使它拒绝。
- 页面负责布局，避免用位图属性反推 CSS 大小。窗口维护 DPR 和位图尺寸。`raster` 由 Skia 以 CPU 光栅化，在有绘制请求时把 RGBA 帧交给 Canvas 2D。`webgl2` 使用 Skia Ganesh 和设备内合成，强制选择失败时不降级。`auto` 可在绑定 GL 上下文之前选择 CPU。上下文丢失时等待恢复并重画，若要改用 CPU，关闭当前实例并向新实例提供一张未绑定的画布。Web 输入法和辅助功能需要在画布旁挂载 DOM 元素，不能只传离屏画布。
- 使用 `--web-resource` 随应用部署字体。默认字体集合在首次绘制前注册扩展名为 `.ttf`、`.ttc`、`.otf`、`.otc` 的资源。字体名按文件基名匹配。同一站点可在不同子目录部署多个应用。部署时保留字体、Skia 和所用第三方库的许可。
- 浏览器可能拦截快捷键或拒绝剪贴板权限。复制、剪切和粘贴优先使用本次浏览器事件的数据。菜单异步请求失败时，画布通过 `scoopclipboarderror` 事件的 `detail` 报告 `read` 或 `write`。

## 工具与项目

切换工具链版本或 `--native-sysroot` 路径时，默认缓存和显式 `--cache-dir` 都会选择独立目录。切回原配置时可以复用先前的产物。目录内继续跟踪实际源码、有效清单配置和依赖产物，不监控同一路径下工具文件或 SDK 内容的变化。

安装根的 `VERSION` 记录版本、源码 revision 和宿主平台。驱动、编译器、链接器、LSP 和 PM 的 `--version` 均使用这份记录。

包管理器位于 `bin/scoop-pm`，可通过 `scoop pm` 调用。普通 `build`、`run`、`test`、`check` 和 `doc` 会自动准备依赖。缺少 `Cone.lock` 或遇到旧格式 1 时，PM 在求解和必要下载成功后写入新锁文件。`--locked` 要求已有匹配选择并禁止改写，`--frozen` 还会禁止联网。workspace 成员可用 `-p group:name` 或 `--workspace` 选择。

裸版本依赖先查 `--cone-path` 和目标工具链中的匹配产物，再按缺省 registry 解析。显式指定 path、artifact、Git 或 registry 时只使用所选来源。

Git 与 registry 下载共享在 `~/.scoop/packages/`。用 `SCOOP_PACKAGE_CACHE_DIR` 可选择其他缓存目录。registry 依赖按锁定的版本和当前目标下载源码及所需原生归档。`scoop pm resolve`、`fetch`、`update` 和自动准备依赖的命令都会把下载进度写到标准错误。终端动态刷新，CI 和重定向输出按行记录。命中缓存时不打印下载信息。

要安装用户工具，在可执行 Cone 中运行 `scoop install --path .`，或用 `scoop install group:name[:version]` 从 registry 构建安装。要在本机试用发布包，可先运行 `scoop pm publish --registry local`，再运行 `scoop install group:name --registry local`。本机仓库位于 `$SCOOP_HOME/registry`，未设置 `SCOOP_HOME` 时使用 `~/.scoop` 作为根目录。

普通程序安装到 `$SCOOP_HOME/bin`。项目的 `[tool.install]` 表可指定 `bin`、`subcommand` 和 `generator`，只创建声明的入口。生成器安装到 `$SCOOP_HOME/generators`。使用 `@GenerateWith` 的项目可在 `Cone.toml` 中用 `[build-dependencies]` 声明生成器。例如运行 `scoop pm add scoop:scoop-cli-generator --purpose build --version 0.1.0`，构建时会为宿主编译并缓存该工具，不写入用户安装目录。单文件和未声明构建依赖的项目可根据生成器名安装对应的[独立工具](https://github.com/scoop-lang/scoop-generators)。

```sh
scoop install scoop:scoop-codec-generator  # scoop.codec
scoop install scoop:scoop-cli-generator    # scoop.cli
scoop install scoop:scoop-db-generator     # scoop.db
```

用 `scoop install --list` 查看已安装的坐标与入口，用 `scoop uninstall group:name` 删除该包的全部入口。

宿主自带的外部子命令 `pgo` 安装在 `libexec/scoop/commands/`，`scoop install` 安装的子命令位于 `$SCOOP_HOME/commands/`。例如，[离线示例阅读器](https://github.com/scoop-lang/scoop-example) 自带程序源码和说明，安装后可用 `scoop example` 浏览。

```sh
scoop install scoop:scoop-example
scoop example --list
scoop example --search "JSON 序列化"
scoop example language/option
scoop example http/get --format source --file client.scoop
scoop example json/typed --format json
```

用 [scoop-bundle](https://github.com/scoop-lang/scoop-bundle) 打包桌面应用。若选用 0.1.0，先执行 `scoop install scoop:scoop-cli-generator`。Windows 下将 `scoop` 换成 `sco`。

```sh
scoop install scoop:scoop-bundle
scoop bundle --help
```

移动应用的工程工具和目标资源分开安装。只创建或更新工程时，安装对应的子命令即可。以下命令适用于不再随附同名命令的工具链，旧工具链可直接运行随附命令。

| 平台 | 工程工具 | 编译目标与宿主环境 |
| --- | --- | --- |
| [iOS](https://github.com/scoop-lang/scoop-ios) | `scoop install scoop:scoop-ios` | 在 Apple Silicon Mac 安装 Xcode，运行 `scoopup component add ios` 准备设备和模拟器资源。 |
| [HarmonyOS](https://github.com/scoop-lang/scoop-hmos) | `scoop install scoop:scoop-hmos` | 运行 `scoopup target add aarch64-unknown-linux-ohos`，构建 HAP 还需 HarmonyOS Command Line Tools。 |

Windows 用 `sco install scoop:scoop-hmos` 安装。移动端 UI 等库由 PM 根据应用的 `Cone.toml` 解析。已经生成的工程如果记录了原工具链下的子命令路径，更新本机配置后再用 IDE 构建。

VS Code 用户可单独安装 [Scoop 扩展](https://github.com/scoop-lang/scoop-vscode-extension)。

```sh
scoop run hello.scoop
scoop build my-cone --release
scoop test my-cone
scoop fmt my-cone
scoop fmt my-cone --check
scoop check my-cone
scoop check my-cone --tests
```

`scoop fmt` 默认格式化当前 Cone 的生产、测试及各平台声明的源码，也接受多个 Cone 或显式 `.scoop` 文件。默认写回变化文件；`--check` 只检查格式，有差异时退出 1，可用于 CI。语法错误文件保留原文，其他已选文件继续处理。

`scoop check` 默认检查当前 Cone 的生产源码，也接受一个 Cone 或 single-file 输入。检查完成完整前端语义及必要的 generator，不生成根 Cone 的机器产物或执行程序；源码依赖需要更新时仍正常构建。`--tests` 选择测试用途，包含生产与测试源码，但不验证生产 main；CI 可分别运行默认检查与 `--tests`。两命令均支持 `--message-format json`，完整选项可用各自的 `--help` 查看。

自己的 Cone 可用 `scoop doc my-cone` 生成离线文档；多个 Cone 可同时作为参数传入。`--no-deps` 只展示显式选择的根，`--deny-doc-warnings` 将文档 warning 作为生成失败处理。只有预编译产物的依赖仍可参与类型检查；没有可用源码文本时不生成源码展示部分，`.slib` 不包含完整源码。

## 目标环境

macOS 和 iOS 使用 Xcode 或 Command Line Tools 提供的相应 Apple SDK。Linux GNU 目标需要 glibc、GCC runtime、C++ 标准库和系统开发文件。Linux musl 还需同架构的 musl-gcc 和开发文件。

### Linux 应用部署

Linux x86_64 和 ARM64 宿主支持 Ubuntu 22.04（glibc 2.35）。可用 `apt install build-essential` 安装系统开发文件。面向 Ubuntu 20.04（glibc 2.31）的 GNU 命令行程序需要同架构 20.04 的头文件、启动对象和库。将这些开发文件解到 `FOCAL_SYSROOT`，确保其中的库链接指向该目录内的文件。

```sh
scoop build ./my-app --release --native-sysroot "$FOCAL_SYSROOT" -o ./my-app-linux
```

未指定 `--native-sysroot` 时会使用本机开发文件，应用可能要求更高版本的 glibc。C++、第三方原生库、桌面和异步 I/O 的依赖也需在部署环境中满足。

在 x86_64 或 ARM64 的 Linux GNU 宿主上，安装同架构的 musl 目标资源并准备 musl C 开发环境后，可以选择链接模式。

```sh
musl_target="$(uname -m)-unknown-linux-musl"
scoop build my-cone --release --target "$musl_target"
scoop build my-cone --release --target "$musl_target" --link-mode dynamic
```

从 registry 构建用到 `scoop.asyncio` 的 musl 应用时，liburing 的 C 源码需要目标 Linux 的 UAPI 头文件，包括 `linux/swab.h` 及其引用的 `asm/`、`asm-generic/` 头。在 Debian 系的同架构宿主上，这些头来自 `linux-libc-dev`。如果 musl 编译器单独搜索自己的 libc 头，可以给只含这三组内核头的目录设置 `C_INCLUDE_PATH`，或用 `scoop build --cc <musl 编译器驱动>` 选择已配置它们的工具链。

第一条构建命令生成静态可执行文件。第二条生成动态 PIE，运行机器需要同架构的 musl 加载器及程序依赖的动态库。ARM64 的加载器路径为 `/lib/ld-musl-aarch64.so.1`。

Windows 应用可在 `Cone.toml` 中选择 GUI 子系统并嵌入资源：

```toml
[windows]
subsystem = "gui"
rc = "app.rc"
```

`subsystem` 可为 `console` 或 `gui`，缺省为 `console`；`rc` 是可选的、相对 Cone 根目录的资源脚本路径。构建使用所选 Windows toolchain 的资源编译器，随包工具可直接使用，也可采用外部工具链提供的编译器。

发行清单在宿主组件的 `requirements.minimum_os` 记录工具需要的 macOS 27.0.1，在目标组件的同一字段记录 macOS 15.0 或 iOS 17.0。目标库按各自的基线构建。应用可用 `--macos-deployment-target` 或 `--ios-deployment-target` 指定更高的版本。未指定选项时，按 `MACOSX_DEPLOYMENT_TARGET` 或 `IPHONEOS_DEPLOYMENT_TARGET`、目标基线的顺序选择。每个 `.slib`、runtime 和所需原生库的最低版本都必须与应用兼容。

## 调试与栈诊断

工具包包含 Python-enabled LLVM 23 的 `scoop-lldb` 和 `scoop-lldb-dap`，以及 Python 和平台 helper。
公开 `bin` 中的 LLVM 工具均加 `scoop-` 前缀：`scoop-dsymutil`、`scoop-llvm-objcopy`、`scoop-llvm-strip`、`scoop-llvm-symbolizer`、`scoop-llvm-nm` 和 `scoop-llvm-readobj`；Windows 附加 `.exe`。该目录不提供无前缀别名，可与其他 LLVM 安装共存于 PATH。
使用 `scoop build --debug-info full`（Windows 为 `sco build`）后可运行 `scoop-lldb <program>`；调试文件跟随 executable 发布，
Darwin 使用 `.dSYM`，Linux 和 WASI 使用 `.debug`，Windows 使用 `.pdb`。WASI 调试文件是含 DWARF 的核心模块。debug 默认 full，release 默认 none；release 也可显式 full。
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
