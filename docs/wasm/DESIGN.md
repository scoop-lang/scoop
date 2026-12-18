# 共享 LIR 与 wasm32 GC 目标设计

2026-12-18。配套阅读 [LIR 与模块重构](LIR-REFACTOR.md)和[分阶段实施计划](IMPLEMENTATION-PLAN.md)。当前已交付的行为以[语言规范](../specs/SCOOP-SPEC.md)、[运行时规范](../specs/SCOOP-RUNTIME-SPEC.md)和[编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md)为准。[验证记录](VALIDATION.md)列出已运行的命令、环境与限制。

本文记录首版目标。后续新增的按需 C/C++ 链接、共享内存与函数表、托管回调、浏览器挂载及其现行限制见[互操作与 Web 设计](web/DESIGN.md)和[验收记录](web/VALIDATION.md)。

## 1. 目标与范围

首个新目标是 **wasm32 GC**。Scoop 继续按 Cone 独立编译，消费目标专用的预编译 `scoop.core.slib` 和普通库，输出单个可实例化的 WebAssembly 核心模块。浏览器和 Node.js 共用模块与同一组宿主接口。普通程序的对象、数组、装箱值、闭包和协程帧由 Wasm 引擎回收。程序内保留语言所需的类型信息、分派、初始化和异常逻辑。

三项架构决策约束整个实施过程。

1. 保留 Parser → HIR → MIR → LIR → Codegen。原生和 Wasm 共用一套 MIR 遍历、LIR 函数和控制流、值操作、分派关系与依赖选择。LIR 结束前绑定具体存储、调用和所需的 GC／异常协议。发射器不反推 MIR。
2. 把值的组成（`ValueShape`）、存储位置与布局（`LocalStorage`、`StorageLayout`、`wasm::Place`）、调用传递（`CallAbi`）分别建模。同一个值可以同时有分量表示和可观察的字节布局。按每项操作需要的事实选择实现，不能由目标名或“机器字长”推导全部表示。
3. 预览阶段允许直接修改源码合同、ABI、`.slib`、工具协议和缓存格式。变更时更新所有生产者和消费者，重建受影响的资源。只维护当前格式，不做新旧双读、旧入口转发或跨版本互通。同一次构建仍须检查真实的目标、类型和 ABI 相容性。

普通 wasm32 暂缓。wasm64 GC、普通 wasm64、32 位原生目标均用作设计对照。首版不为它们登记 triple、构建 runtime 或增加空实现。WASI、组件模型、跨实例共享托管堆和通用 JS 互操作另行立项。

首版的单模块输出和外部调用限制仍适用于当前工具链。[C/C++ Cone 与浏览器 UI 设计](web/DESIGN.md)规划在同一目标上按可达的 C 入口选择纯模块或双模块应用。先以 math 验证标量调用，regex 阶段再统一混合程序的线性内存。函数指针 ABI、离屏绘制和常驻浏览器宿主的后续验收见[实施计划](web/IMPLEMENTATION-PLAN.md)。

## 2. 用不同目标检验边界

下面的普通 Wasm 指用线性内存表示托管对象、由语言运行时自行管理的方案。表内未交付目标只说明设计约束。指针列的单位为位。

| 目标 | `Ptr<T>` | 静态函数指针的表示 | 托管值 | 对象访问与回收 | 复用重点 |
| --- | ---: | --- | --- | --- | --- |
| 现有 Native64 | 64 | 64 位代码地址 | 可移动对象指针 | 字节偏移、Immix、原生栈根 | LLVM、原生 ABI 与 runtime |
| 假想 Native32 | 32 | 由目标 C ABI 确定 | 假设为 32 位对象指针 | 同类字节布局，需适配实际栈根与 collector | 复用原生布局算法，另定过程 ABI 和机器合同 |
| 普通 wasm32 | 32 | 通常为 table32 索引 | 线性内存中的地址 | 字节偏移、自有回收与根管理 | 字节布局和 Wasm 发射 |
| 普通 wasm64 | 64 | 按选定表和外部 ABI | 线性内存中的地址 | 同上 | 同上 |
| **wasm32 GC** | **32** | **table32 索引** | **Wasm typed ref** | **字段索引、引擎 GC** | **共享字节布局处理裸地址，托管存储采用 Wasm 类型** |
| wasm64 GC | 64 | 按选定表和外部 ABI | Wasm typed ref | 与 wasm32 GC 相同 | 沿用 GC 类型、指令和 EH，替换线性地址相关的计划 |

### 2.1 相同位宽与相同 ABI 是两个判断

