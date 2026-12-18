# LIR 与目标相关模块的职责重构

本文记录[共享 LIR 与 wasm32 GC 目标设计](DESIGN.md)的实现分工和复审要求。重构前的对照以主线 `eb7e7685c` 为基线。实施顺序见[分阶段实施计划](IMPLEMENTATION-PLAN.md)，实测结果见[验证记录](VALIDATION.md)。

后续的 [C FFI 设计](web/DESIGN.md#abi)沿用这里的值、存储、调用规划和定义选择。B1 提取两类目标共同的 C 签名请求和链接需求。B3 在[生产 SLIB 时确定函数指针 ABI](web/DESIGN.md#pointer-abi)。B5 在 [MIR 回调适配器](web/DESIGN.md#callbacks)分开调用语义与存储，使 Wasm 的异常始终保留为引擎引用。以下仍记录首版实现。

首先看三个入口。共享的[函数遍历](../../compiler/lir-lower/src/function/operations.rs)决定求值和控制流顺序，[原生投影](../../compiler/lir-lower/src/function/native.rs)与 [Wasm 投影](../../compiler/lir-lower/src/function/wasm.rs)提供不同的内存和调用操作。输出都是 [Module](../../compiler/lir/src/module.rs) 与 [Function](../../compiler/lir/src/function.rs)，以类型参数绑定完整的目标载荷。Wasm 的目标类型、值分量、操作和调用计划见 [lir::wasm](../../compiler/lir/src/wasm.rs)。

## 1. 边界与取舍

[实现规范 §2](../specs/SCOOP-IMPL-SPEC.md)把 concrete MIR、LIR 准备、ABI 规划、LIR 完成和发射分开，这个分工保留。变化发生在 LIR 能表达的物理表示，以及各模块获得的目标事实。

- **共享到具体操作。** 两个后端都需要的求值顺序、已绑定调用、值快照、投影、逻辑分派槽、正常和异常后继只下降一次。按不同 target 编译时各运行这套算法，各自保留完整结果。
- **按用途选择实现。** 裸指针运算取地址域，字段访问取存储投影，分派取表视图，调用取整签名，GC 与异常分别取实际回收和展开机制。一个函数可以读线性内存，也可以读 GC struct。普通 wasm32 将来可复用字节布局和 Wasm 发射，wasm64 GC 可直接复用引擎堆表示。
- **在信息完整处决定物理实现。** MIR 先确定位置和清理的可观察语义。表示规划保留类型身份和分量。具体存储与 ABI 分别消费这些事实。函数 CFG 确定后完成原生根和异常处理，最终入选的定义集合交给链接器编号。
- **只为实际使用者拆分。** 保留一份 `Module / Function / BasicBlock` 主体和共享操作。原生的内存、机器根、展开与对象文件细节进入专属分支。Wasm GC 有自己的类型和访问描述。无需再引入一层通用 IR、后端注册系统或六份架构实现。

分界位于 LIR 的 prepare 和 complete 内。此处仍有 MIR 绑定的字段、方法与精确类型，也已知道这次构建的地址域、对象表示和调用合同。这样，原生后端可继续使用偏移、写屏障与机器根，Wasm 后端可取得 GC struct、数组列、线性内存与调用类型。两者都能直接消费已经绑定的 LIR 操作。

## 2. 目标事实和模块归属

### 2.1 一个目录，按职责取用

[静态目录](../../compiler/target-data/targets.toml)登记实际支持的组合。[CompilationTarget](../../compiler/lir/src/target_selection.rs)区分 `Native(ValidatedLirTargetSelection)` 和 `WasmGc(GcTarget)`。[Rust 目录](../../compiler/target-data/src/catalog.rs)与 [Python 目录](../../scripts/target_catalog.py)按实际组合读取专属字段。[SourceTarget](../../compiler/identity/src/capability/target.rs) 将适用的源码和 core 规则（`SourcePlatform`）与数据地址上限分开传给 HIR 和语言服务。宿主与输出目标分别选择。

| 数据归属 | 内容 | 生产和消费 |
| --- | --- | --- |
| 目标身份与源码条件 | target ID、规范 triple、arch、os、env | `target-data` 组合，manifest、PM、driver、打包脚本消费。host 只决定运行哪套工具 |
| 语言层目标事实 | 地址可表示范围、布局查询规则、可用的 core／外部接口族 | driver 从已选目标投影到 HIR 输入。`hir-lower`、check、LSP 共用，前端不依赖 LLVM 或 LIR 实现 |
| 可寻址数据布局 | 端序、各标量 size/align、原始地址与静态函数指针的表示、实际地址空间的范围 | `lir` 定义数据，`target-data` 提供具体值。布局、裸指针和 C 存储规划消费 |
| 托管表示 | 直接指针及 metadata 布局、对象头与扫描规则，或 Wasm GC 堆类型与引用规则 | `lir-lower` 依据具体类型产生字段和数组计划。原生对象上限仅用于实际原生分配 |
| 调用和异常 | Scoop 调用分类、外部调用的可用种类、原生展开或 Wasm tag | codegen ABI 规划只读完整签名和物理表示，LIR 绑定调用及异常边 |
| 发射和最终组装 | Native 的 LLVM profile、frame、对象 machine、relocation、SDK、链接器，或 Wasm 的内存和表地址类型、模块特性、宿主 ABI | compiler 与 linker 各取自己的记录。宿主 JS 适配器不选择类型布局 |

[原生布局](../../compiler/lir/src/target.rs)与[后端合同](../../compiler/lir/src/backend.rs)仍要求完整的 LLVM、frame、EH 及对象格式组合。[GcTargetProfile](../../compiler/lir/src/wasm.rs)持有实际使用的目标身份与数据布局，Wasm 运行合同固定为 memory32、table32、引擎 GC 和标准 EH。地址宽度取自被访问的地址域，不能按宿主位宽、C `long` 或名称后缀补全。

### 2.2 代码迁移表

| 当前位置 | 迁移后的职责 | 迁走或删除的行为 |
| --- | --- | --- |
| [identity 的 ABI 数据](../../compiler/identity/src/abi_carrier.rs) | 保留指针种类、持久身份和 ABI 编码。需要宽度的物理 carrier 随实际规划结果编码 | 将 `Pointer(_) => 8` 和固定两个 eightbyte 的接口构造限定在适用的原生合同。寄存器分组留给原生分类器。identity 不反向依赖 target-data 或 lir |
| [target-data 布局](../../compiler/target-data/src/layout.rs) | 区分实际使用的标量、地址表示和原生前缀所需字段 | 公共路径不再假定 8 字节指针、16 字节原生栈对齐和原生对象上限。现有 Native64 可共享确实相同的常量 |
| [HIR core 合同](../../compiler/hir-lower/src/core_contract/mod.rs)和[指针检查](../../compiler/hir-lower/src/expr/constructors/ffi.rs) | 按目标绑定共同的 Ptr、布局查询、数组、字符串、协程声明及专属部分 | 不再对 Wasm core 强求原生 pin、GC 控制、ForeignCallback 和线程入口。不能把全部必需声明松成可选 |
| [MIR 借用](../../compiler/mir-lower/src/body/data_borrow.rs)、[协程](../../compiler/mir-lower/src/coroutine.rs)、[控制流](../../compiler/mir/src/control_flow.rs) | 保留一次求值、地址可观察期、跨挂起位置、清理关系和显式后继 | 分离 native pin frame、机器 unwind record 和实际栈存储。按值保存不能覆盖按位置保活的需求 |
| [MIR 优化](../../compiler/mir-lower/src/optimization.rs) | 公共循环识别、融合、检查消除与合法性分析 | 原生 poll 引起的计数器、分块和位置调整仅由有此需求的目标启用 |
| [依赖选择](../../compiler/driver/src/request/preflight/production/layout_selection.rs)与[全局存储](../../compiler/lir-lower/src/globals.rs) | `lir-lower` 从 MIR 产生依赖需求，driver 调用 slib 读取并选取，prepare 消费已选结果 | 删除 driver 中的布局角色分类和 TD／registration 推导，见 §7.1 |
| [LIR 准备](../../compiler/lir-lower/src/lowering/prepared.rs)与[完成](../../compiler/lir-lower/src/lowering.rs) | 统一安排身份、值、位置、签名请求、主体和目标收尾 | 拆出原生专属的 ABI 预处理、TD、C bridge、root gateway 与 image 数据构造 |
| [局部位置](../../compiler/lir/src/function/place.rs)、[存储分类](../../compiler/lir-lower/src/storage/mod.rs)与[装箱](../../compiler/lir/src/boxing.rs) | 普通值和内存操作消费存储投影。ABI 和原生根处理分别读取规划结果 | 删除普通路径经 `AbiValue` 向 `safepoints` 请求尺寸和 scan 的反向依赖 |
| [ABI 规划 crate](../../compiler/codegen/abi-plan/src/lib.rs)与[驱动编排](../../compiler/driver/src/lir_pipeline.rs) | 保留当前 Native 分类器及请求／结果关联。Wasm 分类器消费相同的逻辑请求顺序 | 避免所有请求先取得原生 `ProcedureAbi` 或都生成 C 签名 |
| [完整 LIR 输出](../../compiler/lir/src/cone_output.rs)、[定义投影](../../compiler/lir/src/foundation/projection/definitions.rs) | 先产生共享身份、定义、使用边和初始化，再按目标产生专属记录 | 公共定义不要求原生 scan、registration、对象符号或 stackmap，见 §7.1 |
| [现有发射器](../../compiler/codegen/src/lib.rs)与[生产编排](../../compiler/driver/src/request/preflight/production/layout.rs) | `scoop-codegen` 保留 LLVM 发射。新增独立 `scoop-codegen-wasm` 消费 LIR 并产生 Wasm 目标成员 | driver 在完整 LIR 上选择 emitter，Wasm 路径不构造 LLVM module、generated-C producer 或原生机器配置 |
| [slib](../../compiler/slib/src/program_link/data.rs)、[linker](../../compiler/linker/src/program.rs) | 共享归档、依赖、定义选择和引用闭合。分开对象解码与最终组装 | 原生符号表、stackmap、全部 image 表、archive/SDK 输入只在原生分支出现 |
| [构建目标发现](../../compiler/scoop/src/discovery/target.rs)、[工具链](../../compiler/toolchain/src/registry.rs) | 先选目标和判断更新，实际生产或执行时再解析所需资源 | Wasm 无须 C driver、原生 SDK、libunwind、runtime 归档。构建无需查找 Node |

stage 间继续通过数据 crate 通信。`scoop-lir` 定义 LIR、规划请求／结果与目标输出的公共数据。`scoop-lir-lower` 只消费 MIR 及已选择的依赖数据，不引入 codegen crate。Wasm 发射器不依赖 parser、HIR、MIR、LLVM 或原生发射器。链接器消费归档解出的目标成员，不调用 lowering。现有宿主 `scoopc` 仍可与 LLVM 一起构建，本项目不要求拆一套无 LLVM 的宿主发行包。

### 2.3 在现有 crate 内按功能拆分

[`Module<T>`](../../compiler/lir/src/module.rs)持有 Cone、函数和对应的目标数据。`ModuleData` 关联函数的执行信息与导出记录。`NativeModule` 保留 release hooks、C 函数和数据桥。[原生组装](../../compiler/lir-lower/src/lowering.rs)承担 TD、机器根及原生入口，[Wasm 组装](../../compiler/lir-lower/src/wasm.rs)建立 `ModuleInfo` 及 `wasm::Exports`。两条路径都使用 `ConeLirOutput<T>`。

下表按职责列出 `lir-lower` 入口。一个模块可有就近实现的原生和 Wasm 投影。

| 模块 | 生产的结果 | 不应依赖的内容 |
| --- | --- | --- |
| [dependencies](../../compiler/lir-lower/src/dependencies.rs) | 从已绑定的 MIR 得出原生布局、调用与注册依赖。Wasm 直接按已选库的持久类型与函数引用绑定 | 归档 I/O、driver 实现 |
| [representation](../../compiler/lir-lower/src/representation.rs) | 按具体类型建立 `ValueShape`，保留名义类型、字段和变体的类型化引用 | 调用分类、机器根、LLVM 或 Wasm 模块编号 |
| [storage](../../compiler/lir-lower/src/storage/mod.rs) 和 [wasm/values](../../compiler/lir-lower/src/wasm/values.rs) | 根据值和用途取得字节布局或分量投影，复用[字节几何](../../compiler/lir/src/value_layout/geometry.rs) | 整签名分类、safepoint 活性和调用寄存器 |
| [dispatch](../../compiler/lir-lower/src/dispatch.rs) 和 [relations](../../compiler/lir-lower/src/relations.rs) | 读取已解析的方法来源、继承与实际实现，派生逻辑槽和函数类型关系 | 原生表的字节偏移、Wasm 字段编号 |
| [逻辑签名](../../compiler/lir-lower/src/abi/logical.rs)、[原生请求](../../compiler/lir-lower/src/abi/plans.rs)和 [Wasm 请求](../../compiler/lir-lower/src/wasm/calls.rs) | 提交完整签名，并将 ABI 规划结果绑定到定义、调用和适配入口 | 从参数传递规则反推字段与 scan |
| [function](../../compiler/lir-lower/src/function.rs) | [bindings](../../compiler/lir-lower/src/function/bindings.rs) 分配位置，[operations](../../compiler/lir-lower/src/function/operations.rs) 统一遍历块，[字段](../../compiler/lir-lower/src/function/fields.rs)、[数组](../../compiler/lir-lower/src/function/arrays.rs)和[任务上下文](../../compiler/lir-lower/src/function/task_context.rs)各自处理共享求值与目标操作 | 第二套按目标遍历 MIR 的函数构造器 |
| `control_flow` | 普通和异常边、清理、分支折叠、裁剪与引用重映射。复用 [lir::dataflow](../../compiler/lir/src/dataflow.rs) 的操作数和定义遍历 | 依靠是否有原生 safepoint 推断内存效果 |
| `native`、`wasm` | 各自处理确实不同的机器合同、原生根与 bridge，或 GC 堆类型、宿主入口和 tag。专属实现可就近放在所属功能模块中 | 复制整套公共 pipeline |

模块准备阶段取得实际参与签名的值和逻辑槽。规划器返回完整 ABI 后，完成阶段绑定函数体与导出。原生保留精确布局与调用导出。Wasm 由同一份计划产生定义、导入及调用点使用的类型。

函数降级共用 `FunctionLowerer` 和块遍历。`Operations` 仅在 `lir-lower` 内处理目标投影。原生普通函数与 release hook 复用同一个 `Projection`，共享输入按模块借用。Wasm 的[调用](../../compiler/lir-lower/src/function/wasm/calls.rs)、[引用](../../compiler/lir-lower/src/function/wasm/references.rs)和[值](../../compiler/lir-lower/src/function/wasm/values.rs)各自消费已经绑定的投影。任何 stage 都不需要通过插件注册后端。

## 3. 分开值、存储与调用

改造前，`abi::classify_storage` 先调用 `safepoints::lir_size_align` 和 `safepoints::root_scan`，再创建 `AbiValue / AbiZst`。[局部变量](../../compiler/lir-lower/src/function/places.rs)、[字段读写](../../compiler/lir-lower/src/function/objects/storage.rs)、[指针](../../compiler/lir-lower/src/function/pointers/storage.rs)、[MaybeUninit](../../compiler/lir-lower/src/function/maybe_uninit.rs) 和 [box](../../compiler/lir-lower/src/function/boxing.rs) 都直接或间接依赖这条路径。只把两个函数移出 safepoints，普通存储仍会要求字节数、ABI 和扫描描述。

新的数据流如下。图中的名称代表同一份 LIR 内的不同用途，无需新增 stage。

```text
exact type + bound fields                         → ValueShape
ValueShape + MIR place + storage use              → byte layout or typed components
ValueShape + whole signature + any needed layouts → CallAbi
native storage + final CFG + native call sites    → native root plans
```

`StorageLayout` 处理有可观察字节布局的位置，`wasm::Component` 处理有类型的分量。两者均可用于同一个函数。只有调用约定真正需要字节几何时才传入对应布局。原生间接调用要求额外参数副本或结果位置时，complete 依据已知存储布局物化。

### 3.1 ValueShape 保留值的组成

- 按具体类型保留标量种类、整数符号与位宽、裸地址用途、引用目标与可空性、接口身份、函数签名及调用模式。聚合保存有序字段和变体投影。按引用递归时引用已建立的类型身份，避免无限展开。ZST 没有载荷，仍有类型身份与求值行为。
- 保存值复制时必须保留的内容。`@CLayout` 的可观察 padding 随整个值复制，包括作为另一聚合字段、数组元素、box payload 或返回值时。布局给出具体字节范围。`MaybeUninit` 允许清零的内部槽，不能据其 payload 推导有效值或可复用的 niche。
- 在 [LirType](../../compiler/lir/src/types.rs) 和已有类型表中保留这些事实或到它们的类型化引用。局部临时值使用本 Cone 的引用，持久边界使用 exact identity。普通算术操作沿用已确定的整数语义，无需携带整棵源码类型。具体的 LLVM 类型和 Wasm 局部编号留给各自 emitter。

### 3.2 Place 与 StorageLayout 描述具体存储

MIR 确定位置的身份与生存期。[LocalStorage](../../compiler/lir/src/function/place.rs) 的目标分支选择实际存储。原生持久布局按 exact type、目标与布局角色区分。Wasm 局部则使用 `Components`、`Linear` 或 `AddressToken`。无需为仅在本函数内使用的临时位置增加持久身份。

以 wasm32 GC 的 `Buffer` 为例，普通临时值可用持有完整字节的分量，GC 对象可以存多个字段。取址使用 16 字节、8 对齐的连续位置。两个已复制的变量各有自己的位置。若从已取址变量读取一个值，此次读取必须反映此前的别名写入，不能用取址前的旧分量代替。`sizeOf / alignOf` 只消费合法的可寻址字节布局。

**迁移现有存储消费者。**

1. [`StorageLayout<T>`](../../compiler/lir/src/value_layout/typed.rs) 区分 ZST 与非零字节值。`ByteValue` 记录物理类型及字节几何，`NativeValue` 另外持有扫描描述。只有原生的间接返回需要 `IncomingResult` 等位置。可取址的零大小值仍有独立的地址。
2. 原生 struct 保留其字节布局。Wasm 使用 `LirType::EngineRef`、有序聚合和 `WasmRecord` 表示引擎引用、值分量以及必须保留全部字节的记录。字段、box、数组、闭包与 frame 读取相应投影。`EngineRef` 没有伪造的字节宽度。
3. 将普通尺寸与几何查询收归 storage，去掉 `abi::classify_storage → safepoints`。原生按含引用的具体字节布局派生一次 scan，供分配、静态根、调用与活性处理读取。引擎槽用分量类型表达引用。普通存储无须先选 ABI 或生成 scan。

**字节布局。** 复用 [StorageLayoutCursorV1](../../compiler/lir/src/value_layout/geometry.rs) 的字段放置、pack、padding、尾对齐和溢出算法。把 `require_target` 中针对所有存储的 `maximum_managed_object_size` 检查移到实际原生对象的分配边界。线性内存按地址域及分配范围检查，GC 数组按后备元素数检查。不要把语言对齐、C 结构约束和原生对象上限混为一项。

[原生几何](../../compiler/lir/src/value_layout/geometry.rs)、[原生布局上下文](../../compiler/lir-lower/src/target.rs)和 [TypeInstanceShapeV1](../../compiler/lir/src/type_descriptor.rs)负责原生对象头、String／数组前缀及闭包位置。[runtime ABI](../../compiler/lir/src/runtime_abi.rs)中的原生字段约定只适用于对应的 C 实现。Wasm GC 对象只需要自己的类型编号与已绑定字段。

**跨挂起取址。** 以下用例区分值活性和位置活性。

```text
x = 42
p = addressOf(x)
suspend()
return p.load()
```

这里挂起后直接使用的是 `p`。仅保存其数值无法延长 `x` 的存储寿命，恢复时创建副本也无法维持原地址。这个问题曾在主线复现，两个交错协程都读到了 91。[原生修复 #403](https://github.com/scoop-lang/scoop/pull/403)与 [Wasm 帧处理](../../compiler/codegen-wasm/src/body/frames.rs)现在共同覆盖此路径。

- **MIR** 在地址可能被观察的作用域跨挂起时，以 `LocalPlaceLifetime::CoroutineFrame` 保留原位置。普通按值保存与恢复跳过这些位置。正常、失败、取消和 finally 后继共用该决定。
- **LIR** 通过 [frame_places](../../compiler/lir-lower/src/frame_places.rs)识别需要稳定位置的帧。原生用 `scoop_rt_stabilize_frame` 阻止 GC 移动这类帧，生命周期仍由可达性决定。Wasm 的 `StableFrame` 保存独立线性区间的偏移，跨挂起保留，允许按非栈顺序恢复。
- **目标清理** 在普通返回和异常退出时恢复临时栈。Wasm 跨挂起位置从首次可观察时起使用独立的稳定线性区间，将偏移保存到 frame。挂起只退出本次物理调用，完成、失败或取消实际退出作用域时释放一次。不能假设协程按栈顺序恢复。若 continuation 被放弃且永不恢复，该区间可能保留到实例销毁。首版不承诺长驻实例与任意宿主重入。

### 3.3 CallAbi 描述整个调用

按逻辑实参保存求值顺序和快照。先从 `ValueShape` 取得分量及所需转换，再对完整签名分类。`Buffer` 的内部调用可用两个 i64 传递 16 字节的记录，取址时还原完整存储。另一个目标可以按相同字节布局选择间接副本或隐藏结果地址。调用、定义和跨库消费使用同一份计划，见第 5 节。

### 3.4 在地址转换处区分位宽

[MachineScalarKind](../../compiler/lir/src/types.rs) 已经区分 ByteSize、EnumTag、初始化结果、协程状态与 PointerElementOffset。当前 `machine_scalar_layout()` 对它们都返回 i64。保留这些用途和已有 64 位值域，尤其是协程状态中使用高位的编码。Wasm 内存、表或 GC 数组需要较窄的操作数时，在具体操作的计划中写明转换。没有理由把整个机器标量族改成 i32。

沿用 [pointers lowering](../../compiler/lir-lower/src/function/pointers.rs) 已经保留的 `ULongToPtr / PtrToULong / PtrOffset / RawLoad / RawStore`。将 `PtrFromNonZeroULong` 对应的输入条件扩展为“非零且在此目标可表示”。取址只产生数据指针。该转换族不能接收表项、metadata、对象引用或托管函数引用。

| 操作 | Native | wasm32 GC | wasm64 GC 推演 |
| --- | --- | --- | --- |
| 合法 `ULong → Ptr` | 按实际 data pointer 宽度使用 LLVM inttoptr | `i32.wrap_i64`，合法输入在转换前已满足范围约束 | 保留 i64 位型 |
| `Ptr → ULong` | 直接得到无符号 i64 | `i64.extend_i32_u` | 保留 i64 位型 |
| `Ptr<Long> + (-1L)` | 基于真实 GEP index 和步长 8，向前移动 8 字节 | 在合法地址中减 8，最终 memory 操作取 i32 | memory 操作取 i64 |
| 安全数组的 `Long` 下标 | 比较逻辑长度后再用实际地址索引 | 先检查完整 i64，下标合法后转换为 i32 | GC 数组仍按前一列处理 |

原生 [地址转换](../../compiler/codegen/src/function/instruction/addresses.rs) 和 [GEP](../../compiler/codegen/src/function/instruction/pointers.rs) 可继续使用 LLVM。对裸指针，静态常量由 HIR 诊断，动态非法值由 unsafe 合同约束。对安全操作，比较与乘法范围检查是控制流的一部分，不能因为底层指令可以 wrap 就省略。这个区别也约束常量传播和批量优化。

## 4. 字段、分配和数组怎样共用 LIR

### 4.1 在操作上保留绑定好的投影

[共享遍历](../../compiler/lir-lower/src/function/operations.rs)处理同一条 MIR 语句和表达式，涉及物理表示时调用目标操作。原生的字段访问使用字节投影，Wasm 使用 [Field](../../compiler/lir/src/wasm.rs) 及其精确堆类型。两边都从已绑定的 owner 和字段序号出发。

下面是实际数据的流向。一条源码字段访问可对应零个或多个分量。

```text
MIR owner + field
  ├─ native layout → byte offset + storage → load/store + barrier when required
  └─ Wasm projection → heap type + field indices → StructGet / StructSet

MIR allocation
  ├─ native instance shape → typed allocation + native root plan
  └─ Wasm heap type → StructNew + initialized fields
```

- 在 prepare 处理继承和字段次序，依据 MIR 已绑定的 owner 与字段序号建立投影。跨 Cone 使用持久实体及布局身份，单次编译的 arena ID 只在本次映射有效。继承字段指向定义它的完整前缀。值类型取分量、闭包捕获和 frame slot 各自保留种类，复用同一套投影计算。不同种类的 ID 不能互换。
- 在 complete 只求值一次，发出携带确定投影的操作。接收者、索引和右值的相对顺序来自 MIR。对 ZST 省掉物理读写，保留副作用和必要检查。多分量写先取得整个源值。一个逻辑值仍可由一个 LIR 临时值标识，发射时按已确定的顺序映射到多个 Wasm locals。
- 在投影上确定原生加载对齐、整值或分部复制、写屏障需求，或 Wasm GC 的 heap type、类型内字段索引、packed 读的符号扩展和内部可空槽读取。引擎字段索引在确定类型时即可固定。链接只分配模块的 type index。裸指针解引用、原生 TD 读取保留字节操作，不能通过这些操作取得引擎引用。
- 普通分配仍有编译器可见的效果和异常边。原生分支确定实际分配入口、大小、扫描和根协议，Wasm 分支确定 `struct.new` 或初始化序列。对象构造、闭包初始化、装箱和数组并不共用一个“分配 N 字节”的 API。抽出共享的捕获顺序、invoke 身份和初始化列表，删除在共享路径拼 TD 调用和写 code pointer 的步骤。

以根 class `Row` 依次声明 `name: String`、`count: Long` 为例。设 Wasm 首字段存实际类型编号。下表只展示访问计划，字段的可变性和写入合法性由上游决定。

| 操作 | 现有 Native64 | wasm32 GC |
| --- | --- | --- |
| 构造 Row | 16 字节对象头，最小大小 32，传 Row 的 TD | 一次构造 `$Row`，含类型编号、可空内部 String ref、i64 |
| 读 name | 偏移 16 的托管指针，必要时进入调用根 | `struct.get $Row 1`，得到已初始化的 String ref |
| 写 count | 偏移 24、对齐 8，写 i64 | `struct.set $Row 2`，写 i64 |
| 把两字段组合成值 Entry 返回 | 使用原生含引用聚合调用计划 | 用有序的 String ref 与 i64 返回，无中间 box |
| 对同函数中的 `Ptr<Long>` 写入 | 按裸地址执行 i64 store | 以 i32 为地址执行 `i64.store`，无 `$Row` 投影 |

### 4.2 保留已有数组操作，更换布局输入

[共享数组 lowering](../../compiler/lir-lower/src/function/arrays.rs) 将按顺序求值的操作数绑定到 [ArrayAllocation 与 ArrayAccess](../../compiler/lir/src/instruction/arrays.rs)。两种投影共享分配、克隆、组装和访问的操作数遍历。原生只为分配附加安全点与根，普通访问保留 `ArrayField`。Wasm 把字段投影成 `ColumnStart`，有字节布局的记录则先替换相应字节再整值写入。原生使用 [ArrayLayoutV1](../../compiler/lir/src/metadata/arrays.rs) 和 `TypeInstanceShapeV1::inline_array`。Wasm 使用 `HeapType.columns` 和 `Column`，按分量选择 packed 字节、短整数或普通值。

| 存储方式 | 所需数据 | 分配及访问 |
| --- | --- | --- |
| 字节连续的对象内元素 | 前缀、元素字节布局、stride、实际分配上限，原生含引用时有 scan | 当前 Native64 复用已检查的 allocation size、偏移、屏障和批量复制。日后线性堆目标可复用字节几何 |
| 引擎槽 | 包装类型、实际分量到后备数组的映射、packed 读规则、计数转换 | 一个分量用一个 GC 数组。多个分量用同一容器下的多列，GC-free 聚合与含引用聚合共用同一套访问和快照算法 |
| 零大小元素 | 元素身份、对齐、容器身份与 i64 长度 | 只分配容器。保留逻辑检查、初始化调用和 RHS 副作用 |

[MIR 数组 lowering](../../compiler/mir-lower/src/body/arrays.rs) 已经完成一次求值和语言级 bounds check，异常后继由 MIR 决定。沿用 [ArrayAccess 的 Get / Set](../../compiler/lir/src/instruction/arrays.rs) 的检查前提，包含优化后已经证明安全的访问。LIR 只处理具体后备存储的范围、下标转换和安全的地址计算。不能在 emitter 再发一遍语言检查，也不能将越界异常替换为引擎 trap。

以 `MutableArray<Buffer>` 为例，可以用两列 i64 保留各元素的完整记录。分配时分别验证每列能容纳逻辑元素数。仅当确实需要连续区时检查 `count × 16` 是否可表示、对齐和实际容量是否足够。不能把单个 GC 字节数组的长度上限套在所有多分量数组上。普通数组不为每种 GC-free 复合值增加独立的字节后备实现。可观察的 padding 同样参与整值复制。ZST 继续按 i64 计数。

### 4.3 让清理和别名使用同一份借用状态

MIR 的 `DataBorrowOperation` 保留借用种类、源对象与既有回调、清理关系。[共享借用 lowering](../../compiler/lir-lower/src/function/data_borrow.rs)将同一作用域映射为原生 pin frame，或 Wasm 的 `BeginBorrow / EndBorrow`。后者读取 [LinearLayout](../../compiler/lir/src/wasm/linear.rs)，由[借用操作发射](../../compiler/codegen-wasm/src/body/borrow.rs)完成以下工作。

- 最外层取得连续区，将分量按字节布局打包。只对允许借出数据的容器保留活跃状态，0 表示无活动地址。嵌套借用复用地址，只有取得该区的作用域负责提交和释放。只读数据可继续访问原后备。
- 可变容器借出时，线性区是唯一可写存储。`get / set`、部分字段更新、spread、转换、范围复制和迭代使用相同的存储投影。源和目的分别选择当前存储。两端都在引擎数组时才直接用对应的 `array.copy`，同一区间重叠操作保持原语义。
- 外层正常或异常离开时按同一映射把可变内容解包回已有各列，清除状态并释放。清理过程保留对象 ref，不回调或重新分配托管后备。完整别名合同见[目标设计第 5.3 节](DESIGN.md)。

## 5. 调用规划与分派

### 5.1 沿用两段式 lowering

[原生编排](../../compiler/driver/src/lir_pipeline.rs)调用 `prepare → scoop_codegen::plan_abi → complete`。[Wasm 编排](../../compiler/driver/src/request/preflight/production/layout.rs)调用 `wasm::prepare → scoop_codegen_wasm::plan → complete`。两边的请求以逻辑值和整签名为单位，原生的过程 ABI 与 Wasm 的分量布局在各自的分类器内处理。

1. **准备。** 逻辑实参和结果引用 §3 的 `ValueShape`，保留 ZST、标量、聚合、接口和确切调用种类。对 Wasm 提供有序分量和打包映射。隐藏 receiver、闭包环境、continuation 仍由相应 callable 绑定产生。[请求构造](../../compiler/lir-lower/src/abi/plans.rs) 中遍历 `RuntimeAbiSymbolV1::ALL` 以及构造 release、root、native-app 请求的步骤归入原生分支，Wasm 只请求实际需要的入口。
2. **分类。** [原生规划器](../../compiler/codegen/abi-plan/src/lib.rs)处理寄存器、间接传参与 C 调用约定。[Wasm 规划器](../../compiler/codegen-wasm/src/abi.rs)按有序分量产生 `ValuePlan` 及 `CallAbi`。两者共用 `abi::logical` 的声明绑定和 `AbiPlanningValue<S>`。动态请求按实际使用的入口建立，虚方法可直接复用对应定义的计划。
3. **绑定。** 结果保留一个逻辑参数对应 0 至多个物理参数的精确范围、进出转换、结果恢复及完整函数类型。定义、直接调用、间接调用、虚表项、函数引用和适配 thunk 都引用同一个计划。跨 Cone 按持久 callable 身份关联 provider 签名，不由 consumer 重新猜参数分类。完成后不得留下未分类请求或缺少存储的间接参数。
4. **发射。** LLVM 消费已有物理属性，Wasm emitter 直接使用签名、参数绑定和打包映射。模块编号留到链接。类型或 ABI 不相容在消费相应的真实边时报告，发射器不做第二轮分类。

**去重边界。** [ValueShape](../../compiler/lir/src/value_shape.rs)保留标量、名义类型、整型枚举与函数调用模式。Wasm 在规划输入中把请求索引与函数定义分开，按实际类型和必要的进出转换建立签名。只用 LLVM 物理类型或 Wasm 的 i32 做键，会丢失下面这些区别。

| 看似相同的表示 | 规划前必须保留 | 可以共享的结果 |
| --- | --- | --- |
| `Int8 / UInt8` 都占一个字节 | 位宽、符号、加载与调用边界的规范化 | Wasm 参数类型都为 i32，`0xff` 进入运算时分别为 -1 与 255 |
| 两个同形 class 或 `String / Any` | exact identity、具体堆类型、可空性 | 已证明相同的物理编码，不能合并源码身份 |
| 不同接口都有两个分量 | exact interface、表类型、方法签名和必要的 receiver 适配 | 通用判空和对象身份操作 |
| `FunPtr / GCLeafFunPtr` 或不同 F | 完整签名和调用模式 | 相同表索引宽度，不共享不同的调用效果 |

请求侧先按已具体化的值及其必要表示事实去重。可直接复用同一目标内的 `ValueShape` 引用。调用种类、参数次序、隐藏参数和结果共同决定整签名计划。分类后才可合并等价的物理 carrier 或 Wasm 函数类型。相同物理类型仍可有不同的进入／恢复转换，不能借共享的 i32 签名覆盖各调用位置的转换。跨 Cone 以持久类型和调用身份重建引用，不序列化本地 arena 索引。

### 5.2 wasm32 GC 首版调用约定

- 形参按逻辑顺序紧密展开，返回值使用相同的分量顺序与 multi-value。ZST 无物理参数和结果，表达式仍执行。标量整数窄于 32 位按其符号规则进入 i32，布尔值规范化。`Ptr<T>` 与函数表索引都落在 i32，持久签名仍区分用途。typed ref 保留 heap type 与可空性。
- 对 §4 的 `Entry`，签名 `(Entry, Ptr<Byte>, Unit) → Entry` 映射为 `(ref $String, i64, i32) → (ref $String, i64)`。若源参数在被调函数中取址，按其语义创建独立副本，不能让参数别名指回调用方。包含引用的 Entry 本就不能取裸地址。
- 对必须保留整段字节的值，首版按小端顺序将完整记录分成 i64 块和必要的尾块，包含源 padding。尾块用能容纳有效字节的 i32 或 i64，高位补零，写回只覆盖有效范围。`Buffer` 因此可传两个 i64。保留普通字段与字节投影的对应关系，不能用逐字段重建覆盖已保存的 padding。
- `call` 绑定直接定义。闭包和分派槽由完整的类型化函数引用经 `call_ref` 调用。静态 `FunPtr / GCLeafFunPtr` 使用有保留 0 号项的 table32 和 `call_indirect`，调用方与表项共用已分类签名，必要的适配入口由 LIR 生产。宿主导入只允许目标声明的签名。首版没有外部 Wasm C 链接合同。
- 编码或实际支持的引擎存在函数形参数等限制时，在形成模块前报告具体函数、所需形状与对应限制。不要静默截断、转成整数引用或回退到另一套未声明的 ABI。实测大聚合与 core 中最长签名后再决定是否有必要引入大值间接传递。

### 5.3 以接口值检验复用

[InterfaceLayouts](../../compiler/lir-lower/src/dispatch.rs) 统一记录方法来源、父接口及槽投影。Wasm 和原生使用相同的 `entries` 与 `call_receiver`。接口类型与函数类型的共同关系由 [relations](../../compiler/lir-lower/src/relations.rs) 生成，用于原生 TD 和 Wasm 类型判断。

1. `dispatch` 读取 MIR 已解析的 exact interface、方法来源和实际实现。每条父路径保留对应的逻辑方法视图，处理默认实现、菱形继承与同签名不同泛型来源。复用既有 adapter／thunk 的选择和逻辑签名请求。结果不含物理偏移。
2. ABI 规划给出槽要求的完整调用合同，必要时用已选择的适配入口连接隐藏 receiver 与实际实现。先确定调用约定，再安排表项。两种后端都不再查找方法或重新选择实现。
3. 原生从逻辑视图导出槽数组和物理偏移。Wasm 按视图和逻辑槽收集可达实现，并在[组装阶段](../../compiler/codegen-wasm/src/assembly/dispatch.rs)安排函数引用字段。父接口转换根据对象的名义类型编号取得目标表。

接口值的存储计划包含对象与表视图的投影、判空分量和物理访问。Native 的 object 和 itab 使用各自的 pointer kind。按实际大小和对齐排布，只有 object 被扫描。物理 dispatch slot 的步长由该表的槽存储确定，与指向表的 metadata pointer 独立。

| 情形 | object 与 itab | 接口值的存储 | 判空和身份 |
| --- | --- | --- | --- |
| 现有 Native64 | 偏移 0、8 | 16 / 8，scan 为 `[0]` | 只看 object |
| 两种指针均为 4 / 4 的原生布局推演 | 偏移 0、4 | 8 / 4，scan 为 `[0]` | 同上 |
| wasm32 GC 和 wasm64 GC | 对象 ref、对应接口的表 ref | 两个 typed 分量，无源码字节尺寸 | 同上，空接口可无物理槽 |

Wasm 的视图表只包含实际调用的槽。分派需要同时知道可达的分配类型和被请求的方法。发现新分配时补齐已请求槽的实现，发现新槽时遍历已知分配类型。持续处理由此引入的函数引用，直到没有新增。表字段存放完整签名的函数引用。闭包和虚调用也使用该过程。相容性的比较另由[名义类型关系](../../compiler/codegen-wasm/src/assembly/hierarchy.rs)处理，含嵌套函数的逆变、协变和 suspend 区别。

为后续原生位宽变化保留三项独立的决定。

- [metadata/layouts](../../compiler/lir-lower/src/metadata/layouts.rs)、[字段几何](../../compiler/lir-lower/src/metadata/layouts/shapes.rs)、[根布局](../../compiler/lir-lower/src/storage/layout.rs)、[niche](../../compiler/lir/src/types.rs)、[exact layout](../../compiler/lir/src/exact_layout/replay/scalar.rs)、[静态存储](../../compiler/lir/src/production/static_storage_registrations.rs)都取得同一计划，去掉各自的 `16 / 8`。导入的已确定布局直接复用。
- [AbiDirectParts::interface](../../compiler/lir/src/abi/direct.rs) 和 [AbiCoercion](../../compiler/identity/src/abi_carrier.rs) 不再以固定的两个八字节分组定义语言接口。Native 按已排布的两个分量产生物理参数和身份，Wasm 不使用原生 coercion。
- [接口转换与父表投影](../../compiler/lir-lower/src/function/interfaces.rs)与[原生 dispatch 发射](../../compiler/codegen/src/shape_definitions/dispatch.rs)按原生目录和表槽的布局访问。对象地址、元数据地址、函数地址分别取各自的表示。Wasm 只有逻辑槽与视图投影，不能套用原生字节偏移。

## 6. 控制流、GC 与异常

### 6.1 从 MIR 循环处理到 LIR 函数收尾

**MIR 轮询与优化。** [循环分析](../../compiler/mir-lower/src/optimization/loops/mod.rs)和[原生轮询](../../compiler/mir-lower/src/optimization/loops/native.rs)分别处理通用变换和握手。`LoopHeader` 始终有循环头，只有需要协作回收的目标携带 `native_poll`。这使融合与检查消除独立于轮询间隔。

1. 共用循环头、归纳变量、行程范围和异常出口的分析。通用融合、检查消除各自使用真实的合法性条件。已由上游证明的条件直接复用。若某个变换依赖分块上界才成立，则保留这个前提，不能把它直接移到无分块的循环。
2. 对原生按目标给出的握手需求生成分块、计数器和必要的 poll。Wasm 路径不生成这部分工作。
3. 以同一个含数组读取的循环验证两个目标。无论是否需要轮询，均保留必要的异常和已证明安全的优化。原生按原约束产生 poll，Wasm 不产生仅为轮询服务的计数器、分支和调用。其他有实际收益的循环变换仍可各自选择。

**LIR 控制流整理。**

[control_flow](../../compiler/lir-lower/src/control_flow/mod.rs)负责常量分支折叠、不可达块消除和引用重映射。原生的 [safepoints](../../compiler/lir-lower/src/safepoints/mod.rs) 专门处理执行协议与机器根。Wasm 调用收尾使用相同的控制流整理。

| 顺序 | 公共路径 | 原生路径 | Wasm GC 路径 |
| --- | --- | --- | --- |
| 构造 | 绑定实参与结果、保存普通与异常边、生成完整临时值类型和资源清理关系 | 记录需要机器根的调用、分配及循环位置 | 保存有类型的分量、tag 和作用域退出动作 |
| 整理 | 共享分支折叠、裁剪、块引用重映射和仍成立的调用简化 | 同步重映射原生 poll 候选 | 同步重映射异常区域与清理出口 |
| 收尾 | 复用 def/use、基本块和终结操作数访问 | 执行依赖根协议的叶函数判定与特化、入口／循环 poll、活性、根计划、异常重定位和 release 检查 | 保留引擎可见的活引用，完成 typed exception handler 绑定。无需为 GC 运行原生活性分析 |
| 发射 | 已无待定的调用和清理决策 | LLVM、statepoint、机器栈及展开信息 | Wasm locals、结构化控制流、标准 EH |

[Instruction](../../compiler/lir/src/instruction.rs) 保留共用值操作。原生分配带 `SafepointSiteRef` 与 `StatepointLiveSet`。`Instruction::Wasm(Operation)` 直接表达类型化对象、数组列、函数表、宿主调用和线性内存的物理操作。借用、数组、字符串等使用同一组操作数据，按需投影不同的类型引用。

[`Function<E>`](../../compiler/lir/src/function.rs) 保留局部、临时值、块和入口，原生调用目标表 `CallTargets`、站点、符号与调用 ABI 放在 `NativeExecution` 中。Wasm 的 `Execution` 绑定调用计划、跨挂起的稳定位置及完成方式。目标专属操作与终结符使用这些执行信息。[Terminator::successor_edges](../../compiler/lir/src/instruction.rs) 将定义与控制流边一起返回。`Invoke` 在正常边定义结果，`WasmTry` 在异常边定义捕获值。即使两条边汇入同一个块，原生根分析也只在实际定义的那一条边扣除该值。

临时待决信息只存在 `lir-lower` 内部。以函数收尾作为生成完整 LIR 的边界。不要让已完成的 native 调用带可空根计划，也不要给 Wasm 构造虚假 site、空 stackmap、无意义的 `RefScan::None` 或 `NoGc` 调用。引擎上的普通调用可以分配。真正的 `@NoGC` 仍按语言规则检查。

[常量传播](../../compiler/lir-lower/src/control_flow/constants.rs)根据操作对位置的写入影响使别名事实失效。未知裸指针写、可能回调的操作或写入结果位置都可能改变局部。`@NoGC` 只声明收集效果，不能据此保留旧常量。两条路径均以间接写后分支的真实程序验证。

### 6.2 原生扫描宽度与长度宽度

[scan/ranges.rs](../../compiler/lir/src/scan/ranges.rs) 的 `Fields` 分别记录引用与长度的尺寸和对齐。前者取目标托管指针几何，后者取目标 i64 几何。[原生扫描](../../runtime/src/gc_binding/scan.h)按 `void **` 访问引用槽，以 `uint64_t` 读取数组长度。Wasm 托管字段走引擎的追踪规则。

- `validate_extent` 按实际字段检查范围、重叠、首元素和 stride。已规范化的扫描布局由后续使用者直接读取。
- 布局单测覆盖 4 字节引用配合不同的 i64 对齐。偏移 0、4 可各放一个 4 字节引用。长度位于 8 时覆盖 `[8,16)`，首元素位于 12 会与之重叠。这个检查无需注册原生 32 位 target。

当前 Native64 的对象头、TD、scan 表、栈恢复、原子更新和 C 断言仍有效。将来真正引入 Native32 时再处理 [metadata 头](../../runtime/include/scoop_runtime_metadata_v1.h)、[运行时 bundle](../../runtime/src/platform/bundle.c)、[GC heap](../../runtime/src/gc/heap_internal.h) 和 [callback](../../runtime/src/callback.c) 中的尺寸、标志位、原子与机器假设，并按实机约定完成 stackmap、unwind 与异常测试。此轮不移植 C runtime。

### 6.3 正常边与异常边一起结构化

MIR 保留 throw 的对象、匹配顺序、pending action 和 cleanup 的具体后继。机器记录的创建、截获、恢复或销毁属于 native。Wasm 在 LIR 中绑定统一的 Scoop tag 与有类型的异常值，将每个可能抛出的区域关联到既有处理块。处理失败沿原有边继续传播。线性栈退出、借用提交等编译器清理与用户 finally 的顺序要由作用域决定。挂起只退出当次物理调用，不能提前运行源码 finally。

[结构化控制流](../../compiler/codegen-wasm/src/body/control/regions.rs)按强连通分量整理入口、循环头、回边和出口。普通块和单入口循环用 `block / loop / if / br`，只有多入口的不可约区域需要局部分派和 `br_table`。`WasmTry` 在可抛操作就近建立 `try_table`，目标块接收 tag 中的 Throwable，转入原来的异常后继。穿过线性存储作用域的异常还需要恢复该区间，清理后用原异常继续传播。

## 7. 跨 Cone 产物和最终链接

### 7.1 从依赖请求和完整 LIR 输出拆分目标合同

**导入端。** [lir-lower 的依赖收集](../../compiler/lir-lower/src/dependencies.rs) 已接管 MIR 引用收集，与[全局存储](../../compiler/lir-lower/src/globals.rs) 复用同一处 CValue、NativeFunctionPointer 和 ManagedValue 选择。原生分支为需要的 String、class 和 interface 请求 TD 与注册项。[生产编排](../../compiler/driver/src/request/preflight/production/layout.rs) 在调用 prepare 前消费这些依赖。

1. 原生依赖请求区分精确类型、可调用项、存储角色以及实际需要的 TD 与注册项，生成后由 driver 选择对应导出。
2. Wasm 的 `wasm_library()` 只交付本次编译需要的类型、签名和定义视图。`prepare` 把持久引用映射到当前 Cone，依据提供方的逻辑签名、效果与 ABI 绑定外部调用。已有符号报告也读取这些输入。
3. [共同的归档元数据](../../compiler/slib/src/strong_artifact/layout/sections.rs)负责前端导出、实体身份和模板。原生与 Wasm 的目标段按实际消费者分别读取。最终链接再以 `wasm_members()` 获取代码及其引用。

**输出端。** `ConeLirOutput<T>` 把目标专属导出与对应模块绑定。原生分支在其定义投影中生成调用 scan 和 registration。Wasm 分支在 [emit](../../compiler/codegen-wasm/src/lib.rs) 中将局部 ID 转成持久引用。[目标归档](../../compiler/slib/src/strong_artifact/layout/wasm.rs)只写入对应的类型、代码与公共元数据。

| 数据边界 | 共享内容 | 目标分支拥有的内容 |
| --- | --- | --- |
| [ExactValueLayout / ExactInstanceLayout](../../compiler/lir/src/exact_layout/model.rs) | exact identity、用途、对外可见的字段和变体投影 | 原生实际字节几何、instance shape 与 scan binding。Wasm 的字节布局按可寻址用途导出，堆存储导出字段和有类型的分量 |
| [ExternalCallable](../../compiler/lir/src/external_callable.rs) | provider、body、签名、调用效果和实际依赖 | 原生 root plan、symbol 与目标对象引用，或 Wasm 定义与函数类型引用 |
| foundation 与 `ConeLirOutput` | 类型和调用身份、Strong／ODR 归属、定义、实际引用、初始化依赖 | Native 的 scan、registration、stackmap、image、对象原子和符号。Wasm 的类型、表及定义成员所需的已绑定引用 |
| 发射与打包 | 选择保留的物理单位，按现有身份写入目标专用 `.slib` | LLVM 对象及关联记录，或 §7.2 的 Wasm 成员 |

同一操作的定义与导出读取同一套规划结果。目标专属必填项在各自的分支中完整构造，不能给 Wasm 填空的 scan binding、虚构 symbol 或伪造的 native registration。现有的持久定义身份、ODR 和关联边也用于 Wasm，不能再建立一套平行的 Scoop 符号系统。

沿用定义 Cone 生产普通正文、消费方按模板具体化的边界。每个 Cone 的 `.slib` 保留当前前端导出、模板、实体身份、按需导入的具体布局与调用合同、初始化和选择定义所需的依赖关系。Wasm 目标用已经发射的 Wasm 定义成员替换原生对象成员。预编译普通函数不保存一份供链接时重新 lowering 的 MIR 或通用 LIR。每个 Cone 也不先单独实例化。

采用以上方案的直接原因是一个程序要共享精确类型、分派、异常 tag、静态函数表和初始化顺序。编译单个 Cone 时不知道最终模块中的类型及函数编号。直接拼接多个已封闭模块无法解决这些编号和跨 Cone 递归类型。首版不要求外部工具理解 Scoop 的 ODR、GC 类型和初始化语义，也不要求接收[通用 Wasm 对象文件](https://github.com/WebAssembly/tool-conventions/blob/main/Linking.md)。

### 7.2 Wasm 成员的最小内容

[Members](../../compiler/lir/src/wasm/members.rs)由 target、Cone、`Interface` 和 `Code` 组成。[持久格式](../../compiler/lir/src/wasm/wire.rs)用各自类型的 `BodyRef`、`TypeRef`、`StaticRef` 和 `ConstantRef`。接口记录逻辑类型关系、分派、静态布局、入口、初始化、定义与导入。代码记录局部类型、指令片段、常量与静态初值。

| 保存内容 | 在哪个边界确定 | 留给最终链接的工作 |
| --- | --- | --- |
| 精确身份、提供方、Strong 或 ODR 归属、逻辑签名、效果与物理 ABI | `Definition` 和 `Callable` | 选提供方、去重和计算可达性 |
| struct、array、函数类型、基类、字段类型、可变性、可空性、packed 形式 | 类型布局及 ABI 规划 | 组织递归组，编号，解析类型引用 |
| 函数参数与结果、locals、已结构化的 Wasm 指令 | emitter | 替换跨定义的立即数并写最终 body 长度 |
| 类型目录项、dispatch 表、globals、常量、只读数据、线性存储要求、函数表使用和初始化入口 | 各定义的 producer | 分配模块内类型身份、表项、静态地址，合成启动顺序 |
| 宿主 import 的 module、name 与完整签名，Scoop 异常 tag 引用 | 目标 ABI 与实际使用方 | 合并相同 import，拒绝冲突，解析到一个 tag |

成员内把连续的已编码指令字节与**需解析的有类型立即数**交替存放。比如一个 `call` 保存 opcode、目标 callable 引用及随后无需修改的字节。`struct.get` 的类型引用待解析，字段序号已固定。局部编号、分支深度及普通数值当场编码。local 的 ref 类型、块签名、`ref.func`、tag、global、函数表项、静态地址和段索引同样保留各自的引用种类。每条引用记录所需的编码方式，区分无符号索引、带符号 heap type、地址常量及允许的 addend。链接按最终值重编码 LEB 并重算函数、段和 section 长度，不能原地覆盖变长编号。以这些引用投影成员依赖，省去第二份手写引用清单。

[wasm-encoder](../../compiler/codegen-wasm/Cargo.toml) 用于指令和 section 编码，`wasmparser` 用于结构验证与测试。最终链接直接处理有类型的 `Fragment`，构建无需 WAT 往返或外部优化器。

### 7.3 从现有 native linker 抽取定义选择

[程序图](../../compiler/slib/src/program_link/graph.rs)和[读取入口](../../compiler/slib/src/program_link/read.rs)共享依赖和初始化次序。[原生链接](../../compiler/linker/src/program/selection.rs)处理原生符号、runtime 和 image。[Wasm 链接](../../compiler/linker/src/wasm.rs)直接调用模块组装。两者共用以下选择规则。

1. 读取已选目标依赖的 link-only 记录，得到成员、实体定义、归属、引用关系及初始化约束。Scoop 内部依据已有持久身份关联定义和引用。目标分支把原生规范化 symbol 或 Wasm 的有类型立即数引用解析到同一选择所需的成员边。外部原生库与宿主 import 各自按本目标的外部名称和签名绑定。
2. [link_selection](../../compiler/lir/src/link_selection.rs) 提供按持久 Cone 身份排列的 `provider_order`，以及只展开未访问项的 `reachable`。原生成员与 [Wasm 函数和类型](../../compiler/codegen-wasm/src/assembly/selection.rs)共用遍历。Strong 冲突、ODR 兼容和伴随引用由实际持有成员信息的一侧处理。初始化先后关系仍取依赖图。
3. Wasm 从入口、可观察初始化和真实导出出发，追踪直接引用、类型、静态数据、闭包入口、表项和间接调用所需的实现。不能把“所有可生成的类型目录”当成可达根。按实际保留的对象类型连到它们需要的类型信息与分派目标，择定同一份 generic 实例和表。缺失定义、冲突 Strong、签名不一致均报告相应 Cone 和定义。
4. 按[递归组](../../compiler/codegen-wasm/src/assembly/type_groups.rs)中类型图的强连通分量安排组间依赖，组内将超类型放在子类型前。结构等价的 Wasm 类型仍可能对应不同的 Scoop 类型编号。链接器把 `Indices.heap` 的物理索引和 `Indices.nominal` 的名义编号分开。重排只影响物理索引。
5. 先排 imports，再排定义。分别分配函数、global、类型、tag、表、数据段等编号。静态函数表保留零项。为 `ref.func` 所需的函数生成相应的声明或表初始化。线性区从非零地址开始按对齐排布，检查段范围和内存初值。按 §7.2 编码，构造最小启动胶水和导出，输出单个 `.wasm`。原生继续独立处理最终 image、runtime 归档、目标 SDK 与系统链接器。

[跨库回归](../../tests/fixtures/driver/wasm-gc/)中，提供者定义泛型操作与普通方法，第二个库和应用使用同一个具体化。普通方法保留提供者的定义，ODR 正文只选择一次。跨库抛出和捕获共用同一 tag。变更提供者后实际输出变化，未变时命中已有结果。

## 8. 格式切换、工具和缓存

[manifest](../../compiler/slib/src/manifest.rs) 的通用 schema 为 8，container schema 为 6。目标能力、物理载荷和测试目录各自有明确的版本边界。此轮 Wasm GC 后端及布局能力采用第 2 版，测试目录第 2 版持久化 `use_process`。目标输入必须与本次工具链相容。原生 runtime ABI 38 包含稳定帧入口。

| 改动 | 同批必须跟进 |
| --- | --- |
| 指针 carrier、接口投影、布局角色或签名的持久编码 | identity 的编码、相关 LIR meta、ABI 版本、导入选择与实际消费这些记录的工具 |
| 目标选择、源码条件或必需 core 声明 | HIR 导出及模板条件、PM、`check`、LSP、driver 和目标 sysroot |
| 对象／Wasm 成员、链接引用与初始化计划 | `.slib` writer 与 reader、link-only 读取、`scoop-link`、构建记录及格式专测 |
| 原生 runtime 可观察的结构或入口真的发生变化 | 对应 C 头文件、runtime、生成方、平台断言和打包资源。仅移动 Rust 模块不改 C ABI |
| CLI 请求、profile 或结果种类变化 | 所有协议端、输出路径、安装清单、缓存更新条件和构建脚本 |

每次格式切换统一重建相关 host 工具、目标 core、系统库和依赖。旧输入在正常版本检查处报告需重建，旧缓存随生产工具和格式切换失效。禁止兼容别名、旧 reader 或把新旧目标当作可互换的布局。对同一批输入仍检查必要的目标、特性、物理签名和引用。调试或测试可用独立解析器与引擎检查产物，正常路径不重放已完成的语义与完整布局验证。

- [请求规范化](../../compiler/driver/src/request/normalization.rs) 先投影公共目标。check 无须发射环境。生产路径按目标取资源，把 C bridge、native build 和 SDK 配置封入原生分支。
- [runtime 选择](../../compiler/toolchain/src/runtime.rs)、[最终链接](../../compiler/toolchain/src/final_link.rs) 及 [scoop 构建键](../../compiler/scoop/src/cache/key.rs) 区分目标、影响生成的 profile、实际工具与依赖变化。目标库不依赖运行时选择的浏览器或 Node 路径。JS 适配器若作为独立文件分发，单独判断它的更新。
- 命中判断先于源码正文读取、预处理、复制、工具探测和链接准备。输入未变且结果在时直接复用。不能靠打开命中产物再校验内容决定命中。普通消费方真正需要读取依赖时走正常 reader。
- [目标准备](../../scripts/prepare_sysroot.py)、[目标构建](../../scripts/build_target.py)和[发行配置](../../scripts/release.toml) 按目标列出实际资源。wasm32 GC 只生产可用的目标库、宿主适配器和必要元数据。原生 C runtime、unwind、archive、调试工具及平台库不进入其准备流程。

## 9. 复审后的模块调整

### 9.1 值语义和写入

- `Switch` 传递判别域。由同一规则解释窄整数原始位模式、枚举判别值和物理比较常量。使用 -1、无符号最大值和同宽枚举检查折叠与执行。
- 区分 `Place` 和读出的值。对需要逐分量访问的操作，线性存储在求值点读取一次。已有分量直接复用，ZST 保留副作用。数组字面量、字段写、装箱和闭包捕获共享这条路径。已有字节布局保留字段映射，堆对象操作携带已绑定的类型。发射器不按槽查找堆类型或重算字节布局。
- 共享数组动作、字段绑定、操作数遍历及 TaskContext 的参数求值。逻辑字段序号、原生字节偏移、Wasm 列起点各有确定的含义。仅目标投影负责对象头、屏障、GC struct、连续存储或列操作。

### 9.2 调用与控制流

- 绑定后的函数和动态入口使用同一逻辑请求构造规则。按声明取参数、结果和实际隐式参数，保持函数模式及挂起语义。按真实调用需求分类，移除仅供测试读取的全模块函数类型投影。保留函数类型身份和实际使用的名义子类型关系。Wasm 的定义、间接调用点按请求取得共享的 `CallAbi`，外部调用仍消费提供方的签名。
- Wasm 在完整函数类型处检查支持的引擎边界，计入环境和其他隐藏参数。保留多值 ABI 和有类型的引用。原生仍独立决定寄存器、间接副本、C ABI 及返回位置。
- 共享函数保留块、局部、临时量与控制流。原生调用目标表和根扫描随原生执行数据保存。数据流分析按后继取得调用结果或异常定义，不因共享遍历构造空的原生表。共享操作内只保留真正需要区分表示的入口，无需再增加通用后端或一个 IR stage。

### 9.3 布局消费

- 原生静态存储的注册、初始模板和扫描使用一致的字段位置。可空接口仍占对象和表两个字段，元组 `(Label?, String)` 的第二个根在当前原生目标上位于 16。保留实际引用、边界、对齐与重定位检查。
- 数据地址决定 `Ptr` 的范围，函数表独立选择索引类型。归档按成员的目标取布局。接口值按 managed 与 metadata 排布，接口目录按目录字段排布，方法槽按代码地址排布。分别检查下游消费，避免只验证几何辅助函数。[目标目录](../../compiler/target-data/src/catalog.rs)负责从 Wasm 成员中的目标 ID 取得已登记的布局，写入归档和检查目标兼容性沿用同一查询。Native32 和 Wasm64 继续作为设计对照。

### 9.4 重构后复审

- R6 将 Wasm 标量到列的映射、记录分块和聚合展开归入 LIR 的 Wasm 数据模块。Byte、Short 的列保留压缩宽度，读出的分量均为 i32。可借用的数组复用线性布局已确定的字段。字段投影先确定逻辑字段存在，再计算此前的分量数，空字段可以和下一个字段共享起点。源对象的长度由该对象自身的类型决定，测试在成员合并前核对类型引用。
- R7 将接收者视图、继承槽和实参顺序留在共享调用下降。ABI 规划和调用点按同一规则取得动态请求。原生和 Wasm 均用请求 ID 索引既有计划。定义和调用点直接借用签名，Wasm LIR 需要持有签名时共享相应的 Arc，省去全模块的签名副本和动态请求重建。原生负责描述符、表地址、GC 效果及 C 参数转换，Wasm 负责堆视图和类型化间接调用。闭包与函数桥的目标查找不同，逻辑签名相同时可共享分类。Wasm 的直接、间接、分派和宿主调用都定义结果临时量。即使结果是只含 Unit 的结构体，也保留该结构体的表示。保持直接调用中运行时入口各自需要的处理，不增加通用后端接口。
