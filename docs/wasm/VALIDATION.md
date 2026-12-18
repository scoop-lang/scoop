# wasm32 GC 验证记录

2026-12-18，目标 `wasm32-unknown-wasmgc`。范围见[设计](DESIGN.md)、[模块划分](LIR-REFACTOR.md)和[阶段计划](IMPLEMENTATION-PLAN.md)。所有程序均使用实际目标的 `scoop.core`。Wasm 的普通对象、闭包、数组、装箱值和协程帧由执行引擎追踪。

后续的 [C/C++ 与浏览器实验](web/INVESTIGATION.md)单独记录。手工连接模块、独立 C/C++ 探针和 [wasm-ld 静态构造对照](web/INVESTIGATION.md#lazy-objects)均不计入本页的正式 CLI 验收。后续正式实现的结果见 [B1～B6 验收记录](web/VALIDATION.md)，测试范围见[验收矩阵](web/IMPLEMENTATION-PLAN.md#validation)。

## 复审后的验证

### R6～R7 重构复查

实现提交 `c5b81671c`，使用 macOS arm64、仓库补丁版 LLVM 22.1.8、Node.js 和 JavaScriptCore。实际编译目标为 `aarch64-apple-darwin` 与 `wasm32-unknown-wasmgc`。本轮复用了布局专测中的 32 位原生和 memory64 / table32 对照，未增加目标。

- [字符串成员测试](../../compiler/lir-lower/src/tests/wasm/strings.rs)在修复前读到目标字节数组的类型引用，修复后读到源 String 的引用。该问题在两者结构等价时不会引起引擎验证失败，因此测试直接核对组装前的成员。
- [值与调用测试](../../compiler/lir-lower/src/tests/wasm/values.rs)覆盖压缩列、空字段、记录的 3 字节与 5 字节尾部、引用及无效逻辑序号。仅含 Unit 的结构体从调用返回时保留结果类型，函数对内存的写入在两引擎中都能读回 42。[闭包测试](../../compiler/lir-lower/src/tests/closure_support.rs)验证闭包与函数桥可共享同一函数类型的 ABI 请求，签名不同则分开。
- 用新工具从源码构建两套独立系统库，再离线运行 [core 消费测试](../../sysroot/src/scoop.core/consumer-tests/)。原生 161 项、Wasm GC 148 项全部通过。

另用仓库外的临时程序做两组对照。

1. 两目标分别运行 debug 和 release。嵌套的紧凑记录覆盖 1 至 17 字节，通过参数、返回、数组和指针修改字段。每种宽度的结果均与逐字段计算一致。用带副作用的接收者和两个实参检查调用顺序，得到 123。普通与 GCLeaf 函数指针调用均返回 42。
2. 按名称去重后，选取 [fixtures](../../tests/fixtures/) 中 503 个带明确退出码与输出的单文件程序，使用 wasm32 GC 的 release 模式交叉执行。375 个程序原样通过，122 个程序仅在临时副本中把 `gcCollect()` 替换成 Unit 后通过。后者只核对程序输出，不覆盖强制回收语义。其余 6 个用到线程局部存储、release 块、pin、GC handle 或原生 malloc，在编译时被拒绝。逐项状态与复查前一致。通过的 497 个模块及其中 212 个原样编译的 debug 模块均在 Node.js 和 JavaScriptCore 上核对了标准输出、错误输出和退出码。

最终版本的 `cargo fmt --all --check` 和 `cargo clippy --workspace --all-targets --locked` 通过，7 条 Clippy 警告与改动前一致。配置两个引擎后运行 `cargo test --workspace --locked --no-fail-fast`，6,733 项通过，0 失败。默认忽略的 3 项工具链测试另配 LLVM 调试工具与鸿蒙 SDK，全部通过。

用最终 release 工具与独立缓存运行 `python3 tests/run_fixtures.py --all --jobs 12`，使用[开发依赖](../../tests/requirements-dev.txt)。4,333 组中通过 4,302 组，31 组不适用于本机，0 失败。fixture 规则单测 86 项中跳过 4 项，脚本单测 60 项中跳过 3 项，其余通过。以上结果来自最后一次签名表调整后重新启动的完整编译器与 CLI 验收，未合并中途停止的旧版结果。

### R0～R5 实现基线

[复审计划 R0～R5](IMPLEMENTATION-PLAN.md#w6-后的复审与实施顺序)的复验使用实现提交 `da5a5f68a`。本轮在 macOS arm64 上使用 LLVM 22.1.8、Node.js 和 JavaScriptCore。下文从「构建与执行环境」开始保留 W0～W6 的基线，本轮没有重复 Linux 构建、发行打包和性能测量。

| 范围 | 本轮结果 |
| --- | --- |
| R0、R2 值语义与存储 | [窄整数及取址聚合](../../tests/fixtures/compiler-correctness/wasm-gc/values/program.scoop)中，Byte、Short 的 -1 与 UByte 的 255 均命中正确分支。通过指针改写局部后，数组、对象字段、装箱及闭包都读到新值。debug 和 release 下，原生程序与两个 Wasm 引擎的输出逐字节一致。 |
| R1 静态存储 | 从 main 单独修复 [#406](https://github.com/scoop-lang/scoop/pull/406)，合并后更新本地 main 并将开发分支变基。PR 和合并提交的 CI 各 5 项均通过。[静态根测试](../../compiler/lir/src/production/static_storage_registrations/tests/enum_constants.rs)确认 `(Label?, String)` 在原生 64 位布局中第二个根位于偏移 16。两目标的 debug 和 release 程序都读出 `42` 和 `ok`。 |
| R3 调用签名 | 两个引擎的 `WebAssembly.validate` 分别验证参数和结果，1,000 个物理分量通过，1,001 个被拒绝。[规划测试](../../compiler/lir-lower/src/tests/wasm.rs)覆盖零大小参数、边界及结果超限。[闭包调用](../../tests/fixtures/compiler-correctness/wasm-gc/signature-limit/fixture.toml)的显式参数展开为 1,000 个分量，计入环境后为 1,001，编译器在发射前报告 E2205。 |
| R4 共享操作和控制流 | [原生调用](../../compiler/codegen/src/tests/exceptions.rs)只在正常边定义结果，[Wasm 捕获值](../../compiler/lir/src/dataflow.rs)只在异常边定义，后者还覆盖两条边汇入同一个块的情形。在独立目录重新构建两套系统库及原生 runtime，离线运行 [core 消费测试](../../sysroot/src/scoop.core/consumer-tests/)，原生通过 161 项，Wasm GC 通过 148 项。[三 Cone 应用](../../tests/fixtures/driver/wasm-gc/app)在原生及两个引擎上分别以 debug、release 运行，均输出 `共享`、`46`、`42`、`9`。 |
| R5 目标差异 | [原生布局测试](../../compiler/lir/src/value_layout/geometry/tests.rs)用 4 字节托管引用和元数据指针配合 8 字节代码地址，核对 12 字节对象头、接口目录和方法槽。另测托管引用与元数据指针宽度不同的布局。[memory64、table32 对照](../../compiler/lir-lower/src/tests/wasm.rs)核对源码地址上限、参数、结果、数组列和线性字段的 i64、i32 分量。两者仅验证布局及其使用者，没有新增发行目标。 |

另用[签名用例](../../tests/fixtures/compiler-correctness/wasm-gc/signature-limit/program.scoop)的变体检查 R3 正向边界。将 999 个 Int 分到两个实参（512 和 487），加上闭包环境恰好 1,000，两引擎在 debug 和 release 下都能读出首尾值。若 999 个 Int 放入单个 `Payload`，该程序还会具体化 `Continuation<Payload>.resume`，其接口接收者占两个分量，编译器对这个入口报告 1,001。将单个聚合缩到 998 后两引擎均通过。

工作区使用同一套补丁版 LLVM。格式检查和 Clippy 通过，保留已有警告。配置 `SCOOP_TEST_WASM_JS` 后，`cargo test --workspace --locked --no-fail-fast` 通过 6,730 项，0 失败。默认忽略的 3 项工具链测试在配置鸿蒙 SDK 和 LLVM 调试工具后单独通过。fixture 规则单测执行 86 项，跳过 4 项。脚本单测执行 60 项，跳过 3 项。

全量 CLI 使用同一提交的 release 工具、开发 sysroot 和独立缓存。`python3 tests/run_fixtures.py --all --jobs 8` 选中 4,333 组，首轮通过 4,301 组，31 组不适用于本机。`deployment` 的检查脚本缺少 `cbor2`。按[开发依赖](../../tests/requirements-dev.txt)配置解释器后，重跑 `--filter deployment --filter 'wasm-gc*'` 的 8 组全部通过。两轮按用例去重，适用的 4,302 组、4,570 个变体均通过。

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
