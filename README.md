# Scoop

开发完整编译器和库时，在 Scoop 仓库根运行 `python3 scripts/checkout_libraries.py`，取得该提交指定的基础库和 UI 库。[源码布局与构建入口](scripts/README.md)

Scoop 是一门静态类型的编程语言，以 Kotlin 核心语法为基础，支持值类型和单态化泛型。原生目标使用 LLVM 与分代 Immix GC。WebAssembly GC 目标直接生成模块，由引擎回收托管对象。

Scoop 目前处于 0.x 开发阶段，语言、库 API、ABI 和编译产物格式会随实现直接演进。已发布的工具链见[发行版本](https://github.com/scoop-lang/scoop/releases)，当前进度和待完成能力见[实现路线图](docs/ROADMAP.md)。

## 主要特性

- Kotlin 风格的函数、类、接口、扩展、lambda、模式匹配与 `suspend` 协程。
- 原生 `struct`、`enum` 和 tuple 值类型，支持解构；使用 `Option<T>` 表达可选值。
- 单态化泛型、静态类型检查，以及使用 `f"...${...}..."` 的字符串插值。
- LLVM 原生代码生成、精确移动 GC、异常处理、线程与 C FFI。
- [动态库与共享 GC](docs/dynamic-library/USAGE.md)。Scoop 与 C 宿主都可以按需装载独立构建的库，通过 `@Export` 共享具体类型、接口和函数。
- 以 Cone 为编译和包管理单位，通过 `Cone.toml` 描述项目，使用 `.slib` 保存编译产物。
- 配套构建、测试、格式化、文档和包管理命令，以及 LSP 和 Tree-sitter。

Scoop 对 Kotlin 核心语法作了明确取舍；语言差异及完整规则见[语言规范](docs/specs/SCOOP-SPEC.md)。

## 快速体验

先按[工具包安装说明](scripts/distribution/README.md)准备工具链和系统库，或按下文从源码构建。将下面的程序保存为 `hello.scoop`：

```scoop
struct Point(val x: Int, val y: Int)

fun main() {
    val point = Point(3, 4)
    println(f"Hello, Scoop! (${point.x}, ${point.y})")
}
```

```sh
scoop run --release hello.scoop
```

输出：

```text
Hello, Scoop! (3, 4)
```

单文件只隐式依赖 `scoop.core`。使用集合等标准库 API 时，在首个语言 token 前加入 `//! dep: scoop:scoop.std:0.1.0`，再用 `import` 引入名称。其他库也可用 `//! dep: group:name:version` 声明精确版本。Scoop 从缺省 registry 下载依赖，无需 `Cone.toml`。

也可以创建带示例测试的项目。

```sh
scoop new --group examples.hello hello
cd hello
scoop run --release .
scoop test --release .
```

用 `scoop pm search "http client"` 或 `scoop pm search 数据库 --json` [搜索第三方库](docs/specs/SCOOP-PACKAGE-SPEC.md#84-包发现)。用 `scoop pm info group:name` 查看说明、版本与支持平台。添加依赖后，用 `scoop doc . --output-dir target/docs` 生成依赖文档。需要在终端查询时，安装[独立阅读器](https://github.com/scoop-lang/scoop-api) 后核实声明。0.1.0 需要 `scoop.codec` 生成器。

```sh
scoop install scoop:scoop-codec-generator
scoop install scoop:scoop-api
scoop api --docs target/docs search 名称
```

要将当前项目装为自己的命令，可以直接运行 `scoop install --path .`。要让其他项目或工具按版本使用它，可先发布到本机仓库，再按坐标安装。

```sh
scoop pm publish --registry local
scoop pm search hello --registry local
scoop pm info examples.hello:hello --registry local
scoop install examples.hello:hello --registry local
scoop install --list
hello
scoop uninstall examples.hello:hello
```

默认入口是 `~/.scoop/bin/hello`，请将该目录加入 `PATH`。本地发布只写入 `~/.scoop/registry`，同一版本只能发布一次。可以通过 `SCOOP_HOME` 更改这两个目录的共同根。安装 `scoop` 子命令或 generator 时，在项目中声明 [`[tool.install]` 入口](docs/specs/SCOOP-PACKAGE-SPEC.md#101-用户工具安装)。

使用 `@GenerateWith` 的 Cone 可以在 `Cone.toml` 中声明[生成器构建依赖](docs/specs/SCOOP-PACKAGE-SPEC.md#25-生成器构建依赖)。例如，使用 `scoop.cli` 生成参数绑定的项目可以加入以下内容。

```toml
[build-dependencies]
"scoop:scoop-cli-generator" = "0.1.0"
```

也可以运行 `scoop pm add scoop:scoop-cli-generator --version 0.1.0 --purpose build`。PM 在 `Cone.lock` 中单独锁定工具及其依赖。即使交叉编译，驱动也会为构建机编译并缓存工具。项目使用的库仍写在 `[dependencies]` 中。

单文件和未声明构建依赖的项目可以按需安装[生成器](https://github.com/scoop-lang/scoop-generators)。

| 生成器 | 用途 | 安装命令 |
| --- | --- | --- |
| `scoop.codec` | 编解码 | `scoop install scoop:scoop-codec-generator` |
| `scoop.cli` | 命令行参数 | `scoop install scoop:scoop-cli-generator` |
| `scoop.db` | 数据库行映射 | `scoop install scoop:scoop-db-generator` |

生成器安装到 `$SCOOP_HOME/generators`，默认位于 `~/.scoop/generators`。同一台构建机上的多个项目可共用。调试本地生成器时，可用 `--generator NAME=PATH` 指定优先使用的程序。

Windows 安装包的主命令为 `sco`，上述命令中的 `scoop` 替换为 `sco`；其他工具仍保留 `scoopc`、`scoop-link` 等名称。

切换 Scoop 发行版或 `--native-sysroot` 路径时，构建会自动选择对应的缓存目录。默认缓存和显式 `--cache-dir` 均适用。若在同一路径原地替换 SDK 文件，请清理受影响的构建缓存。

Linux x86_64 和 ARM64 工具链支持 Ubuntu 22.04（glibc 2.35）。部署普通 GNU 应用到 Ubuntu 20.04 时，请用 `--native-sysroot` 指定同架构的 20.04 开发文件，详见 [Linux 部署说明](docs/distribution/LINUX-COMPATIBILITY.md)。

在 ARM64 Linux 上，默认目标是 `aarch64-unknown-linux-gnu`。安装对应的 musl 基础库和 musl-gcc 后，`scoop build hello.scoop --target aarch64-unknown-linux-musl --release` 生成静态可执行文件。加上 `--link-mode dynamic` 可生成动态 PIE，部署时需要 `/lib/ld-musl-aarch64.so.1`。桌面应用使用 GNU 目标的 GUI 组件。

[scoop-example](https://github.com/scoop-lang/scoop-example) 提供完整程序、运行条件和预期结果。在未内置阅读器的工具链上，使用 `scoop install scoop:scoop-example` 安装，也可以在阅读器源码目录执行 `scoop install --path .`。安装后可离线浏览示例。

```sh
scoop example --list
scoop example start/hello
```

桌面应用由 [scoop-bundle](https://github.com/scoop-lang/scoop-bundle) 打包。运行 `scoop install scoop:scoop-bundle` 安装，使用 `scoop bundle --help` 查看支持的格式。若安装的是 0.1.0，请先运行 `scoop install scoop:scoop-cli-generator`。

Android 11 起的 ARM64 真机和模拟器使用 `scoopup target add aarch64-linux-android` 安装目标，支持命令行程序与 `native-app` 共享库。详见 [Android 构建与设备验证](docs/android/README.md)。

移动应用工程工具也可从 Registry 单独安装。macOS 上用 [scoop-ios](https://github.com/scoop-lang/scoop-ios) 生成 Xcode 工程，macOS、Linux x86-64 和 Windows 上用 [scoop-hmos](https://github.com/scoop-lang/scoop-hmos) 生成 HarmonyOS 工程。

```sh
scoop install scoop:scoop-ios
scoop ios new counter --group dev.example

scoop install scoop:scoop-hmos
scoop hmos new hello --group dev.example --template ui
```

使用仍自带同名命令的工具链时，直接调用已有命令。新建工程无需目标 SDK，构建前按[安装说明](scripts/distribution/README.md)添加所需目标。

## Shell 补全

在当前终端执行对应命令即可试用。要在每次启动时启用，把这一行写进相应的 Shell 配置文件。Zsh 需要先运行 `compinit`。

| Shell | 加载命令 |
| --- | --- |
| Bash | `source <(scoop completion bash)` |
| Zsh | `source <(scoop completion zsh)` |
| Fish | `scoop completion fish \| source` |
| PowerShell | `scoop completion powershell \| Out-String \| Invoke-Expression` |

Windows 将上述主命令换成 `sco`。一次加载即可补全主命令、`scoopc`、`scoop-pm`、`scoop-link`、`scoop-lsp` 和 `scoop-pgo`。例如输入 `scoop build --profile=r` 后按 Tab 会补成 `--profile=release`。工作区内还可以补全 `-p` 的成员坐标、`--example` 和 `--test-cone` 的名称。输入 `scoop run . -- ` 后，后续参数交给应用，驱动停止建议选项。Fish 的默认 Tab 补全按整个当前词查询，修改词中内容时可先删去要替换的词尾。

`scoop pm se` 的候选由包管理器提供。已安装的 `scoop-*` 子命令会自动出现在主命令候选中。外部命令实现[补全查询协议](docs/specs/SCOOP-IMPL-SPEC.md#27-scoop-与-single-cone-scoopc)后也能提供自己的参数和说明，例如 `scoop pgo ins` 可补成 `scoop pgo instrument`。安装新命令后无需重新生成脚本。用 Scoop 开发子命令时可参考[可运行的接入示例](docs/distribution/SHELL-COMPLETION.md)。

## 构建动态库

```sh
scoop new api --group dev.example --kind dynamic-library
scoop build api --release
```

`Cone.toml` 中的 `kind = "dynamic-library"` 允许把该库作为其他 Cone 的依赖。对外提供的类型和函数用 `@Export` 标记，C 入口用 `@Export(abi = "c")`。macOS、Linux、Windows、iOS、Android 和 HarmonyOS 上，一次最终链接可生成使用同一份 runtime 和 GC 的多个库。接入方式和两类宿主示例见[动态库使用说明](docs/dynamic-library/USAGE.md)。

## 交叉编译 ARMv7 和 WASI

用 [scoopup 安装目标包](scripts/distribution/README.md#armv7-linux-和-wasi)，或从源码[准备交叉工具链和系统库](scripts/README.md#显式根帧交叉目标)。五个目标都使用 32 位指针、Scoop Immix 和显式根帧。ARM 构建时通过 `--native-sysroot` 提供对应的 armhf SDK。

| 目标 | 产物 | 运行环境 |
| --- | --- | --- |
| `armv7-unknown-linux-gnueabihf` | ELF32 动态 PIE，硬浮点 ABI | ARMv7 Linux glibc 或 QEMU |
| `armv7-unknown-linux-musleabihf` | 默认静态，`--link-mode dynamic` 生成 PIE | ARMv7 Linux 或 QEMU，动态程序需 musl |
| `wasm32-wasip1` | 导出 `_start` 的核心模块 | Wasmtime，Preview 1 |
| `wasm32-wasip2` | WASI 0.2 命令组件 | Wasmtime |
| `wasm32-wasip3` | WASI 0.3 异步命令组件 | Wasmtime 52，`scoop run` 和 `scoop test` 自动选择所需选项 |

## 在 Wasm GC 上运行

为工具链[安装对应目标](scripts/distribution/README.md#wasm-gc)或从源码[准备目标系统库](scripts/README.md#wasm-gc-开发环境)。把以下程序保存为 `main.scoop`。

```scoop
class Counter(val value: Int)

fun main() {
    println(Counter(42).value)
}
```

```sh
scoop check --target wasm32-unknown-wasmgc main.scoop
scoop build --target wasm32-unknown-wasmgc --release main.scoop -o main.wasm
scoop run --target wasm32-unknown-wasmgc --release main.scoop
```

最后一条命令通过 PATH 中的 Node.js 运行程序并打印 `42`。开发验证使用 Node.js 26。编译和链接本身无需 Node.js。目标包内含 `scoop.core`、`scoop.test`、离线声明和适用于浏览器与 Node.js 的 [JavaScript 宿主](runtime/wasm/host.mjs)。托管引用由引擎保存，`Ptr<T>` 表示线性内存中的 32 位偏移。[布局限制、可用 API 和宿主接口](docs/wasm/DESIGN.md)

使用包含 C 源的 Cone 时，按[开发环境说明](scripts/README.md#wasm-gc-开发环境)准备 Emscripten。调用 C 的程序默认生成可整体部署的 `.web` 目录，浏览器用法见[混合应用](scripts/distribution/README.md#wasm-web)。

## 从源码构建

从当前检出构建并更新本机安装的工具链，可运行 `python3 scripts/install_toolchain.py`。用 `--install-dir <目录>` 指定其他安装根。构建依赖和复用选项见[本地工具链安装说明](scripts/README.md#从源码更新本地工具链)。

编译器使用 Rust（edition 2024）和 inkwell 0.11。需要安装：

- 支持 edition 2024 的 Rust 工具链和 Cargo。
- 完整构建和验收使用 [scoop-support](https://github.com/scoop-lang/scoop-support) 提供的 LLVM 23.1.8。维护脚本按固定标签下载带补丁的 SDK。打包工具链时还需匹配 LLDB 的 Python，正式支持包使用 CPython 3.13。[SDK 准备说明](scripts/README.md#预编译原生依赖)
- 所选目标的 C/C++ 工具链、系统 SDK 和链接器。
- Python 3.11+，用于开发准备脚本和 fixture runner；OpenSSL 准备需要 Python 3.12+。各 native 后端所需的其他工具见[准备脚本说明](scripts/README.md)。

以下为 macOS／Linux shell 示例，在仓库根目录执行。

```sh
LLVM_SYS_231_PREFIX=$(python3 scripts/prepare_support.py)
export LLVM_SYS_231_PREFIX
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$LLVM_SYS_231_PREFIX/lib"
cargo build --release -p scoop -p scoopc -p scoop-linker -p scoop-lsp -p scoop-pm -p scoop-pgo --bins
export PATH="$PWD/target/release:$PATH"
```

如果设置了 `CARGO_TARGET_DIR`，相应调整命令路径。LLVM 是 Scoop 后端使用的外部依赖，不要求它与 Rust 工具链自带的 LLVM 版本相同。

运行 Scoop 程序前，还需要显式准备开发 sysroot。先执行 `python3 scripts/checkout_libraries.py`，按[准备脚本说明](scripts/README.md)构建目标所需的 native 后端，再准备 runtime 和内置库。例如，在 Apple Silicon macOS 上：

```sh
python3 scripts/prepare_sysroot.py \
  --target aarch64-apple-darwin \
  --scoop "$PWD/target/release/scoop" \
  --work-dir "$PWD/tmp/sysroot/aarch64-apple-darwin"
export SCOOP_SYSROOT="$PWD/sysroot"
```

普通构建和测试消费已准备的系统库与 runtime；首次运行或内置库变更后需重新执行对应准备步骤。开发构建通过 `SCOOP_SYSROOT` 选择仓库资源，安装包则默认使用安装目录中的资源。

目标包括 macOS AArch64／x86_64、iOS arm64 真机与模拟器、Linux AArch64／x86_64（均支持 glibc 和 musl）、Linux ARMv7（glibc 和 musl 硬浮点）、Windows x86_64 的 MSVC UCRT、LLVM-MinGW MSVCRT／UCRT，以及 wasm32 WASI Preview 1、0.2、0.3 和 Wasm GC。目标与 ABI 规则见[编译器与产物规范](docs/specs/SCOOP-IMPL-SPEC.md)，构建环境基线见[发行配置](scripts/release.toml)；各目标需要匹配的 SDK 和 native 资源。

## 开发与验证

Rust 变更先格式化和 lint，再运行测试：

```sh
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

正式 CLI fixture 使用配套命令和已准备的开发 sysroot。runner 默认从 `target/debug` 读取工具。先检出配套基础库并构建命令，再用新驱动在独立目录安装测试需要的生成器。公开 registry 中旧版基础库的效应契约尚未迁移，开发验收使用[本地暂存的候选库](scripts/README.md)。生成器的调用方还需要开发 sysroot 中的 `scoop.std`、`scoop.platform`、`scoop.json` 和 `scoop.cli`，可通过 `prepare_sysroot.py --part base` 一并准备。

```sh
cargo build -p scoop -p scoopc -p scoop-linker -p scoop-lsp -p scoop-pm -p scoop-pgo --bins
export SCOOP_SYSROOT="$PWD/sysroot"
export SCOOP_HOME="$(mktemp -d)"
python3 scripts/checkout_libraries.py --only base
python3 -m pip install tomli-w==1.2.0
python3 scripts/release_registry.py --scoop target/debug/scoop
for name in codec cli db; do
  target/debug/scoop install "scoop:scoop-$name-generator:0.1.0" --registry local --offline
done
python3 -m unittest discover -s tests/fixture_runner/tests
python3 tests/run_fixtures.py --all
```

`cargo test` 不能替代正式 CLI 验收。普通库行为优先放在所属 Cone 的 `scoop.test` 测试中；编译诊断、产物、链接、ABI 和命令行行为使用 fixture。工具路径覆盖、定向运行和声明格式见[fixture runner 说明](tests/fixture_runner/README.md)，贡献时请遵循[仓库开发约定](AGENTS.md)。

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| [compiler/](compiler/) | Rust 编译器、各阶段 IR、构建驱动、链接器、包管理器和语言服务 |
| [runtime/](runtime/) | 原生 C runtime、GC、异常、FFI 与 Wasm 宿主 |
| [sysroot/src/](sysroot/src/) | `scoop.core` 与 `scoop.test` 的源码 |
| [sysroot/vendor/](sysroot/vendor/) | native 后端及其他第三方组件的固定输入和许可说明 |
| [tests/](tests/) | Cone 测试、编译器 fixture 及公共 runner |
| [tooling/](tooling/) | Tree-sitter、应用打包和其他配套工具 |
| [scripts/](scripts/) | 开发 sysroot 准备、native 构建和工具链打包 |
| [docs/](docs/) | 规范、设计、路线图和验收概要 |
| [benchmark/](benchmark/) | 性能基准与运行说明 |

编译流水线为 `source → AST → HIR → MIR → LIR → LLVM → native code`。各 stage 通过独立的 IR/meta crate 交换数据，由 driver 编排。

## 文档

- [语言规范](docs/specs/SCOOP-SPEC.md)：语法、类型系统、核心库与 FFI。
- [运行时规范](docs/specs/SCOOP-RUNTIME-SPEC.md)：对象模型、GC、异常与运行时契约。
- [编译器与产物规范](docs/specs/SCOOP-IMPL-SPEC.md)：编译阶段、实体身份、目标 ABI、构建、链接与 `.slib`。
- [实现路线图](docs/ROADMAP.md)：当前交付范围、后续工作和历史里程碑入口。
- [库 API 风格](docs/specs/SCOOP-API-STYLE.md) · [基础库规范与设计](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/README.md) · [图形、窗口与 UI 文档](https://github.com/scoop-lang/scoop-ui/blob/main/docs/README.md)
- [编辑器工具说明](tooling/README.md)与[独立维护的 VS Code 扩展](https://github.com/scoop-lang/scoop-vscode-extension)。
- [Scoop 编程 skill](https://github.com/scoop-lang/scoop-programming-skill) 提供面向 AI 助手的开发指导和安装说明。

## 许可证

除另有说明外，Scoop 采用双许可证，使用者可以任选其一：

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

SPDX 许可证表达式：`MIT OR Apache-2.0`。

第三方组件遵循各自的许可证，相关文本与声明保留在对应组件目录中。
