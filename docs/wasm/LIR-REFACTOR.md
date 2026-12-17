# LIR 与目标相关模块的职责重构

本文服务于[共享 LIR 与 wasm32 GC 目标设计](DESIGN.md)。重构前的描述以主线 `eb7e7685c` 为基线。文内新增的数据类型和模块名用于描述落点，实施顺序及验收见[分阶段实施计划](IMPLEMENTATION-PLAN.md)。每次迁移都要移除对应的旧决策点。

已经落地的入口包括 [ValueShape](../../compiler/lir/src/value_shape.rs)、[存储规划](../../compiler/lir-lower/src/storage/mod.rs)、[字节几何](../../compiler/lir/src/value_layout/geometry.rs)和[共享控制流整理](../../compiler/lir-lower/src/control_flow/mod.rs)。[ModuleData](../../compiler/lir/src/module.rs) 只关联完整模块的函数载荷与导出记录。原生签名、符号与站点属于 [NativeExecution](../../compiler/lir/src/function.rs)。[函数遍历](../../compiler/lir-lower/src/function/operations.rs)共用基本块、标量、聚合和指针 lowering，[Wasm 投影](../../compiler/lir-lower/src/wasm.rs)和[独立的发射器](../../compiler/codegen-wasm/src/lib.rs)已用于对象与线性位置混合的执行专测。下文按迁移前的问题解释各项设计。

## 1. 边界与取舍

[实现规范 §2](../specs/SCOOP-IMPL-SPEC.md)把 concrete MIR、LIR 准备、ABI 规划、LIR 完成和发射分开，这个分工保留。变化发生在 LIR 能表达的物理表示，以及各模块获得的目标事实。

- **共享到具体操作。** 两个后端都需要的求值顺序、已绑定调用、值快照、投影、逻辑分派槽、正常和异常后继只下降一次。按不同 target 编译时各运行这套算法，各自保留完整结果。
- **按用途选择实现。** 裸指针运算取地址域，字段访问取存储投影，分派取表视图，调用取整签名，GC 与异常分别取实际回收和展开机制。一个函数可以读线性内存，也可以读 GC struct。普通 wasm32 将来可复用字节布局和 Wasm 发射，wasm64 GC 可直接复用引擎堆表示。
- **在信息完整处决定物理实现。** MIR 先确定位置和清理的可观察语义。表示规划保留类型身份和分量。具体存储与 ABI 分别消费这些事实。函数 CFG 确定后完成原生根和异常处理，最终入选的定义集合交给链接器编号。
- **只为实际使用者拆分。** 保留一份 `Module / Function / BasicBlock` 主体和共享操作。原生的内存、机器根、展开与对象文件细节进入专属分支。Wasm GC 有自己的类型和访问描述。无需再引入一层通用 IR、后端注册系统或六份架构实现。

直接在 MIR 处分出一整套 Wasm lowering 会复制字段投影、调用适配和跨 Cone 物化。只在当前 LIR 之后更换 emitter 又会碰到已被改写成裸偏移的字段、已消失的类型关系以及为原生 runtime 构造好的调用。分界据此放在现有 LIR prepare 和 complete 内。

## 2. 目标事实和模块归属

### 2.1 一个目录，按职责取用

[静态目录](../../compiler/target-data/targets.toml)继续是合法目标组合的唯一来源。保留 `ValidatedLirTargetSelection` 的一次选择和类型化投影。把[当前目录构建](../../compiler/target-data/build.rs)中所有目标必填的 LLVM、原生部署和 C 工具项移入原生记录。[Python 目录读取](../../scripts/target_catalog.py)同样先区分组合，再读取专属字段。建造数据时选择完整的分支，不用空字符串、假 Mach-O／ELF、虚构的 Rust target 或成串可空属性表示 Wasm。

| 数据归属 | 内容 | 生产和消费 |
| --- | --- | --- |
| 目标身份与源码条件 | target ID、规范 triple、arch、os、env | `target-data` 组合，manifest、PM、driver、打包脚本消费。host 只决定运行哪套工具 |
| 语言层目标事实 | 地址可表示范围、布局查询规则、可用的 core／外部接口族 | driver 从已选目标投影到 HIR 输入。`hir-lower`、check、LSP 共用，前端不依赖 LLVM 或 LIR 实现 |
| 可寻址数据布局 | 端序、各标量 size/align、原始地址与静态函数指针的表示、实际地址空间的范围 | `lir` 定义数据，`target-data` 提供具体值。布局、裸指针和 C 存储规划消费 |
| 托管表示 | 直接指针及 metadata 布局、对象头与扫描规则，或 Wasm GC 堆类型与引用规则 | `lir-lower` 依据具体类型产生字段和数组计划。原生对象上限仅用于实际原生分配 |
| 调用和异常 | Scoop 调用分类、外部调用的可用种类、原生展开或 Wasm tag | codegen ABI 规划只读完整签名和物理表示，LIR 绑定调用及异常边 |
| 发射和最终组装 | Native 的 LLVM profile、frame、对象 machine、relocation、SDK、链接器，或 Wasm 的内存和表地址类型、模块特性、宿主 ABI | compiler 与 linker 各取自己的记录。宿主 JS 适配器不选择类型布局 |