用 Clang 22.1.8 分别为下列目标编译 C 结构体 `Buffer`，字段依次为 `void *data` 和 `long long length`，再检查按值接收并返回它的函数。对应 Scoop 的 `@CLayout`、`Ptr<Byte>` 和 `Long`。下表是本轮编译器探查结果，单位为字节，不代表已在目标机器执行。

| Clang target | 指针大小 | `length` 对齐 | `length` 偏移 | 总大小 | Clang IR 中的形参 / 结果 |
| --- | ---: | ---: | ---: | ---: | --- |
| `aarch64-apple-darwin` | 8 | 8 | 8 | 16 | 两个 i64 的数组 / 同形返回 |
| `x86_64-pc-windows-msvc` | 8 | 8 | 8 | 16 | 间接副本 / 隐藏结果地址 |
| `armv7-unknown-linux-gnueabihf` | 4 | 8 | 8 | 16 | 两个 i64 的数组 / 隐藏结果地址 |
| `i686-unknown-linux-gnu` | 4 | 4 | 4 | 12 | 拆为指针与 i64 / 隐藏结果地址 |
| `wasm32-unknown-unknown` | 4 | 8 | 8 | 16 | byval / 隐藏结果地址 |
| `wasm64-unknown-unknown` | 8 | 8 | 8 | 16 | byval / 隐藏结果地址 |

