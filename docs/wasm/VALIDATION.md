# wasm32 GC 验证记录

2026-12-18，目标 `wasm32-unknown-wasmgc`。范围见[设计](DESIGN.md)、[模块划分](LIR-REFACTOR.md)和[阶段计划](IMPLEMENTATION-PLAN.md)。所有程序均使用实际目标的 `scoop.core`。Wasm 的普通对象、闭包、数组、装箱值和协程帧由执行引擎追踪。

## 构建与执行环境

| 环境 | 实际执行 |
| --- | --- |
| Apple M4 Pro，macOS 27.3 arm64，LLVM 22.1.8 | 生产编译器、预编译库、目标包与离线 API。从解压后的组件运行单文件、跨库应用及 core 消费测试。另从独立目录构建原生系统库及 runtime |
| Linux arm64 容器，LLVM 22.1.8 | Rust 1.100.1 Bookworm 环境离线构建工具，Ubuntu 26.04 核对动态依赖并运行工具。独立编译 core、测试库及相同的三 Cone 应用，复验 LSP 和 CLI 的六条目标诊断 |
| Node.js 26.15.0，V8 14.6.202.34 | 正式 CLI、随包宿主、测试 runner。定向用例允许宿主显式请求引擎 GC |
| macOS JavaScriptCore 22626.1.17.11.6 | 通过 `JSContext` 运行同一模块和随包宿主，检查导入、字节输出与返回值。未验证具体浏览器的网络加载、页面集成或进程隔离 |

两个宿主构建的 release 应用均为 **73,009 字节**，逐字节相同。Linux 构建容器的系统 C 库早于 LLVM SDK 的要求，在生成编译器时允许共享库的符号延迟解析，转到 Ubuntu 后用 `ldd -r` 确认依赖与符号完整。此设置仅用于容器内的原生编译器链接。Wasm 模块没有原生 runtime 或 LLVM 依赖。

## 核心库、应用与工具