具体重构 [TargetLayoutDescription](../../compiler/lir/src/target.rs)、[BackendProfileContract](../../compiler/lir/src/backend.rs)、[目标选择](../../compiler/lir/src/target_selection.rs)及 [TargetDefinition](../../compiler/target-data/src/catalog.rs)。以共同的数据布局加封闭的 Native 和 WebAssembly 记录组织。Native 继续要求完整的目标、LLVM、frame、EH 与对象格式组合。WebAssembly 首个有效组合只绑定 memory32、table32、引擎 GC、标准 EH 与相应宿主 ABI。相互依赖的选项由同一组合提供，禁止按宿主位宽、C `long`、对象格式或名称后缀补全。不要为远期目标先造可配置的笛卡尔积。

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

目前 [lir::Module](../../compiler/lir/src/module.rs) 同时持有 release hooks、C 函数和数据桥等信息。[lower_graph](../../compiler/lir-lower/src/lowering.rs) 在同一条流程上完成 `native_abi.complete`、类型描述符、初始化、gateway、callback、函数正文、roots 和模块组装。逐个添加 `is_wasm` 会使目标判断进入每个调用者。

下表给出 `lir-lower` 内的职责。名称表示建议归属，已有文件能承担同一职责时直接复用。实际拆分随相应的生产者和消费者一起进行。

| 模块 | 生产的结果 | 不应依赖的内容 |
| --- | --- | --- |
| `dependencies` | 已绑定 MIR 引用需要的布局、调用、定义及初始化记录。使用与后续 lowering 一致的角色选择 | slib reader、文件 I/O、driver 实现 |
| `representation` | 按具体类型建立 `ValueShape`。先分配类型身份再建立递归引用、字段和变体投影 | ABI 传参方式、GC 根、LLVM 类型和模块内编号 |
| `storage` | 从值和具体位置确定 `StorageLayout`。统一字段几何、取址、快照以及分量映射 | 整签名分类、safepoint 活性和调用寄存器 |
| `dispatch` | 使用上游已解析的方法来源、继承关系和最终实现，派生逻辑表视图与所需签名 | 原生表的字节偏移、Wasm 字段编号 |
| `abi` | 建立请求并将 `scoop-abi-plan` 返回的 `CallAbi` 绑定到定义、调用和 adapter | 普通值存储的构造、重新计算字段位置和 scan |
| `function` | 共享 MIR 遍历、实参顺序、快照、操作和临时值编号，消费上述计划 | 第二套按目标遍历 MIR 的函数构造器 |
| `control_flow` | 普通和异常边、清理、分支折叠、裁剪与引用重映射。复用 [lir::dataflow](../../compiler/lir/src/dataflow.rs) 的操作数和定义遍历 | 依靠是否有原生 safepoint 推断内存效果 |
| `native`、`wasm` | 各自处理确实不同的机器合同、原生根与 bridge，或 GC 堆类型、宿主入口和 tag。专属实现可就近放在所属功能模块中 | 复制整套公共 pipeline |

`lowering` 只串联这些步骤。准备阶段先取得参与签名的值和逻辑槽，再申请完整 ABI。绑定后才填物理分派入口，不形成 TD 和调用分类互相等待的循环。`callable_abi / exact_callable_abi / layout_exports` 从同一份结果生成导出。

在完整 `Module` 中保留 cone、函数、逻辑初始化和定义身份。用 `Native { … }` 或 `WasmGc { … }` 封闭分支承接目标载荷。在实际需要的函数和操作上同样区分载荷，见 §6.1。公共算法按数据的用途消费，不能为满足另一分支而构造伪造记录。无需新增一套通用后端接口，也无需在 W2 的第一个 Wasm 用例前移动所有原生文件。

## 3. 分开值、存储与调用

改造前，`abi::classify_storage` 先调用 `safepoints::lir_size_align` 和 `safepoints::root_scan`，再创建 `AbiValue / AbiZst`。[局部变量](../../compiler/lir-lower/src/function/places.rs)、[字段读写](../../compiler/lir-lower/src/function/objects/storage.rs)、[指针](../../compiler/lir-lower/src/function/pointers/storage.rs)、[MaybeUninit](../../compiler/lir-lower/src/function/maybe_uninit.rs) 和 [box](../../compiler/lir-lower/src/function/boxing.rs) 都直接或间接依赖这条路径。只把两个函数移出 safepoints，普通存储仍会要求字节数、ABI 和扫描描述。

新的数据流如下。图中的名称代表同一份 LIR 内的不同用途，无需新增 stage。

```text
exact type + bound fields                         → ValueShape
ValueShape + MIR place + storage use              → StorageLayout
ValueShape + whole signature + any needed layouts → CallAbi
native storage + final CFG + native call sites    → native root plans
```

`StorageLayout` 和 `CallAbi` 分别消费 `ValueShape`。仅当调用约定需要字节几何时才传入对应布局。原生间接调用可能要求额外的参数副本或结果位置，complete 用已知存储布局创建这些位置。普通位置不以调用分类结果作为自身类型。

### 3.1 ValueShape 保留值的组成