i686 与 ARMv7 足以区分指针大小和 i64 对齐。ARMv7 与 wasm32 则说明相同的字段偏移不能决定调用方式。Windows x64 的 C `long` 仍为 4 字节。Scoop `Long` 始终为 8 字节。Wasm 的 C 调用约定参照 [Basic C ABI](https://github.com/WebAssembly/tool-conventions/blob/main/BasicCABI.md)，内部 Scoop 调用可采用自己的 Wasm 多值签名。

### 2.2 Wasm 内部也有多种宽度

[Wasm 3.0](https://webassembly.org/news/2025-09-17-wasm-3.0/) 允许 memory 与 table 各自选择地址类型。[引用的物理表示不可观察](https://webassembly.github.io/spec/core/intro/overview.html)，[GC array 的构造长度、下标与长度结果使用 i32](https://webassembly.github.io/spec/core/valid/instructions.html)。即使启用 memory64，也不能推导 `array.len` 返回 i64。

调研时在本机 Node.js 26.15.0 的 V8 与系统 JavaScriptCore 上分别实例化了 memory32／64 和 table32／64 的四种组合。各组合均完成线性内存读写，`memory.size` 和 `table.size` 按各自地址类型返回，`array.len` 均为 i32。给 `array.new_default` 传 i64 长度均被拒绝。两个引擎也都通过了包含循环引用及数组保活的 GC 探查、`call_ref` 和携带原对象的 `try_table` 探查。这些是独立 Wasm 小模块的结果，Scoop 端到端验收另见实施计划。

## 3. 目标选择与编译路径

Scoop 已登记目标 `wasm32-unknown-wasmgc`，源码条件为 `arch = "wasm32"`、`os = "none"`、`env = "wasmgc"`。这是 Scoop 的构建目标名，不把它传给 Clang。模块使用单个非共享 memory32，静态函数表采用 table32。以 Wasm GC、typed function references、multi-value、标准 EH 和用到的块内存操作为执行基线。执行器按实际模块报告装载错误。构建、链接不依赖本机有可运行该模块的引擎。

沿用[静态目标目录](../../compiler/target-data/targets.toml)和[已有组合设计](../target-refactor/COMPOSITION.md)。编译宿主、输出 target 和运行 provider 分开选择。为 Linux 或 macOS 构建的编译器可以生成相同目标模块。Node 和浏览器只要消费相同 import 合同，就共用同一套目标库。

[开发环境](../../scripts/README.md#wasm-gc-开发环境)可直接建立预编译库。`scoop check` 和 `scoop doc` 按目标选择源码与声明。`scoop build`、`scoop link` 产生目标产物，`scoop run`、`scoop test` 使用 PATH 中的 Node.js。自定义宿主可按[安装说明](../../scripts/distribution/README.md#wasm-gc)使用随包发布的 `host.mjs`。

### 3.1 从 concrete MIR 到目标产物

```text
AST → Export HIR + LocalConcreteHir → concrete MIR
    → 依赖需求（lir-lower）→ 选择依赖（driver 调用 slib）
    → LIR prepare（值、位置、存储、逻辑分派与签名请求）
    → ABI planning（整组参数与结果）
    → LIR complete（正文、清理、目标协议、导出与定义）
         ├─ LLVM 发射原生对象
         └─ Wasm 发射可重定位定义
    → 每个 Cone 的目标专用 .slib
    → 共享依赖顺序、ODR 提供方顺序和可达性遍历
         ├─ 原生工具链
         └─ Wasm 模块组装
```

每个目标各运行一次相同的公共算法，生成该目标自己的完整 LIR。依赖需求由 `lir-lower` 从已绑定的 MIR 和目标规则得出，driver 只编排选择和读取。prepare 和 complete 仍是现有 LIR 阶段的两个步骤。无需增加 IR 层或为每个目标复制一套 lowering。

HIR 负责目标相关的语言诊断。MIR 保留求值顺序、数组边界检查及其异常边、取址位置的生存期、挂起与清理语义。共享循环分析和合法的通用变换，按原生 GC 要求单独启用轮询和相应的循环分块。LIR 决定具体的字段访问、调用及 GC／异常实现。目标发射器分别完成 LLVM 和 Wasm 指令选择。

### 3.2 同一个值可以有多种存储

以 §2.1 的 `@CLayout Buffer` 为例。它的逻辑字段始终是 `data` 和 `length`。在 wasm32 GC 上，下面这些需求可在同一函数中同时出现。

| 场景 | 由谁决定 | wasm32 GC 示例 |
| --- | --- | --- |
| 字段投影、整值复制 | `ValueShape` 保留字段身份、类型和快照要求 | `data` 为裸地址，`length` 为 Long。复制须保留可观察的 padding |
| 未取址的局部、class 字段、数组元素 | 存储投影把值映射到具体位置 | 可以存入多个 local、GC struct 字段或按分量组织的数组。可观察的字节须随值保存 |
| `addressOf(buffer)` 与指针别名 | MIR 确定位置的身份与生存期，LIR 选择可寻址存储 | 16 字节、8 对齐。后续读写共享该位置，已取得的副本保持原值 |
| 函数传参与返回 | `CallAbi` 使用值的组成，必要时读取字节布局 | 可用两个 i64 携带完整记录。被调者若取址须有自己的副本 |
| `sizeOf / alignOf` | 查询目标规定的可寻址字节布局 | 返回 16 和 8，与函数参数个数及 GC 内部字段数无关 |

签名分类以前保留决定操作的类型事实，包括窄整数的符号、引用的堆类型及可空性、具体接口身份、函数签名和调用模式。例如 `Int8` 和 `UInt8` 参数都用 i32 传递，同一字节 `0xff` 却要分别扩展为 -1 和 255。两者可以共享 Wasm 函数类型，各自的转换规则仍须保留。模块职责及迁移位置见 [LIR 与模块重构](LIR-REFACTOR.md)第 2～5 节。

### 3.3 复审后的操作边界

同一操作的绑定、求值顺序、快照时机和控制流后继由共享 lowering 决定。已绑定字段交给字节偏移、记录字节范围或引擎字段投影。操作数的整数种类、分量和堆类型随这些操作传递。Wasm 发射器负责局部编号和指令编码。举例来说，`Byte(-1)` 的分支键为原始位模式 `0xff`，与 i32 上的 -1 比较时按 Byte 规则统一解释。取址的两个 Int 组成的值写入数组时，先读取完整值，再按两列写入。没有分量的值也保留求值。

调用请求来自已绑定的函数、方法槽或函数值类型。定义、引用和动态调用使用对应的完整逻辑签名，实际分类仍由各自的 ABI 规划器完成。十层二元值嵌套可以组成包含 1024 个 Int 的单个实参，加上闭包环境会产生 1025 个物理参数。首版按实测 V8 和 JavaScriptCore 的共同边界，参数和结果各最多 1000 个物理分量。超限在发射前报告 E2205，包含入口、实际数量和上限。这个上限按实际发射的每个入口单独检查。闭包的环境占一个参数，具体化的 `Continuation<T>.resume` 的接口接收者占两个分量。即使调用处本身没有超限，关联的定义也可能超限。无需为所有聚合增加间接传递。

目标选择把数据地址上限送到 HIR 和语言服务。调用、数组列与字节存储分别读取数据地址和函数表索引的表示。用 memory64、table32 的组合检查时，同一个 `(Ptr<Int>, FunPtr<F>)` 会产生 i64 和 i32 两个分量。这个测试不涉及 memory64 的指令发射、宿主接口或产物发布。

原生与 Wasm 共用动态调用的接收者解析和实参求值。函数体、启动入口和调用点通过请求 ID 读取各自的 ABI 计划。函数桥可以和同签名的闭包共享分类，分派时仍保留各自的入口。静态函数指针的调用模式仍由调用点携带。原生根据模式选择调用协议，Wasm 根据函数类型发射间接调用。

Wasm 的栈值、压缩列和字段起点遵循相同的分量顺序。仅含 Unit 字段的结构体返回零个物理分量，调用在 LIR 中仍定义该结构体类型的结果。String 和字节数组可以有相同的物理结构，复制时仍须分别使用源与目标的堆类型。

具体改动与复现边界见[模块重构 §9](LIR-REFACTOR.md#9-复审后的模块调整)及[实施计划](IMPLEMENTATION-PLAN.md)。

## 4. 源码可观察的布局

### 4.1 整数、裸指针与取址

- 所有目标保留 `Int/UInt` 32 位、`Long/ULong` 64 位，`Byte`、`Short`、`Char` 等沿用现有位宽。表达式的运算宽度由类型决定。Wasm locals 用 i32 承接窄整数，按相应有符号性截断、扩展或规范化。
- wasm32 GC 的 `Ptr<T>` 使用单个线性内存偏移，大小及对齐均为 4 字节。内存布局保留 0，裸地址必须非零。`Option<Ptr<T>>` 的 None 为 0，Some 与裸指针同形。`Ptr<Unit>` 仍是 opaque 数据指针。`Ptr<T>` 对 T 的递归 GC-free 限制不变。
- 保留 `Ptr<T>(raw: ULong)` 和 `toULong()`。前者在 wasm32 要求 `1..=0xffff_ffff`，已选中构造的常量 0 和 `0x1_0000_0000uL` 都在实参处诊断。动态值沿用 unsafe 前置条件，违反时行为未定义。不能把高位丢弃作为合法转换。后者零扩展，因此 `0xffff_ffff` 往返得到 `4294967295uL`。可表示地址不保证可解引用。
- `plus/minus/load/store` 的偏移继续是 `Long` 元素个数。合法负偏移按数学位移处理。ZST 乘积恒为零，各操作数照常求值。安全数组下标、分配大小、宿主范围等用宽值比较、检查乘加溢出并在转换前确认目标范围，不得先截断再检查。编译器内部的尺寸、序列化字段及计数器按各自用途保留宽度。
- 只给实际可取址的 GC-free place 分配线性存储。局部、形参和方法 `this` 按原有副本语义物化，保留独立、对齐、在观察期内稳定的地址。全局使用独立的静态区域。`@CLayout` 复制保留可观察 padding，包括取址写入后的整值传递、装箱与返回。不可把 Wasm local 的临时副本冒充原变量地址。
- `FunPtr<F>` 与 `GCLeafFunPtr<F>` 使用 4 字节、4 对齐的函数表索引，0 留给 None。保留签名、调用模式及对 `::name` 的限制，按已验证签名发射 `call_indirect`。两个类型不互换身份，也不开放整数构造。首版覆盖模块内静态函数和已有合法值的调用。显式 `asFunPtr / asGCLeaf` 只改变调用合同，沿用后者的 unsafe 要求。普通闭包用带环境的托管对象及 `call_ref`，不进入该指针表。
- `@Global` 的 GC-free 裸存储位于实例的静态区。Wasm GC 在声明处拒绝 `@ThreadLocal` 和外部全局存储，见[语言规范 §13](../specs/SCOOP-SPEC.md)。普通顶层属性仍通过已绑定访问器访问，托管引用保存在引擎可追踪的槽中，不开放取址。

### 4.2 `sizeOf` 和 `alignOf`

两个 intrinsic 共享一条目标规则。首先按现有语言检查 `T : value`。原生目标继续接受含引用字段的值。**wasm32 GC 额外要求 T 的具体存储递归 GC-free，具有目标定义的字节布局。** 查询结果均为 `ULong`，反映 T 在可寻址存储中的大小与对齐。编译器使用寄存器、拆分参数或采用 GC 数组作为容器不改变此结果。该规则独立于 T 能否出现在外部 C 签名中。

| 实例化实参 T | wasm32 GC 查询 | 理由 |
| --- | --- | --- |
| `Ptr<Byte>`、`Option<Ptr<Byte>>`、合法的 `FunPtr<F>` | 大小 4，对齐 4 | 目标已定义零 niche 和物理宽度 |
| `Long`、`Double` | 大小 8，对齐 8 | 标量布局 |
| §2.1 的 `Buffer` | 大小 16，对齐 8 | 包括字段之间的 padding |
| `Unit`、普通 ZST | 大小 0，对齐为目标要求的正值 | 保留求值和逻辑身份 |
| `Option<Int>`、`MaybeUninit<Buffer>`、GC-free tuple | 允许，按实际布局求值 | 无需增加 C-FFI-safe 条件 |
| 含 `String` 字段的 struct、`Option<String>`、`MaybeUninit<String>` | 两项均拒绝 | 槽中可能有引擎引用，即使当前为 None 或 uninit |
| 某个变体含引用的 enum | 两项均拒绝 | 由完整具体类型决定，不能依赖当前变体 |
| `Phantom<String>` 且 T 从未进入实际存储 | 允许 | 只考察参与表示的参数 |
| 直接查询 `String`、接口或数组 | 所有目标均拒绝 | 本来就不满足 `value` |

HIR 对已知具体类型在查询表达式上报告错误。模板内的 `sizeOf<T>()` 或 `alignOf<T>()` 保留绑定和位置，沿已有 GC-free 条件传播路径传至具体化点，涵盖别名、缺省实参、嵌套泛型和跨 Cone 消费。以调用处为主位置，附定义处的查询和首条含引用的字段或变体路径。建议诊断形如 `sizeOf<Entry>() requires a GC-free value on wasm32-unknown-wasmgc because Entry.name contains String`。直接调用与经依赖调用在 `check` 和 `build` 一致。只有查询受限，声明、传递和使用 `Entry` 本身仍合法。不得返回指针宽度、0、估算值或运行时错误作为替代。

## 5. Wasm GC 的对象和值

### 5.1 引用、分派与构造

引擎负责对象分配、追踪、屏障、移动和根更新。只将可达引用保存在引擎能追踪的字段、数组、locals、操作数栈、globals 或表中。禁止把 GC ref 写成整数存入线性内存。没有 Scoop 对象头的 GC 状态字、Immix、TLAB、卡表、pin 帧、LLVM statepoint 或原生机器栈根。`@NoGC` 继续约束 Scoop 正文的引用操作与效果，不承诺禁止 provider 自行收集。

普通 class 按基类前缀和自身字段生成 GC struct，利用 Wasm subtype 表达类继承。每个可作为 `Any` 的具体对象带有到实际类型信息的引用或索引。分派所需的类型信息在用户初始化之前可用。一次构造只分配一个最派生对象。需要分阶段写入的引用字段使用可空内部槽，按既有构造规则初始化，读取源语言非空值时由已知初始化条件保证有效。自引用、互递归类型和闭包环境在链接时组成递归类型组。

Wasm 类型等价可能合并结构相同的定义。调研中两个独立声明、字段相同的 struct 在两个引擎上都通过了彼此的 `ref.test`。Scoop 继续用既有 exact type、实例化实参、继承与接口关系决定 `is/as/as?`、catch 和拆箱。链接时可给入选的精确类型分配紧凑编号，编号只在当前模块内有效。`ref.test` 或 `ref.cast` 只能在已满足源码类型语义的路径上使用。

接口值由对象 ref 与接口表 ref 组成。`===` 和判空只看对象分量。公共[逻辑分派](../../compiler/lir-lower/src/dispatch.rs)处理方法来源、父接口槽、默认实现和菱形继承。原生把结果投影为表偏移。Wasm 在链接时对每个实际使用的视图建表，以对象的名义类型编号选择对应表项。父接口转换沿用同一个对象并取目标视图。方法字段带有完整函数类型，只有可达槽及其实际实现会进入模块。类虚调、接口调用和闭包均可根据需要适配 receiver 后经 `call_ref` 调用。

闭包对象包含捕获字段，调用入口由具体闭包类型及其函数视图确定。函数子类型比较保留普通与 suspend 的区别、receiver、参数逆变与结果协变。擦除后相同的调用签名不能决定源码类型相容性。值上转成 `Any` 或接口时按装箱规则物化对象，拆箱、值 receiver 和接口 thunk 取得值快照。

### 5.2 值、数组与字符串

| 值或容器 | Wasm GC 存储策略 | 关键约束 |
| --- | --- | --- |
| struct / tuple | 递归展开成有序分量，支持多个局部、字段、参数和返回值 | 不因复制或嵌套产生对象身份。按源码顺序先取得各分量的快照 |
| 整型 enum、niche enum | 沿用底层标量或可空分量 | `Option<Ref>` 只在引用允许为空时用 null。嵌套 Option 不重复消费同一 niche |
| 普通 tagged enum | tag 和变体载荷分量。首版对不同类型的引用分槽 | 清空不活动引用，不能把引用和数值叠在同一字节区 |
| `MaybeUninit<T>` | 与 T 对应的可清零槽，内部引用可空 | uninit 清零并释放旧引用。不额外增加初始化标记，不继承 T 的 niche |
| 标量数组 | GC array，布尔与窄整数按需使用 i8／i16 packed storage | 按符号扩展读取，保留浮点位型 |
| 引用数组 | 单个引用分量用 GC 引用数组，初始化期间允许内部空槽 | 数组对象与其元素各自保持 identity |
| 多分量元素数组 | GC-free 值、含引用的值、接口视图共用一个有 identity 的容器，按存储分量组织后备 GC 数组 | 不逐元素装箱。对 `@CLayout` 等按完整字节复制的部分保留包含 padding 的分量 |
| ZST 数组 | 仅保留对象身份和 i64 逻辑长度 | 无元素存储。初始化、越界、右值副作用、迭代和复制仍按逻辑长度执行 |
| String | 不可变包装对象和 GC 字节数组 | UTF-8，允许 U+0000。按标量索引，字节长度可常数时间取得 |

[语言规范 §10.1](../specs/SCOOP-SPEC.md)规定原生值数组保持现有连续布局，Wasm GC 普通数组保证按索引访问的值语义与不逐元素装箱。连续字节在合法借用期间可观察。GC-free 只决定能否借出或查询字节布局，不自动选择另一套数组算法。首版复用分量存储。只有字节可观察性确有要求或实测有收益时，才为具体元素引入专门的连续字节后备。

MIR 先按源码顺序求值并完成逻辑边界检查。多分量写入使用已取得的整值快照，各分量写入之间没有可重入调用。部分字段更新保留其余分量。重叠拷贝先确定方向或快照，转换为不同数组产生新的 identity。`ArrayList<T>` 实际依赖 `MutableArray<MaybeUninit<T>>`，清空、移除和扩容必须一起验证。

长度与索引在源码保持 `Long`。容器保存 i64 逻辑长度，GC 数组列使用 i32 计数。只有通过逻辑检查后才转换物理下标，`2^32 + 1` 不得变成下标 1。分配时按实际后备数组的元素数检查，借出时另查连续区的字节容量。超过可表示范围走分配溢出路径，provider 实际分配失败按宿主资源失败处理。不得把物理元素数限制施加到 ZST。

### 5.3 裸地址借用

`pin(object)` 要求真实对象地址，Wasm GC 不具备该能力。作用域借用只向 callback 暴露 GC-free 元素或只读 UTF-8 字节。[Wasm 借用实现](../../compiler/codegen-wasm/src/body/borrow.rs)按以下规则暂存数据。

1. 最外层借用在可回收的线性临时区取得对齐的连续存储。按逻辑索引将分量打包成目标的字节布局，保留可观察的 padding。先检查元素数乘 stride 和实际地址范围。空区间与 ZST 也返回非零、符合对齐的地址，空区间不可解引用。
2. 以同一数组或字符串的对象身份复用活跃借用。嵌套借用保持同一地址，内层退出不能结束外层生命周期。只读数据可继续从原存储读取。
3. 借用中的 `MutableArray` 以线性区为唯一可写存储。普通别名的 get、set、部分字段写、复制和嵌套调用都访问该区。指针写入后同一 callback 内立即可见，反向亦然。访问计划必须覆盖优化后的批量操作。
4. 最外层在正常或抛异常退出时提交可变内容并回收临时区。该过程不调用用户代码，不需要重新分配托管存储。跨借用期间保留对象 ref。内存增长后宿主重新取得视图，Wasm 内的合法偏移保持不变。

此设计有复制成本。普通字符串扫描、数组访问和托管对象传递不走借用路径。通用对象 pin、长期持有其原始地址、借用包含引用的元素都不开放。

## 6. 执行合同和 core

### 6.1 单线程、异常及协程

每个实例只有一个执行线程。实例内的普通原子 load/store、交换、CAS 保留单次求值、返回值和引用 identity，目标无需跨线程原子指令。保留内存序的静态检查。单线程的读改写序列内部不得调用用户或宿主代码。首版不提供跨 worker 的对象共享、阻塞池、线程创建和原生 TLS。线性内存的 threads 特性不能直接用于跨线程共享 GC 对象，相关标准工作见 [Shared-Everything Threads](https://github.com/WebAssembly/shared-everything-threads/blob/main/proposals/shared-everything-threads/Overview.md)。

需要语言异常时模块只定义一个 Scoop 异常 tag，携带原始 `Throwable` 引用。用标准 `try_table` 连接 MIR 已经确定的正常、异常与清理后继。catch 先捕获该 tag，再按语言类型关系匹配。重抛和跨挂起保存都保留原对象。正常、返回、抛异常及循环跳转退出的 finally 恰好执行一次。宿主终止、未预期的宿主异常和 Wasm trap 不转成 Throwable。除零、失败的 `as`、失败的 `!!` 和下标越界必须先走语言检查，signed `MIN / -1` 返回 MIN。不得指望用 catch 捕获引擎 trap。

沿用 MIR 的 continuation、frame、挂起状态、恢复胜者和 pending action。当前 TaskContext 放在实例内有类型的 global，切换与恢复遵循[运行时规范](../specs/SCOOP-RUNTIME-SPEC.md)第 8～9 章。frame 保存真实存活的值和仍能通过指针观察的位置，恢复后清掉已消费的引用。

例如先取 `p = addressOf(x)`，挂起后只执行 `p.load()`。MIR 在构造 frame 前就必须保留 `x` 的位置，即使没有直接读取 `x` 的表达式。正常读取、指针读取和挂起后的写回都访问原位置。原生和 Wasm 共用这一规则。Wasm 在挂起时退出当次临时线性栈帧。跨挂起仍可观察的位置从首次取址起使用独立的稳定区间，在完成、失败或取消实际退出作用域时释放一次。若 continuation 被放弃且永不恢复，这些线性区间可能保留到实例销毁。具体处理见[重构说明第 3.2 节](LIR-REFACTOR.md)。

只支持在入口生命周期内由 Scoop 代码驱动的单线程恢复。返回宿主后由 Promise 再进入、异步导出和跨线程恢复留给下一项宿主设计。

### 6.2 模块和宿主之间的最小接口

以下命名和签名为首版提案。独立 JS 适配器与目标资源一起分发，Node 和浏览器提供相同 import，测试 runner 可替换输出和参数来源。无宿主直接读取托管对象的接口。

| 方向 | 名称 | Wasm 签名或种类 | 约定 |
| --- | --- | --- | --- |
| 导出 | `memory` | 非共享 memory32 | 只通过约定的偏移和长度交换字节 |
| 导出 | `scoop_main` | `() → i32` | 每次运行实例化新模块实例，宿主只调用一次，取得完整 Int |
| 导入 | `scoop_host.write` | `(i32, i32, i32) → ()` | 流 1 或 2、偏移、字节数。同步消费全部字节，不持有视图或回调 |
| 导入 | `scoop_host.flush` | `(i32) → ()` | 刷新指定流。无缓冲宿主无需积累数据 |
| 导入 | `scoop_host.arg_count` | `() → i32` | 包括索引 0 的模块显示名，数量在非负 Int 范围内 |
| 导入 | `scoop_host.arg_size` | `(i32) → i32` | 指定参数的原始 UTF-8 字节数，不含终止符 |
| 导入 | `scoop_host.arg_read` | `(i32, i32, i32) → ()` | 参数下标、目标偏移、上述精确长度。一次运行的参数内容固定 |
| 导入 | `scoop_host.exit` | `(i32) → ()` | 宿主终止本次运行并保留退出码，绝不返回模块。若错误返回，立即 trap |

只保留最终程序实际引用的导入。偏移和字节数按无符号 i32 解释，JS 适配器按当次 `memory.buffer` 建立视图并检查范围。流接口以字节为单位保留 LF、NUL 和非 ASCII 内容。宿主如需分段解码，保持流式 UTF-8 状态。浏览器将进程语义限定于本次实例执行，不能关闭页面。`exit` 与语言 trap 经专用终止路径离开，不能被源码 catch，也不能意外执行 finally。CLI 将完整状态映射到宿主允许的进程退出码，测试同时检查模块的原始 i32 结果。

测试程序另可导入 `scoop_host.test_event(i32, i32) → ()`，同步提交一条现有测试事件的字节区间。测试宿主负责按用例选择、独立实例和输出归属。`useProcess = true` 由 Node runner 在独立宿主进程执行。普通应用不依赖这个入口。

模块不在实例化的 start 中执行用户代码。宿主先绑定导出的内存，再调用 `scoop_main`。入口先建立入选的类型、表、常量及全局槽，再建立根 Context，按既有跨 Cone 顺序执行 eager 初始化，lazy 单例保留循环检查、结果和失败对象。带参 main 只在前序成功后严格解码参数。四种 main 入口按语言规范 §12.4.4 返回，Unit 对应 0。参数失败报告下标，初始化失败不进入 main。异常逃逸打印实际类型及必要路径，语言级失败返回 1，刷新输出。宿主装载失败、引擎资源失败或内部 trap 由 runner 单独报告，不伪装成程序正常返回。

### 6.3 core 和测试库的真实依赖

以[现有 core manifest](../../sysroot/src/scoop.core/Cone.toml)的源文件选择机制拆分实现。共享声明、泛型正文和算法只保留一份。专属实现由目标条件选入，系统库与普通 Cone 使用相同的编译管线。

| 现有路径 | wasm32 GC 的处理 |
| --- | --- |
| [输出](../../sysroot/src/scoop.core/platform/wasmgc/io.scoop)、[实参](../../sysroot/src/scoop.core/platform/wasmgc/program_arguments.scoop)、[退出](../../sysroot/src/scoop.core/platform/wasmgc/process.scoop) | 保留 `print/println` 及四种 main 的语义。将字节后备换为目标内建操作和上表导入，保持 `__scoopProgramArguments` 的已解析入口 |
| [十进制整数](../../sysroot/src/scoop.core/src/integer_decimal.scoop)、[浮点文本](../../sysroot/src/scoop.core/src/floating_text.scoop) | 整数复用 GC-free 局部取址。浮点保留既有拼写和最短表示规则，[Ryu 数字生成](../../sysroot/src/scoop.core/platform/wasmgc/ryu.scoop)移植自仓库内的 C 实现，避免依赖 JS 数字转字符串 |
| [UTF-8](../../sysroot/src/scoop.core/src/utf8.scoop)、[字节借用](../../sysroot/src/scoop.core/src/data_borrow.scoop)、[C 字符串](../../sysroot/src/scoop.core/src/cstrings.scoop) | 复用严格／宽松解码、复制和 `withCString` 正文。保留其嵌入 NUL 检查和末尾补零。将 `strlen` 依赖从公共声明拆出，按需在合法线性地址上读取 |
| [ArrayList](../../sysroot/src/scoop.core/src/array_list.scoop)、[原生原子值](../../sysroot/src/scoop.core/platform/native/atomic_values.scoop)、[Wasm 原子值](../../sysroot/src/scoop.core/platform/wasmgc/atomic_values.scoop) | 覆盖未初始化槽和引用清除。把 `coreAllocationOverflow` 接到同一目标的分配溢出路径，去除原生 `scoop_rt_allocation_overflow` 依赖。单线程原子操作保留原语义，去除系统 `sched_yield` 依赖 |
| [GC 接口](../../sysroot/src/scoop.core/platform/native/gc.scoop)、[回调](../../sysroot/src/scoop.core/src/foreign_callback.scoop)、[阻塞协程](../../sysroot/src/scoop.core/platform/native/coroutine_blocking.scoop) | 按目标选择源和 HIR 必需声明集。[Wasm 版 gcAdjustPressure](../../sysroot/src/scoop.core/platform/wasmgc/gc.scoop) 为无操作，参数仍求值一次。首版不提供 pin、显式 GC handle、强制收集／统计、nursery 参数、native 回调及依赖它们的 blocking 操作。保留普通 suspend、任务与取消。[任务执行](../../sysroot/src/scoop.core/platform/wasmgc/executor_task.scoop)沿用公共 executor 协议 |
| [scoop.test](../../sysroot/src/scoop.test/Cone.toml) | 保留断言、测试目录、选择、事件和失败语义。测试宿主按用例创建实例并收集输出，实例外控制超时及异常终止。移除该目标对 POSIX／Windows 进程及捕获 C 源的要求 |

首版显式诊断不支持的 `release` 块、任意外部库及原生声明、native-app、动态库、原生调试栈、GC stress 和 PGO 选项。目标默认关闭原生栈快照，`printStackTrace` 采用已有关闭时的行为。`dispose/close/use` 和 finally 保持可用。GC 不提供原生对象销毁时回调，不能把宿主的非确定性 finalizer 当作 release。涉及移除的公共入口以条件选源和普通名称解析体现，不能用返回假地址或伪造 GC 数据的实现维持接口。

## 7. 目标产物与验证范围

从 `ConeLirOutput` 开始分离目标载荷。共同保留类型与定义身份、Strong／ODR 归属、调用合同、初始化依赖和实际引用。原生分支负责 scan、registration、stackmap、image 和原生符号。Wasm 分支产生可重定位的类型、函数和数据成员，沿用相同的实体身份与定义选择。不能等到发射器入口才剥离原生要求。详见 [LIR 与模块重构](LIR-REFACTOR.md)第 7～8 节。

沿用目标专用 `.slib`、静态依赖闭包和最终结果缓存。generic 正文仍在定义处绑定，普通非泛型正文只由 provider 生产。链接器对保留的定义统一分配模块内编号。

[实施计划](IMPLEMENTATION-PLAN.md)记录 W0 至 W6 的依赖和验收。最小 [Counter 专测](../../compiler/lir-lower/src/tests/wasm.rs)覆盖同一函数内的引擎引用、直接调用和线性地址。正式验收使用[三 Cone 应用](../../tests/fixtures/driver/wasm-gc/fixture.toml)以及[测试宿主 fixture](../../tests/fixtures/driver/wasm-gc-test/fixture.toml)。

当前目标通过预编译 core、两个普通库和应用覆盖共享泛型实例、接口、数组、异常、输出与宿主参数。独立重链和命中沿用既有工具入口。[验证记录](VALIDATION.md)区分不依赖引擎的结构测试、真正运行的模块与原生回归。