按[开发环境](../../scripts/README.md#wasm-gc-开发环境)准备两种系统库。以下命令中的 `scoop`、`scoopc`、`scoop-pm`、`scoop-link`、`scoop-lsp` 取自同一构建。`SCOOP_SYSROOT` 指向对应系统库根。

```sh
target=wasm32-unknown-wasmgc
app=tests/fixtures/driver/wasm-gc/app
scoop check --target "$target" --release "$app"
scoop build --target "$target" --release "$app" -o app.wasm
scoop run --target "$target" --release "$app" -- 共享
scoop test --target "$target" --release sysroot/src/scoop.core/consumer-tests
python3 tests/run_fixtures.py --filter 'wasm-gc*'
```

| 验证 | 结果与可复现入口 |
| --- | --- |
| 完整目标 core | [独立测试 Cone](../../sysroot/src/scoop.core/consumer-tests/) 在 macOS 和 Linux 的 Wasm 运行各通过 148 项，macOS 原生通过 161 项。按平台选择测试源，覆盖指针运算、布局、值复制、文本、异常、协程和任务。`gcAdjustPressure` 仅求值参数一次，当前两个目标都忽略提示 |
| 源码、归档、重链与更新 | [三 Cone fixture](../../tests/fixtures/driver/wasm-gc/fixture.toml) 首次构建启动 3 个编译子进程，再次命中为 0。使用同一批 `.slib` 独立重链得到相同字节。输出依次为 `共享`、`46`、`42`、`9`，修改依赖后两个数值变成 `56` 与 `52`。原生与两个 Wasm 引擎的初始输出一致 |
| 布局与诊断 | 4 字节指针配合 4、8 字节的 i64 对齐，分别得到 12、16 字节的 Buffer。Wasm 使用 16 / 8。嵌套字段含引用时，`sizeOf`、`alignOf`、跨库泛型和默认实参报告 E1213。越界地址常量报告 E1215。[诊断对照](../../tests/fixtures/driver/wasm-gc/lsp_layout.py)逐项核对语言服务和编译器的错误码、消息与源范围 |
| 宿主与 GC | [编译器端到端验证](../../compiler/driver/src/request/preflight/end_to_end_tests/wasm.rs)覆盖带参入口、非法 UTF-8、NUL、负退出码、异常和清理。Node 开启 `--expose-gc` 的定向运行验证循环引用存活。程序无法观测或要求具体 GC 时机 |
| 测试宿主 | [测试 fixture](../../tests/fixtures/driver/wasm-gc-test/fixture.toml)经正式 `scoop test` 检查用例事件、输出归属、失败、隔离、超时与后续用例。独立进程要求由 Node 子进程满足 |
| 数值差分 | Float / Double 的边界、相邻值与分散取样共 206,912 行。原生和 Wasm 编译的程序各输出 3,761,471 字节，逐字节相同 |
| 发行资源 | `build_target.py --part system` 准备完整的两库与离线声明，`package_component.py target` 生成目标归档。与配套宿主工具安装到同一测试目录，检查 `host.mjs`、Ryu 许可与 `scoop api search String`。从该目录完成 check、build、run 和 test。README 的 CLI 和 ES 模块示例均输出 42 |
| 配套材料 | 独立的编程 skill 与示例仓库均同步更新。阅读器 13 项测试通过。由阅读器 JSON 还原 `start/wasm-gc`，原生和 Wasm GC 均观察到指针写回后的 42 |

两处与新目标无关的既有问题分别在主线处理。[#403](https://github.com/scoop-lang/scoop/pull/403) 保持跨挂起取址位置，两个协程交错恢复后各读到 42 和 91。[#405](https://github.com/scoop-lang/scoop/pull/405) 恢复局部类与匿名对象对已收窄捕获值的读取视图。两处都有公共 core 消费测试。两个主线修复的 CI 各 5 项均通过。

## 编译器回归

见[分阶段实施计划 §8](IMPLEMENTATION-PLAN.md)。CLI 全量复验使用实现提交 `ee1291425` 构建的 release 工具、补丁版 LLVM 和重新准备的目标资源。

- `cargo fmt --all`、`cargo clippy --workspace --all-targets --locked` 和 Ruff 0.16.10 通过。Clippy 保留现有警告。
- `cargo test --workspace --locked --no-fail-fast` 通过 6,725 项，0 失败，默认忽略 3 项。另指定本地鸿蒙 SDK 与 LLVM 调试工具，单独执行被忽略的 `scoop-toolchain` 用例，3 项均通过。
- `python3 tests/run_fixtures.py --all --jobs 8` 选中 4,331 组，4,300 组通过，31 组不适用于当前宿主，0 失败。共执行 4,567 个变体。首轮遇到本地库与 runtime ABI 不一致、工具构建版本混用及调试配置下的 LSP 超时。统一工具、重建目标库和 profiling 资源后在完整集合复验。未放宽断言或超时时间。
- 公共 fixture 规则单测执行 86 项，按环境跳过 4 项。发行和目标脚本执行 60 项，跳过 3 项。

## 测量

下表为 Apple M4 Pro 上一次开发验收的观察值。工具和程序均用 release，系统库已预编译，机器同时运行回归任务。数据用于定位成本，不作为性能门槛。

| 项目 | 中位数 | 口径 |
| --- | ---: | --- |
| 构建应用并链接 | 669 ms | 5 个独立的空应用缓存，包含 CLI 启动、两个库与应用编译 |
| 再次构建 | 20.1 ms | 同一输入和输出，保留工具、原始源码与产物，5 次 |
| 独立重链 | 23.0 ms | 已有四个归档，新的链接缓存与输出，5 次 |
| 新实例至首次输出 | 0.088 ms | Node 复用编译好的模块，4 次预热后 101 次。包括实例化、初始化、参数与首段用户逻辑 |
| 新实例至返回 | 0.100 ms | 同组实例，包含 main 及输出回调 |
| 1,000 次直接修改一个数组元素 | 0.003 ms | `MutableArray<Int>` 长度 1,024，5 次预热后 21 次，以输出回调计时 |
| 1,000 次单独借用后修改同一元素 | 0.828 ms | 每次都进入和退出 `withDataPointer`，包括整个 4 KiB 数组的打包与写回。两轮修改合计结果为 2,000 |

单独一次 `new WebAssembly.Module(bytes)` 在该 Node 进程中耗时约 0.42 ms。借用成本取决于连续区的大小和最外层借用次数。批量处理可以在同一回调内完成，普通元素访问直接使用引擎数组。

## 适用范围

目标支持引擎 GC 和单线程实例。`Ptr<T>` 为 memory32 偏移，静态函数指针使用 table32。含托管引用的值可以正常用作字段、参数、返回值和数组元素，不能为其请求线性地址或字节布局。原生 GC 操作、对象固定、外部回调、任意 C 链接、`release` 块、原生调试栈与 PGO 的差异见[目标设计 §6](DESIGN.md#6-执行合同和-core)。安装后的开发和发布配置都能执行程序。PGO、原生调试信息、C 编译器、动态链接与 GC stress 选项分别返回目标错误，失败时不产生输出文件。未实现独立的普通 wasm32、wasm64 或原生 32 位目标。