- 按具体类型保留标量种类、整数符号与位宽、裸地址用途、引用目标与可空性、接口身份、函数签名及调用模式。聚合保存有序字段和变体投影。按引用递归时引用已建立的类型身份，避免无限展开。ZST 没有载荷，仍有类型身份与求值行为。
- 保存值复制时必须保留的内容。`@CLayout` 的可观察 padding 随整个值复制，包括作为另一聚合字段、数组元素、box payload 或返回值时。布局给出具体字节范围。`MaybeUninit` 允许清零的内部槽，不能据其 payload 推导有效值或可复用的 niche。
- 在 [LirType](../../compiler/lir/src/types.rs) 和已有类型表中保留这些事实或到它们的类型化引用。局部临时值使用本 Cone 的引用，持久边界使用 exact identity。普通算术操作沿用已确定的整数语义，无需携带整棵源码类型。具体的 LLVM 类型和 Wasm 局部编号留给各自 emitter。

### 3.2 Place 与 StorageLayout 描述具体存储

`Place` 标识可被观察的存储位置及生存期。`StorageLayout` 按位置用途给出 ZST 处理、字节几何或有序槽投影。一个类型可以同时用到多种布局。保留 [LayoutKey](../../compiler/identity/src/entity/runtime_identity.rs) 的 `exact type + target profile + representation role` 区分需跨 Cone 共享的布局。保留 ManagedValue、ManagedObject、CValue 的区别，把 NativeFunctionPointer 改为描述用途的 StaticFunctionPointer。只在本函数使用的临时位置无需新增持久身份。

以 wasm32 GC 的 `Buffer` 为例，普通临时值可用持有完整字节的分量，GC 对象可以存多个字段。取址使用 16 字节、8 对齐的连续位置。两个已复制的变量各有自己的位置。若从已取址变量读取一个值，此次读取必须反映此前的别名写入，不能用取址前的旧分量代替。`sizeOf / alignOf` 只消费合法的可寻址字节布局。

**迁移现有存储消费者。**

1. 将 [LocalStorage](../../compiler/lir/src/function/place.rs) 的普通非零分支改为值与位置的绑定，保留逻辑 ZST 和取址 ZST。`IncomingResult` 的 sret 关系只在对应的原生间接调用中绑定。`address_taken` 对非零值也有意义。`@CLayout`、裸指针和全局存储从相同的字节布局获得 size、align 与投影。
2. 将 [StructDef](../../compiler/lir/src/metadata/structs.rs) 中无条件存在的 size、align 归入实际字节布局。字段读写、box、数组、闭包、frame 和 `MaybeUninit` 取得具体投影。共享的装箱操作携带精确 payload 身份与值快照。原生专用的 [TD、payload_offset 与字节位置](../../compiler/lir/src/boxing.rs) 由该分支持有。
3. 将普通尺寸与几何查询收归 storage，去掉 `abi::classify_storage → safepoints`。原生按含引用的具体字节布局派生一次 scan，供分配、静态根、调用与活性处理读取。引擎槽用分量类型表达引用。普通存储无须先选 ABI 或生成 scan。

**字节布局。** 复用 [StorageLayoutCursorV1](../../compiler/lir/src/value_layout/geometry.rs) 的字段放置、pack、padding、尾对齐和溢出算法。把 `require_target` 中针对所有存储的 `maximum_managed_object_size` 检查移到实际原生对象的分配边界。线性内存按地址域及分配范围检查，GC 数组按后备元素数检查。不要把语言对齐、C 结构约束和原生对象上限混为一项。

按 [LoweringContext](../../compiler/lir-lower/src/target.rs) 和 [TypeInstanceShapeV1](../../compiler/lir/src/type_descriptor.rs) 的实际调用归并对象头、String／数组前缀、闭包 invoke、Throwable 和 TD 字段位置。移除手算副本和 [Throwable 固定偏移](../../compiler/lir/src/runtime_abi.rs)。debug、分配、字段操作、扫描和导出取同一结果。Wasm GC 对象不构造原生前缀。

**跨挂起取址。** 以下用例区分值活性和位置活性。

```text
x = 42
p = addressOf(x)
suspend()
return p.load()
```

此处恢复后直接使用的是 `p`。只保存 `p` 的数值不能延长 `x` 的存储寿命，重新创建一份含 42 的局部也无法维持原地址。当前 [MIR 协程 lowering](../../compiler/mir-lower/src/coroutine.rs) 在创建 frame 前依据 `live_after` 选择保存项，[frame.rs](../../compiler/mir-lower/src/coroutine/frame.rs) 还会按状态复用字段。因此位置需求必须在这两步之前得到处理。

- **MIR** 在仍可能经指针观察的作用域内保留原位置，覆盖正常、恢复失败、取消及 finally 路径。第一版可保守保留作用域跨过挂起点的已取址局部，不能因仅有间接读取而删除、拆字段或提前复用。原来按值保存的优化继续用于没有可观察地址的局部。不引入通用指针逃逸分析。
- **LIR** 依据生存期选择物理位置。原生普通调用复用栈位置，跨挂起时核对现有实现，确保位置不会因返回或移动 GC 失效。Wasm 只给需要地址的 GC-free 值分配线性存储。静态区、临时栈和借用区互不覆盖，保留 0。ZST 的每个独立取址位置使用至少一个满足对齐的字节。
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

今天 [lower_field_access](../../compiler/lir-lower/src/function/objects.rs) 与[赋值](../../compiler/lir-lower/src/function/statements.rs)先查 class 字节偏移，再进入 [load_heap_value / store_heap_value](../../compiler/lir-lower/src/function/objects/storage.rs)。发射端看到 [HeapLoad](../../compiler/lir/src/instruction.rs) 时，源字段可能已无法和同一偏移的其他用途区分。分配 class 与闭包也已成为带 TD 和字节数的 `ManagedRuntimeFunction::Alloc` 调用。Wasm 如果从这里开始，只能猜测字段和对象种类。

改成下面的流向。示意中的名字只表示数据归属。

```text
prepare
(owner storage layout, bound field identity) → FieldStorageId
  FieldStorageId → { owner layout, value shape, projection }

complete
  value = LoadField(receiver, FieldStorageId)
  StoreField(receiver, FieldStorageId, value)
  object = AllocateObject(InstancePlanId, allocation effect)

projection
  ZeroSized
  Bytes(offset, access alignment, load/store plan)
  WasmFields(heap type, ordered field projections)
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

[ArrayLayoutV1](../../compiler/lir/src/metadata/arrays.rs) 目前必须构造 `TypeInstanceShapeV1::inline_array` 和字节分配上限。保留 `ArrayAllocDynamic / ArrayGet / ArraySet` 等操作以及对元素 exact type 的关联。共同的逻辑长度、元素投影和访问顺序独立于后备存储。

| 存储方式 | 所需数据 | 分配及访问 |
| --- | --- | --- |
| 字节连续的对象内元素 | 前缀、元素字节布局、stride、实际分配上限，原生含引用时有 scan | 当前 Native64 复用已检查的 allocation size、偏移、屏障和批量复制。日后线性堆目标可复用字节几何 |
| 引擎槽 | 包装类型、实际分量到后备数组的映射、packed 读规则、计数转换 | 一个分量用一个 GC 数组。多个分量用同一容器下的多列，GC-free 聚合与含引用聚合共用同一套访问和快照算法 |
| 零大小元素 | 元素身份、对齐、容器身份与 i64 长度 | 只分配容器。保留逻辑检查、初始化调用和 RHS 副作用 |

[MIR 数组 lowering](../../compiler/mir-lower/src/body/arrays.rs) 已经完成一次求值和语言级 bounds check，异常后继由 MIR 决定。沿用 [ArrayGet / ArraySet](../../compiler/lir/src/instruction.rs) 的检查前提，包含优化后已经证明安全的访问。LIR 只处理具体后备存储的范围、下标转换和安全的地址计算。不能在 emitter 再发一遍语言检查，也不能将越界异常替换为引擎 trap。

以 `MutableArray<Buffer>` 为例，可以用两列 i64 保留各元素的完整记录。分配时分别验证每列能容纳逻辑元素数。仅当确实需要连续区时检查 `count × 16` 是否可表示、对齐和实际容量是否足够。不能把单个 GC 字节数组的长度上限套在所有多分量数组上。普通数组不为每种 GC-free 复合值增加独立的字节后备实现。可观察的 padding 同样参与整值复制。ZST 继续按 i64 计数。

### 4.3 让清理和别名使用同一份借用状态

[MIR 借用](../../compiler/mir-lower/src/body/data_borrow.rs) 已经构造 callback 和 try/finally。将 `PushPinFrame / PopPinFrame` 替换为带源对象和借用种类的作用域开始与结束操作。结束操作必须能取得对象和本次清理所需的状态，不能只剩一个裸地址。[LIR 借用](../../compiler/lir-lower/src/function/data_borrow.rs) 依据存储计划分别绑定原生 pin 帧或 Wasm 的暂存与提交。保留共享求值顺序、回调签名、返回值和异常传播。

- 最外层取得连续区，将分量按字节布局打包。只对允许借出数据的容器保留活跃状态，0 表示无活动地址。嵌套借用复用地址，只有取得该区的作用域负责提交和释放。只读数据可继续访问原后备。
- 可变容器借出时，线性区是唯一可写存储。`get / set`、部分字段更新、spread、转换、范围复制和迭代使用相同的存储投影。源和目的分别选择当前存储。两端都在引擎数组时才直接用对应的 `array.copy`，同一区间重叠操作保持原语义。
- 外层正常或异常离开时按同一映射把可变内容解包回已有各列，清除状态并释放。清理过程保留对象 ref，不回调或重新分配托管后备。完整别名合同见[目标设计第 5.3 节](DESIGN.md)。

## 5. 调用规划与分派

### 5.1 沿用两段式 lowering

当前 [driver](../../compiler/driver/src/lir_pipeline.rs) 调用 `prepare → scoop_codegen::plan_abi → complete`。[scoop-abi-plan](../../compiler/codegen/abi-plan/src/lib.rs) 已经独立于 LLVM，但入口无条件取得 `ProcedureAbi`。[AbiPlanningValue](../../compiler/lir/src/abi/planning.rs) 中 `ScannedAggregate(AbiValue)` 可以描述原生间接参数，却不足以回答 Wasm 签名里分别有哪些引用和数值。

1. **准备。** 逻辑实参和结果引用 §3 的 `ValueShape`，保留 ZST、标量、聚合、接口和确切调用种类。对 Wasm 提供有序分量和打包映射。隐藏 receiver、闭包环境、continuation 仍由相应 callable 绑定产生。[请求构造](../../compiler/lir-lower/src/abi/plans.rs) 中遍历 `RuntimeAbiSymbolV1::ALL` 以及构造 release、root、native-app 请求的步骤归入原生分支，Wasm 只请求实际需要的入口。
2. **分类。** driver 直接编排 `scoop-abi-plan`。把原生 `procedure_abi / registers / aggregate / c` 置于 native 分支。现有整签名寄存器消耗、回退到间接传递、sret、byval、C 窄整数扩展和目标特例留在这里。Wasm 分类器只接受内部调用、模块内静态函数指针调用和已声明的宿主边界。复用现有请求顺序和一次性返回整组结果的约束。
3. **绑定。** 结果保留一个逻辑参数对应 0 至多个物理参数的精确范围、进出转换、结果恢复及完整函数类型。定义、直接调用、间接调用、虚表项、函数引用和适配 thunk 都引用同一个计划。跨 Cone 按持久 callable 身份关联 provider 签名，不由 consumer 重新猜参数分类。完成后不得留下未分类请求或缺少存储的间接参数。
4. **发射。** LLVM 消费已有物理属性，Wasm emitter 直接使用签名、参数绑定和打包映射。模块编号留到链接。类型或 ABI 不相容在消费相应的真实边时报告，发射器不做第二轮分类。

**去重边界。** 当前 [SignatureBuilder::mir_scoop](../../compiler/lir-lower/src/abi/prepare.rs) 先经 [lir_type](../../compiler/lir-lower/src/metadata/types.rs) 把参数压成物理种类，再以 `HashMap<LirType, AbiPlanningValueId>` 复用请求。这样 [IntegerKind::scalar_type](../../compiler/lir/src/integer.rs) 只留下宽度，所有 interface 会变成 `Interface`，class 与闭包都变成 managed pointer。直接将这项去重用于 Wasm 会丢失签名和转换依据。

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
- 编码或实际支持的引擎存在函数形参数等限制时，在形成该模块或加载时报告具体函数、所需形状与对应限制。不要静默截断、转成整数引用或回退到另一套未声明的 ABI。实测大聚合与 core 中最长签名后再决定是否有必要引入大值间接传递。

### 5.3 以接口值检验复用

[InterfaceLayouts](../../compiler/lir-lower/src/metadata/interface_layouts.rs) 当前把方法匹配、父接口关系和 `parents: HashMap<InterfaceId, u32>` 中的槽偏移放在一起。[表构造](../../compiler/lir-lower/src/metadata/descriptors/interfaces.rs) 随后从实际实现表推导物理根和别名。按下面的顺序拆开。

1. `dispatch` 读取 MIR 已解析的 exact interface、方法来源和实际实现。每条父路径保留对应的逻辑方法视图，处理默认实现、菱形继承与同签名不同泛型来源。复用既有 adapter／thunk 的选择和逻辑签名请求。结果不含物理偏移。
2. ABI 规划给出槽要求的完整调用合同，必要时用已选择的适配入口连接隐藏 receiver 与实际实现。先确定调用约定，再安排表项。两种后端都不再查找方法或重新选择实现。
3. 原生从逻辑视图派生完整槽数组、共享存储及 [DispatchTableLayout](../../compiler/lir/src/metadata/interface_tables.rs) 偏移。Wasm 从相同视图派生表类型、函数引用与父表字段。子接口转父接口时分别消费槽偏移或父表访问路径。

接口值的存储计划包含对象与表视图的投影、判空分量和物理访问。Native 的 object 和 itab 使用各自的 pointer kind。按实际大小和对齐排布，只有 object 被扫描。物理 dispatch slot 的步长由该表的槽存储确定，与指向表的 metadata pointer 独立。

| 情形 | object 与 itab | 接口值的存储 | 判空和身份 |
| --- | --- | --- | --- |
| 现有 Native64 | 偏移 0、8 | 16 / 8，scan 为 `[0]` | 只看 object |
| 两种指针均为 4 / 4 的原生布局推演 | 偏移 0、4 | 8 / 4，scan 为 `[0]` | 同上 |
| wasm32 GC 和 wasm64 GC | 对象 ref、对应接口的表 ref | 两个 typed 分量，无源码字节尺寸 | 同上，空接口可无物理槽 |

首版 Wasm 为每种 exact interface 建立表类型，表中放完整方法签名的函数引用和必要的直接父表视图。每个具体实现的表在模块初始化时建立。已知子接口到父接口时直接投影父视图，动态转换按实际类型和目标接口身份查找。空接口的匹配成功与有无槽分开表示。菱形继承复用已经解析的最终实现，保留各条合法父路径。表对象的身份不可观察。隐藏 receiver 只传对象，按槽签名适配需要具体 receiver 的实现。Wasm 的表 ref 和 `FunPtr` 所用函数表是两个不同概念。

需要成组移除的重复决策有以下几组。

- [metadata/layouts](../../compiler/lir-lower/src/metadata/layouts.rs)、[字段几何](../../compiler/lir-lower/src/metadata/layouts/shapes.rs)、[根布局](../../compiler/lir-lower/src/storage/layout.rs)、[niche](../../compiler/lir/src/types.rs)、[exact layout](../../compiler/lir/src/exact_layout/replay/scalar.rs)、[静态存储](../../compiler/lir/src/production/static_storage_registrations.rs)都取得同一计划，去掉各自的 `16 / 8`。导入的已确定布局直接复用。
- [AbiDirectParts::interface](../../compiler/lir/src/abi/direct.rs) 和 [AbiCoercion](../../compiler/identity/src/abi_carrier.rs) 不再以固定的两个八字节分组定义语言接口。Native 按已排布的两个分量产生物理参数和身份，Wasm 不使用原生 coercion。
- [接口转换与父表投影](../../compiler/lir-lower/src/function/interfaces.rs) 中命中 entry 后取 slots 的偏移 8 来自目录项的字段布局，父表投影的步长 8 来自表内槽布局。分别绑定这两种投影。[原生 dispatch 发射](../../compiler/codegen/src/shape_definitions/dispatch.rs) 的 `offset() * 8` 也要消费同一张表的物理偏移或以真实槽类型索引。Wasm 的父表视图没有相应的字节乘法。slot 的逻辑次序、实现选择和调用签名继续共享。

## 6. 控制流、GC 与异常

### 6.1 从 MIR 循环处理到 LIR 函数收尾

**先处理 MIR 中的轮询依赖。** [MirOptimizationOptions::release](../../compiler/mir-lower/src/optimization.rs) 目前用 `poll_interval() > 1` 决定是否进入 [poll_chunks](../../compiler/mir-lower/src/optimization/poll_chunks.rs)。其中同时有循环融合、循环识别、已证明检查的消除、poll 移动和分块计数器。只移除 LIR 的 `ManagedPoll` 仍会留下多余的 MIR 分块。关掉整段又可能失去可复用的优化。

1. 共用循环头、归纳变量、行程范围和异常出口的分析。通用融合、检查消除各自使用真实的合法性条件。已由上游证明的条件直接复用。若某个变换依赖分块上界才成立，则保留这个前提，不能把它直接移到无分块的循环。
2. 将 [LoopHeaderPollTarget](../../compiler/mir/src/control_flow.rs) 的握手需求和普通循环头区分。由 driver 在现有优化输入中提供是否需要原生协作轮询。MIR 保留独立于轮询的循环信息，原生分支才移动 poll、引入为 poll 服务的分块和 `$poll.remaining`。不得把所有循环识别都建立在 poll 列表上。
3. 以同一个含数组读取的循环验证两个目标。无论是否需要轮询，均保留必要的异常和已证明安全的优化。原生按原约束产生 poll，Wasm 不产生仅为轮询服务的计数器、分支和调用。其他有实际收益的循环变换仍可各自选择。

**再拆分 LIR 中的公共整理。**

[safepoints/mod.rs](../../compiler/lir-lower/src/safepoints/mod.rs) 的 `normalize` 已经负责常量分支折叠和不可达块消除。它在 release 的 direct-call specialization 与 poll 插入前执行。以此为切分点安排现有 pass。

| 顺序 | 公共路径 | 原生路径 | Wasm GC 路径 |
| --- | --- | --- | --- |
| 构造 | 绑定实参与结果、保存普通与异常边、生成完整临时值类型和资源清理关系 | 记录需要机器根的调用、分配及循环位置 | 保存有类型的分量、tag 和作用域退出动作 |
| 整理 | 共享分支折叠、裁剪、块引用重映射和仍成立的调用简化 | 同步重映射原生 poll 候选 | 同步重映射异常区域与清理出口 |
| 收尾 | 复用 def/use、基本块和终结操作数访问 | 执行依赖根协议的叶函数判定与特化、入口／循环 poll、活性、根计划、异常重定位和 release 检查 | 保留引擎可见的活引用，完成 typed exception handler 绑定。无需为 GC 运行原生活性分析 |
| 发射 | 已无待定的调用和清理决策 | LLVM、statepoint、机器栈及展开信息 | Wasm locals、结构化控制流、标准 EH |

以 [Instruction::BoxValue 和 ArrayAlloc](../../compiler/lir/src/instruction.rs) 当前必带的 `SafepointSiteRef + StatepointLiveSet` 为例。公共字段保存结果、实参、布局和执行效果。把目标专属数据放进完整的分支。原生可收集点带站点、活跃值和根计划，原生叶调用保留已证明的 leaf 合同，引擎分配带确定的堆类型和初始化方式。`CallSite` 同样分开托管调用的执行语义、原生过渡和目标 GC 协议。没有原生站点的操作不分配编号。

[Function](../../compiler/lir/src/function.rs) 保留共享签名、逻辑参数、call targets、locals、temps、blocks 和 entry。将 `safepoints: SafepointIdentities` 放入原生函数载荷。`GcEffect` 表示语言调用效果，不能同时充当“发射 LLVM GC strategy”的开关。`value_ty` 应从位置和签名取实际值表示。静态托管 global、Context 和初始化状态在公共语义上不必具有 `RAW_PTR / METADATA_PTR` 类型，只有实际取址的操作才返回地址。

临时待决信息只存在 `lir-lower` 内部。以函数收尾作为生成完整 LIR 的边界。不要让已完成的 native 调用带可空根计划，也不要给 Wasm 构造虚假 site、空 stackmap、无意义的 `RefScan::None` 或 `NoGc` 调用。引擎上的普通调用可以分配。真正的 `@NoGC` 仍按语言规则检查。

迁移时还要拆出[常量传播](../../compiler/lir-lower/src/control_flow/constants.rs)中的内存影响判断。今天 `BlockConstants::apply` 使用 `instruction.safepoint().is_some()` 和调用来决定何时忘掉已取址局部的已知内容。公共折叠应依据操作真正可能改写的存储。已知唯一目标的直接写更新相应事实，未知别名写、可能回调的操作、写入结果槽和可能触及借用区的批量操作要使受影响的事实失效。保守处理无法区分的地址。用 `@NoGC` 函数通过裸指针改写局部后再分支，以及借用中同时经数组别名和指针读写，验证即便没有原生 safepoint 也不能折叠成旧值。

### 6.2 原生扫描宽度与长度宽度

当前 [scan/ranges.rs](../../compiler/lir/src/scan/ranges.rs) 把 `REFERENCE_BYTES = 8` 同时用于引用槽大小、地址对齐、数组长度宽度以及 stride 检查。[C 扫描实现](../../runtime/src/gc_binding/scan.h) 则通过 `void **` 访问引用槽，以 `uint64_t` 读取长度。简单把 8 换成 `pointer_size` 会把数组长度也缩成 4。

- 本轮只要求公共 API 不依赖该常量。Native64 在原生扫描模块中继续按现有尺寸检查范围、重叠、首元素与 stride。引用宽度和长度宽度分别来自各自的字段合同。引擎 GC 的局部、静态值、对象与数组由有类型的槽追踪。公共路径用值的分量回答是否含引用，不能从 `RefScan::None` 推断源类型是 GC-free。
- 以下是后续 Native32 端口的设计反例，不是本轮验收要求。两个 4 字节引用可在偏移 0、4，若长度在 8 则占用 `[8,16)`，首元素 12 必须被拒绝。实际 i64 对齐、指针大小、表内 offset 和 count 的编码要分别确定。首版不为此建立第二套 collector 或模拟目标。

当前 Native64 的对象头、TD、scan 表、栈恢复、原子更新和 C 断言仍有效。将来真正引入 Native32 时再处理 [metadata 头](../../runtime/include/scoop_runtime_metadata_v1.h)、[运行时 bundle](../../runtime/src/platform/bundle.c)、[GC heap](../../runtime/src/gc/heap_internal.h) 和 [callback](../../runtime/src/callback.c) 中的尺寸、标志位、原子与机器假设，并按实机约定完成 stackmap、unwind 与异常测试。此轮不移植 C runtime。

### 6.3 正常边与异常边一起结构化

MIR 保留 throw 的对象、匹配顺序、pending action 和 cleanup 的具体后继。机器记录的创建、截获、恢复或销毁属于 native。Wasm 在 LIR 中绑定统一的 Scoop tag 与有类型的异常值，将每个可能抛出的区域关联到既有处理块。处理失败沿原有边继续传播。线性栈退出、借用提交等编译器清理与用户 finally 的顺序要由作用域决定。挂起只退出当次物理调用，不能提前运行源码 finally。

Wasm emitter 将入口、循环头、回边和出口整理为 `block / loop / if / br`。多前驱值用有类型的局部和边上的并行赋值传递，解开交换环时需要临时值。内部可空 local 恢复为非空引用前必须已有支配赋值。可抛调用使用 `try_table`，目标块接收 tag 载荷后再进入对应异常后继。分支不能跳进一个尚未进入的 try。难以直接嵌套的多入口强连通分量采用局部 `loop + br_table`，仅给这部分分配状态。若异常边跨越该区域，则按可抛调用就近捕获、赋值并转到原后继，不复制 finally。线性 CFG 和常见循环无需解释器式总分发。

## 7. 跨 Cone 产物和最终链接

### 7.1 从依赖请求和完整 LIR 输出拆分目标合同

**导入端。** [lir-lower 的依赖收集](../../compiler/lir-lower/src/dependencies.rs) 已接管 MIR 引用收集，与[全局存储](../../compiler/lir-lower/src/globals.rs) 复用同一处 CValue、NativeFunctionPointer 和 ManagedValue 选择。原生分支为需要的 String、class 和 interface 请求 TD 与注册项。[生产编排](../../compiler/driver/src/request/preflight/production/layout.rs) 在调用 prepare 前消费这些依赖。

1. 在 `scoop-lir` 定义依赖请求和选择结果的数据。沿用已绑定的 provider、exact type、callable、布局角色和初始化身份。`lir-lower/dependencies` 从已完成的 MIR、已选目标、依赖的导出视图生成必要请求。共用同一处布局角色选择，后续 globals、box 与导出按已经确定的角色引用记录。
2. 依赖请求区分实际语义和物理用途。引用一个外部类型可要求它的值布局、分派或运行时身份。原生分支据用途请求 TD、类型注册或 immortal 对象。Wasm 分支请求所需的堆类型定义、具体函数签名或数据引用。使用外部类型不自动使它的全部运行时定义可达。
3. driver 负责按需打开 `.slib`，把已读的导出视图传给 lowering，再以请求调用 reader 和现有[依赖选择](../../compiler/driver/src/request/preflight/production/layout_selection.rs)。将选择结果传入 prepare。这里处理实际读取、缺失项和合同不匹配。driver 不再匹配 MIR 类型或推导布局。`lir-lower` 不依赖 reader 实现。
4. prepare 将选中的持久引用映射为本 Cone 的局部引用。[外部调用](../../compiler/lir-lower/src/external_callables.rs) 消费 provider 保存的调用合同，使用本地值与位置映射绑定逻辑参数。保留语义签名及 GC 效果检查。只有原生目标要求外部 root plan。

**输出端。** [ConeLirOutput](../../compiler/lir/src/cone_output.rs) 在构造 foundation 时就会进入[定义投影](../../compiler/lir/src/foundation/projection/definitions.rs)的 callable runtime scan 计算。生产 section 还要求 registration。Wasm 必须早于这些原生操作取得独立的完整输出。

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

| 保存内容 | 在哪个边界确定 | 留给最终链接的工作 |
| --- | --- | --- |
| 已有定义身份、provider、Strong 或 ODR 归属、联合保留的物理成员 | 复用 §7.1 的共同定义记录，成员只引用它 | 选 provider、去重和可达性 |
| struct、array、函数类型、基类、字段类型、可变性、可空性、packed 形式 | 类型布局及 ABI 规划 | 组织递归组，编号，解析类型引用 |
| 函数参数与结果、locals、已结构化的 Wasm 指令 | emitter | 替换跨定义的立即数并写最终 body 长度 |
| 类型目录项、dispatch 表、globals、常量、只读数据、线性存储要求、函数表使用和初始化入口 | 各定义的 producer | 分配模块内类型身份、表项、静态地址，合成启动顺序 |
| 宿主 import 的 module、name 与完整签名，Scoop 异常 tag 引用 | 目标 ABI 与实际使用方 | 合并相同 import，拒绝冲突，解析到一个 tag |

成员内把连续的已编码指令字节与**需解析的有类型立即数**交替存放。比如一个 `call` 保存 opcode、目标 callable 引用及随后无需修改的字节。`struct.get` 的类型引用待解析，字段序号已固定。局部编号、分支深度及普通数值当场编码。local 的 ref 类型、块签名、`ref.func`、tag、global、函数表项、静态地址和段索引同样保留各自的引用种类。每条引用记录所需的编码方式，区分无符号索引、带符号 heap type、地址常量及允许的 addend。链接按最终值重编码 LEB 并重算函数、段和 section 长度，不能原地覆盖变长编号。以这些引用投影成员依赖，省去第二份手写引用清单。

[wasm-tools](https://github.com/bytecodealliance/wasm-tools) 中的 [wasm-encoder](https://docs.rs/wasm-encoder/latest/wasm_encoder/) 可用于指令和 section 编码，`wasmparser` 用于针对性结构检查与测试。实施时按仓库要求确认维护状态和可用的 GC、标准 EH API。无须实现 WAT 往返、完整 Wasm 解析器或新的通用汇编 IR。日常构建不依赖外部优化器。

### 7.3 从现有 native linker 抽取定义选择

[ProgramLinkData](../../compiler/slib/src/program_link/data.rs) 当前无条件按 native symbol 规范化并构造原生外部需求。[ProgramInputs](../../compiler/linker/src/program.rs) 还要求 runtime object set、native inputs、image 和 Windows 子系统。把下列步骤依次拆开。

1. 读取已选目标依赖的 link-only 记录，得到成员、实体定义、归属、引用关系及初始化约束。Scoop 内部依据已有持久身份关联定义和引用。目标分支把原生规范化 symbol 或 Wasm 的有类型立即数引用解析到同一选择所需的成员边。外部原生库与宿主 import 各自按本目标的外部名称和签名绑定。
2. 复用 [SelectedMembers](../../compiler/linker/src/program/selection.rs) 的稳定 provider 次序和 ODR 选择及[可达性遍历](../../compiler/linker/src/program/selection/reachable.rs)。把 image、原生表别名、注册伴随项、generated-C 与 native 引用的加入移到原生输入构造，把 `check_safepoints` 移到原生选择之后。共享选择只关心保留单位、根、伴随关系及边。
3. Wasm 从入口、可观察初始化和真实导出出发，追踪直接引用、类型、静态数据、闭包入口、表项和间接调用所需的实现。不能把“所有可生成的类型目录”当成可达根。按实际保留的对象类型连到它们需要的类型信息与分派目标，择定同一份 generic 实例和表。缺失定义、冲突 Strong、签名不一致均报告相应 Cone 和定义。
4. 在入选类型图上按强连通分量构建递归组。依赖组在前，组内超类型先于子类型，其他同级次序按持久身份固定。无继承环的相互引用合法。将每个 exact type 的语言身份与 Wasm type index 分开。即使两种声明被引擎视为等价，语言身份仍不同。
5. 先排 imports，再排定义。分别分配函数、global、类型、tag、表、数据段等编号。静态函数表保留零项。为 `ref.func` 所需的函数生成相应的声明或表初始化。线性区从非零地址开始按对齐排布，检查段范围和内存初值。按 §7.2 编码，构造最小启动胶水和导出，输出单个 `.wasm`。原生继续独立处理最终 image、runtime 归档、目标 SDK 与系统链接器。

一个回归例是库 A 定义泛型 `Box<T>` 和非泛型方法，库 B 与应用 C 各自使用 `Box<Row>`。C 调 A 的普通方法应直接保留 A 的定义。B 和 C 生成的同一 ODR 正文只选一次。表项指向同一个被选实现，跨库 throw 通过同一个 tag 被 C 接收。改变归档成员的发现顺序不得改变选择结果和程序行为。

## 8. 格式切换、工具和缓存

按本次实际改变的合同同步切换版本。当前 [manifest](../../compiler/slib/src/manifest.rs) 的 manifest schema 为 8，container schema 为 6。成员种类和目标分支改变时更新 manifest 和对应 section 版本。仅容器本身的封装变化才需要改变 container 版本。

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
