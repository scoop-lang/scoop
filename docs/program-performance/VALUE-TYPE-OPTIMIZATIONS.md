# 值类型优化设计

后续的值版本分析、装箱复用和按需物化见[不可变值快照的编译优化方案](VALUE-SNAPSHOT-PLAN.md)。

2026-12-03，五批优化已实现。Scoop 的实参、返回值和捕获在语言层面都是值快照。同一快照的存储字段或整个值可以直接用于后续计算。字段若保存引用，复用的是该引用，读取对象的可变状态、执行 getter 或原子操作仍遵守各自的求值规则。首先统一聚合值的物理调用约定，再消除调用链上的中间副本。

## 1. 按目标 C ABI 分类聚合参数和结果

改动前，普通 Scoop ABI 先用大小 ≤ 16 B、对齐 ≤ 8 B 筛选无托管引用的聚合，只有通过筛选才调用目标分类器。普通 Scoop 的间接参数统一记作 `Indirect`，codegen 再按目标选择是否加 `byval`。已有的 C ABI 规划会识别最多四个浮点成员的聚合，也明确区分栈上传值和传副本地址。无需捕获 errno 的普通固定签名 C extern 已经走 `DirectC`。这里要消除的是同一个值在 Scoop 入口与原生调用之间因分类不同而发生的拆装。[Scoop 分类](../../compiler/codegen/abi-plan/src/scoop.rs) · [C 分类](../../compiler/codegen/abi-plan/src/c.rs) · [extern 调用选择](../../compiler/lir-lower/src/externs.rs)

对已具体化、非零尺寸且无托管引用的普通聚合，用其最终布局直接进入已有目标分类器，移除 Scoop 外层的统一尺寸和对齐门槛。对于具有相同 C 内存表示的 `@CLayout` struct，包括嵌套和具体化后的泛型，等价物理签名位置上的参数和结果应取得与目标 C 编译器相同的传递方式。普通 struct、tuple 及 tagged enum 也可以就自身布局使用这套算法。它们的字段重排、tag 与共享 payload 仍由 Scoop 布局决定，调用分类不会赋予新的 C FFI 资格。标量、ZST、含托管引用的聚合、interface 及 niche 表示走各自已有的 Scoop 规则。C 边界有显式表示转换时仍执行转换。[布局与标量叶](../../compiler/codegen/abi-plan/src/layout.rs) · [C 值投影](../../compiler/lir-lower/src/function/c_storage.rs)

下表针对 Scoop 当前能表示的普通 C 聚合。HFA 是同质浮点聚合。现有目标分类器要求一至四个同精度浮点叶连续覆盖整个存储，嵌套布局也按实际叶判断。参数和返回值分别分类。[目标目录](../../compiler/target-data/targets.toml) · [聚合分类算法](../../compiler/codegen/abi-plan/src/aggregate.rs)

| 目标 ABI 与使用它的 profile | 按值参数 | 按值返回 |
| --- | --- | --- |
| Darwin AArch64，包括 macOS、iOS 真机与 ARM64 模拟器 | HFA 优先，浮点寄存器够用时每个成员占一个，否则整值入栈。其余至多 16 B 的聚合按整数块传递，更大者传调用者副本地址。栈参数布局遵循 Apple 规则。 | HFA 用浮点寄存器，其他可直接返回的小聚合用整数寄存器。间接结果地址在 `x8`。 |
| AAPCS64，包括 Linux ARM64 GNU／musl、HarmonyOS ARM64 | 同样先判 HFA，再判普通小聚合和大值副本指针。按 AAPCS64 处理寄存器起始位置及栈对齐，保留 Linux ARM64 分类器对 HFA 入参的栈对齐信息。 | HFA 用浮点寄存器，普通小聚合用整数寄存器，间接结果地址在 `x8`。 |
| SysV AMD64，包括 macOS x86_64、Linux x86_64 GNU／musl | 按最多两个 8 B 块分为 INTEGER／SSE。超过 16 B 或含未对齐字段的普通聚合归入 MEMORY。某个小聚合所需的任一类寄存器不够，也将整个参数放入调用栈，为后续参数保留尚未分配的寄存器。LLVM 用 `ptr byval(T)` 表达栈上的按值参数。 | 可直接返回时按结果寄存器类别取值。MEMORY 结果由调用者提供地址，使用 `RDI` 并在 `RAX` 返回该地址。 |
| Win64，包括 MSVC/UCRT、LLVM-MinGW/MSVCRT 及 UCRT | 普通聚合恰为 1、2、4、8 B 时使用同宽整数，按参数位置进寄存器或栈。其余传调用者提供的可写副本地址，副本至少 16 B 对齐。 | 相同尺寸的普通小聚合用 `RAX` 返回，其余用隐藏结果地址，使用 `RCX` 并在 `RAX` 返回该地址。 |

分类要看完整签名，包括隐藏实参、前序整数和浮点参数、寄存器不足的回退。隐藏结果指针在 SysV 占一个通用参数寄存器，在 Win64 占第一个参数位置。ARM64 的 `x8` 独立于普通整数实参。C 标量扩展、调用约定和必要的表示转换照各自的完整签名处理。[Arm AAPCS64](https://github.com/ARM-software/abi-aa/blob/main/aapcs64/aapcs64.rst#parameter-passing) · [Apple ARM64 差异](https://developer.apple.com/documentation/xcode/writing-arm64-code-for-apple-platforms) · [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex) · [Microsoft x64](https://learn.microsoft.com/en-us/cpp/build/x64-calling-convention?view=msvc-170)

LIR 准备阶段提供准确的 size、alignment、字段偏移、叶类型和 scan，由 codegen 的 ABI 规划入口生成完整物理签名。将已有 C 计划的直接分量、栈对齐、`ByValue`／`CallerCopy` 传递方式用于 Scoop 聚合签名，并把所需对齐带到实际存储。debug 与 release 共用公开 ABI。函数定义、声明、直接及间接调用、invoke、分派适配与跨 Cone 消费都读取同一计划。保留 carrier 的来源偏移及有效字节数，窄字段和尾部 padding 按现有规则装入 carrier。实际走 C ABI 的调用继续使用合法的 C 投影及其目标签名，`captureErrno` 的即时捕获、回调入口和 native 线程协调各自执行原有职责。[规划入口](../../compiler/codegen/abi-plan/src/lib.rs) · [C 物理参数表示](../../compiler/lir/src/c_call_plan.rs) · [LLVM 参数属性](https://releases.llvm.org/22.1.0/docs/LangRef.html#parameter-attributes)

## 2. 复用大值的实参槽和返回槽

改动前，LIR lowering 为每个间接实参创建局部槽并写入整值，为每个间接结果另建一槽。嵌套调用可能因此先取得结果，再把它复制到下一次调用。LLVM 已能合并其中一部分。设计让 lowering 在知道最终目的地时直接生成一次写入，并以最终机器码确认实际省掉的搬运。[现有调用 lowering](../../compiler/lir-lower/src/function/call/protocol.rs) · [机器实参组装](../../compiler/codegen/src/function/call/managed/arguments.rs)

### 实参槽

| 签名选定的传法 | 实参的生成方式 |
| --- | --- |
| 直接分量 | 从已求值的字段或寄存器分量组装参数，布局和位表示相同时直接转发。仅在需要完整可寻址值时落栈。 |
| SysV 栈上按值 | 已有来源对齐、布局正确，且直到 ABI 取走参数时仍保存求值时的快照，就可直接用它作为 `byval` 的来源，省去 Scoop 的中间槽。后端负责形成实际的出参栈区。 |
| 调用者副本地址 | 直接在私有参数槽构造值。也可交出已经完成最后一次使用、无外部地址别名的同型临时槽。该槽须覆盖整个调用，符合实际对齐，并能供 callee 独立取址和写入。未知 C 函数有权修改收到的副本。 |

对仍活跃的来源，只有编译器看得到实际 callee，并能证明其只读取值、无地址观察或留存，且其他参数、回调或别名在使用期间都不能改写来源时，才可借用现有栈槽。一般外部调用提供独立副本。`f(x, x)` 的两个可写参数需要独立位置。`f(x, changeX())` 必须在第一个实参的原求值点取得快照，即使第二个实参经已有指针改写了 `x`。首版先做私有目的槽与临时槽的最后一次使用，再在已有使用和别名分析能给出上述证明的直调上扩展。值不可变、`@NoGC` 或 `@GCLeaf` 自身都不足以推出 LLVM `readonly`、`noalias` 或地址不逃逸。

### RVO 与受限 NRVO

使用普通值返回 ABI 的函数，将下列三种形态作为标准编译行为。debug 和 release 都在 lowering 时执行，无需源码注解，也不依赖内联、LTO 或 LLVM 后续消除复制。C++17 规定同一类类型的纯右值直接初始化结果对象。C++ 将具名局部的返回值优化（NRVO）留给实现选择。Scoop 对表中这一类具名 `val` 也给出保证。[C++17 初始化规则](https://timsong-cpp.github.io/cppwp/n4659/dcl.init#17.6.1) · [C++ 具名返回条款](https://eel.is/c++draft/class.copy.elision#1.1)

| 返回形态 | 编译器必须生成的行为 |
| --- | --- |
| 同类型构造（RVO），如 `return T(a(), b())` | 构造实参按原顺序各求值一次。直接返回时从构造产生 ABI 所需的返回分量，间接返回时在函数收到的隐藏结果槽（`sret`）中构造。表达式体函数适用同一规则。 |
| 同类型调用转发，如 `return makeT()` | 两层返回的具体类型和物理表示一致时，直接转发返回分量或把同一 `sret` 地址交给 `makeT`。跨 Cone 只需已知物理签名，即使保留实际调用也省去中间整值副本。 |
| 具名局部返回（受限 NRVO），如 `val r = makeT()` 后 `return r` | 若同类型局部 `val r` 由构造或工厂结果初始化一次，从初始化开始的每条正常返回路径都返回这个 `r`，且其独立地址不可观察，则从初始化起用结果分量或结果槽承载 `r`。中间读取 `r` 的字段、分支或执行可能抛出的校验，都可直接使用这份值。 |

三条规则共用按值返回语义。返回表达式在原位置形成值快照，函数正常完成后才向调用方提交。若 `finally` 以新的返回或异常覆盖待返回动作，以实际离开函数的动作为准。若程序通过 `addressOf(r)` 观察独立存储、通过可写别名修改它，或返回需要装箱或表示转换，lowering 须保留相应的可观察行为。含托管引用的间接结果还须满足下文的精确根与发布条件。[函数返回与清理](../specs/SCOOP-SPEC.md#8-函数) · [可寻址存储](../specs/SCOOP-SPEC.md#137-值副本与可寻址存储)

### 返回槽与连续调用

调用者另行决定提供哪个结果槽。例如 `x = build()` 中，若 `build` 抛出后 catch 还能读到旧 `x`，就把私有槽交给 `build`，正常返回后再赋给 `x`。生产者仍直接在自己的结果位置构造，调用者也能保留异常路径上的旧快照。

| 源码形态 | lowering 决策 |
| --- | --- |
| `val v = build(args)` | `v` 已有私有、尚未发布的最终槽时，将其作为 `sret` 目的地。私有新值的构造也可按原顺序直接写入最终槽。 |
| `consume(build(args), later())` | 在 `build` 的求值点写入 `consume` 所需的私有副本槽或 `byval` 来源槽。保持它跨 `later()` 存活，等后续实参正常完成才调用 `consume`。 |
| `x = update(x)` | 如结果与尚在使用的输入重叠，或别名、回调、catch／finally 还能读取旧 `x`，在临时槽完成结果，正常返回后再提交赋值。 |

目的地必须具有同一 exact 存储表示、足够的对齐和生命期。所有输入在各自的原求值点求值一次。提前写入只允许发生在尚不可观察的存储中。返回表达式之外若还有可能改写结果、读取旧值或抛出的清理代码，同样按正常与异常后继判断。LIR 的间接结果目的地应能明确引用本帧的类型化局部槽或本函数收到的间接返回位置。调用 lowering 和 use/def、活跃性及 codegen 消费实际目的地，避免把传入的 `sret` 当作新建的本帧局部。栈槽的实际选用属于函数正文，公开 ABI 只说明该位置如何传递。

先覆盖 GC-free 值。再将复用扩到已有根协议能描述的含引用私有槽，逐个使用实际 `RefScan` 叶。经过 safepoint 的每个可扫描槽都须含 null 或有效引用，部分初始化时仍需保活已写入的叶。调用期间的整值实参、正常与异常后继及 NativeBorrowed 返回发布都用原有的精确根和 relocation。外层返回槽的拥有帧无法按现有协议覆盖这些叶时，含引用结果继续通过本帧槽发布后转交。托管堆内的字段地址只能在其既有稳定期内使用，栈上的 AS0 指针本身不能保活其中的托管引用。[运行时规范 §3.2、§3.3、§3.7](../specs/SCOOP-RUNTIME-SPEC.md#33-精确根集合) · [调用与根计划](../specs/SCOOP-IMPL-SPEC.md#24-lir)

## 3. 实施顺序

每一批先更新相应规范。第 1 批交付四个目标 ABI 家族的分类和跨产物调用。第 2 批先令 LIR 能指定实参和返回的最终目的地，再实现直接构造、返回转发和受限 NRVO。MIR 按局部定义、用途及正常／异常后继识别具名返回，LIR 按返回 ABI 使用该目的地。随后覆盖连续调用和已有根协议可描述的含引用结果。现有 release MIR 已经做了局部 struct／tuple 拆分、副本更新后的字段复用、部分字段级 GC 根、已知 enum 变体传播和受限的数组字段写回。后续工作集中在这些优化尚未穿过的边界。[已有优化及实测范围](COMPILER-OPTIMIZATION-PLAN.md#mir-按字段传播值)

**第 3 批，跨未内联的直调按字段传参。** 对目标唯一且有可用正文的调用，若值形参只读取若干存储字段且可省去整值搬运，复用已有按字段生成私有入口的做法。调用者在原求值点取得所需字段，保留构造、getter 及其他实参的副作用和异常。公开入口、函数值和动态分派仍可接收完整值。整值外传或取址的调用走原入口。[已有私有入口](../../compiler/mir-lower/src/optimization/field_readers.rs)

**第 4 批，在实际取址的路径上物化快照。** 改动前，任一 `addressOf` 都会要求整个局部保留存储。改为在首次可观察其地址的路径建立该 binding 的独立存储，同一 binding 的后续取址始终取得同一地址。在可能经该地址写入后，从槽重新载入，并按正常与异常后继合流。地址跨回边或别名无法界定时，继续使用覆盖其完整可观察期的局部槽。热路径只读字段时可以一直使用寄存器。[局部用途分析](../../compiler/mir-lower/src/optimization/value_fields/uses.rs)

**第 5 批，让逃逸闭包按字段保存值快照。** 对合法按值捕获的 `val`、参数或值类型 `this`，在函数值创建时保存正文真正读取的存储字段。当前规范还保证嵌套托管引用保活到闭包不可达，因此可以省去未用的无引用部分。未读的托管引用仍须保活，只有已有强引用能保证同一对象的同等生命期时才可合并。调用 getter、读取引用对象的可变状态和原子操作仍在原执行点。需要观察整值、地址或无法消费同一布局的环境使用整值捕获。由具体化正文确定私有环境的投影，使构造、invoke、适配入口、类型描述与扫描布局一致。共享泛型环境的投影与调用者热度及 debug／release 选择无关。[捕获规则](../specs/SCOOP-SPEC.md#813-捕获与局部函数) · [现有环境字段](../../compiler/mir-lower/src/closures/lambdas.rs)

## 4. 规范更新

| 规范 | 本次更新的条款 |
| --- | --- |
| 语言规范 §3.3、§4.4、§4.5、§8.5.3、§13.7 | 明确按值复制和副本更新定义可观察的快照、求值时机及独立可写 place。允许复用物理字段或槽，并用后续实参改写先前来源、方法内对 `this` 取址说明边界。[值传递](../specs/SCOOP-SPEC.md#33-参数传递receiver-与-this) · [可寻址存储](../specs/SCOOP-SPEC.md#137-值副本与可寻址存储) |
| 语言规范 §8、§8.8 | 定义返回表达式只求值一次、结果按值形成快照、仅正常返回才提交。具名局部和直接构造遵循同一返回语义，`finally` 可覆盖待返回动作。具体的 RVO、转发和受限 NRVO 保证引用实现规范 §2.3～§2.5。[函数](../specs/SCOOP-SPEC.md#8-函数) · [跳转表达式](../specs/SCOOP-SPEC.md#88-跳转表达式) |
| 语言规范 §13.5、§13.8、§14.2 | 在 `@CLayout` 与 FFI 段说明布局、C 投影及真实签名的关系。将 §14.2 现有 16 B／8 B 限制替换为按目标及完整签名分类，分别引用间接参数和返回的约定，并与实现规范 §2.4 对 Win64 接口间接返回的规定一致。[C 布局](../specs/SCOOP-SPEC.md#135-clayout) · [Scoop ABI 调用约定](../specs/SCOOP-SPEC.md#142-调用约定) |
| 语言规范 §8.1.3 | 将“完整值直接内联保存”改写为创建时按值形成快照，并允许按投影存储。明确原有嵌套引用保活保证以及外层词法 `var` 不可捕获。[闭包捕获](../specs/SCOOP-SPEC.md#813-捕获与局部函数) |
| 实现规范 §2.3～§2.6、§2.13、§2.19 | 修改聚合分类表、原“每个间接实参新建存储”条款和 call／invoke 目的地。在 §2.3～§2.5 写明 debug／release 均须执行的三种返回规则、具名局部的成立条件及结果槽的 GC 约束。规范 MIR 的字段投影、地址物化与闭包物理字段。canonical 签名保存所需 carrier、间接传法与对齐，更新现有目标 ABI 指纹和受影响的产物编码，重建配套 runtime、sysroot 及依赖 Cone。泛型共享实体的布局和调用计划由各消费方一致解释。[LIR 与 codegen](../specs/SCOOP-IMPL-SPEC.md#24-lir) · [产物与指纹](../specs/SCOOP-IMPL-SPEC.md#26-slib-格式与指纹) · [物理定义选择](../specs/SCOOP-IMPL-SPEC.md#219-优化与物理定义选择) |
| 运行时规范 §2.3、§2.6、§3.2、§3.3 | 对应说明可观察的 receiver 副本、闭包投影字段的精确扫描，以及复用调用槽时哪一帧负责发布、恢复实际引用叶。本设计使用已有移动 GC、线程握手和写屏障协议。[值类型](../specs/SCOOP-RUNTIME-SPEC.md#23-值类型与装箱) · [闭包](../specs/SCOOP-RUNTIME-SPEC.md#26-closure-与函数类型) · [精确根](../specs/SCOOP-RUNTIME-SPEC.md#33-精确根集合) |

## 5. 验证与采纳

1. **用独立的目标 C 编译器验证 ABI。** 对每个 ABI 家族比较 C 与 Scoop 的参数、返回、LLVM 属性及目标机器码。用独立编译的 C 函数改变字段后返回，并通过既有 C 回调入口做反向互调。比较嵌套 HFA、同尺寸的混合字段、带 padding 与 packed 未对齐字段、16 B 对齐、小整数与浮点特殊位型。用前置参数耗尽整数或浮点寄存器，并单列隐藏 `sret` 与后续参数的组合。分别检查 DirectC 对真实 C 符号的调用与需要 `captureErrno` 的路径。[已有实机互调](../../tests/fixtures/compiler-correctness/direct-c/linux-aapcs64) · [跨产物 C 调用](../../tests/fixtures/compiler-correctness/direct-c/artifacts)

2. **用真实库和同形自定义值做对照。** 图形库的 `Rect` 是 32 B、四个 `Double`，覆盖 ARM64 的 HFA。沿 `CanvasGeometry.toWindow` 到 C 的实际调用检查参数和返回。48 B、六个 `Double` 的 `Transform` 覆盖更大的普通聚合，在构造、组合和返回链上检查槽转发。为两种形状各用不同声明的用户类型重复验证，另用同为 32 B 的非 HFA 覆盖不同分类。这些名称只出现在验收用例。已用 Clang 22.1.8 交叉编译等形 C 声明，确认上述 ARM64 签名、SysV 的栈上 `byval` 和 Win64 的副本指针。Scoop 端的实测结果见第 6 节。[图形值定义](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/src/geometry/values.scoop) · [实际 C 边界](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/src/native/geometry.scoop)

3. **验证快照、异常与 GC。** 在正常结果、后续实参抛出、callee 抛出和 finally 观察旧值四种路径核对求值顺序。让具名返回在 `finally` 中遇到三种情况，分别为经先前取得的指针改写局部后正常退出、改为返回另一值、改为抛出。核对调用者分别收到原快照、替代值、异常，第三种路径上的赋值目标仍是旧值。令 C 修改按值收到的形参，检查两个同时传入的逻辑副本各自独立。覆盖同一 binding 重复取址和可写 FFI 后的读取。含引用用例在后续实参、调用和正常／异常后继触发定向 moving／minor GC，对照机器根表并实际读取搬迁后的字段。对压缩的闭包核对环境大小和扫描偏移，覆盖重复调用、可变引用对象及仅用于保活的嵌套引用。[求值顺序专测](../../tests/fixtures/compiler-correctness/evaluation-order/aggregate-calls) · [字段根专测](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots)

4. **验证三种标准返回规则。** 分别用寄存器返回的小值和 `sret` 返回的 GC-free 大值。provider 独立编译工厂，直接构造带求值计数的字段。consumer 分别直接返回工厂结果、先绑定局部 `val r` 再返回，以及读取 `r` 的一个字段作校验后再返回。交叉组合 debug／release，保留工厂调用。检查各字段只求值一次，LIR 中没有只为返回而建立的整值中转槽。最终机器码中，大值的各版本都把同一结果地址交给工厂，中间整值复制为零。小值按目标返回分量传递，调用校验函数产生的寄存器 spill 单列。[跨 Cone 专测](../../tests/fixtures/compiler-correctness/small-values/artifacts)

5. **验证其他优化的机器效果。** 在保留间接入口和共享泛型的用例中，核对私有入口只接收所需字段，未取址的热路径消除整值落栈。统计整值 load/store、展开的块复制、栈帧和实参搬运字节，单列 ABI 要求的出参栈复制和寄存器 spill。若基线 LLVM 已生成同样的机器码，记录为已有优化。[按字段调用专测](../../tests/fixtures/compiler-correctness/optimization/calls/field-readers)

6. **比较原生性能。** 每批以其上一步为基线，相同工具链、输入、release 配置和结果校验，预热后交错运行，记录中位数、离散程度及最终 text 大小。分别测试实参／结果转发链、只读少数字段的保留调用、冷分支取址和逃逸闭包，区分 ABI 对齐与后续优化的增量。本机 AArch64 完成本机正确性和原生对照，并可检查其他目标的静态 IR／汇编。x86_64 的性能数据取自 nuc12 的原生 Linux，分别标明 GNU／musl。其他目标记录实际完成的交叉静态检查或原生互调，模拟执行数据不计入原生收益。[小值基准](../../tests/benchmarks/small-values/README.md) · [FFI 基准](../../tests/benchmarks/ffi/README.md)

## 6. 实现与验证记录

普通固定签名 C extern 和 C 函数指针原本已能直接调用真实 C 入口。本次让等价的 Scoop 聚合签名使用同一套目标分类，并把已求值的参数槽和结果目的地传给该入口。`captureErrno` 桥可从对齐、同型且稳定的既有槽读取参数。生成的 C 代码在调用前清零 errno，在调用后立即保存它。静态 `@NoGC` 回调仍由 trampoline 保存和恢复浮点环境，通过地址转发参数与结果。有托管上下文的回调还要执行线程进入、GC 和闭包调用协议。进一步省掉静态回调的存储适配，须核对整条物理签名及表示转换，并保留浮点环境边界。[C 调用 lowering](../../compiler/lir-lower/src/function/call/native_c.rs) · [errno 桥](../../compiler/codegen/src/c_bridge/outbound.rs) · [回调入口](../../compiler/codegen/src/c_bridge.rs)

- Apple M4 Pro 原生的 debug／release 跨 Cone 互调覆盖独立 C 修改两个按值副本、C 回调 Scoop 并返回嵌套四 `Double` 聚合、返回聚合时获取 errno。实际图形库用例通过了变换和裁剪后的精确像素与矩形坐标断言。[跨 Cone 互调](../../tests/fixtures/compiler-correctness/direct-c/artifacts) · [图形库测试](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/tests/drawing.scoop)
- 在 AArch64 的 release 目标对象中，`CanvasGeometry.toWindow(Rect)` 调用真实的 `scoop_graphics_geometry_rect_map`。矩形通过 d0–d3 传递与返回。该 Scoop 函数从 288 B 减到 280 B，固定栈帧从 272 B 减到 160 B，直接以 sp 为基址的装载或存储指令由 30 条减到 18 条。`Transform.then` 从 368 B 减到 292 B。同形用户类型也经过相同分类。[图形原生边界](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/src/native/geometry.scoop) · [用户类型基准](../../tests/benchmarks/value-snapshots/provider/src/values.scoop)
- 小值返回按分量转发。48 B 工厂的直接返回和带字段检查的具名返回共用调用者传入的结果地址。对同一 48 B 值连续调用两个未知入口时，允许 callee 写入的目标仅在最后一次调用交出原槽，SysV 可两次复用同一个稳定的 byval 源。测试还覆盖 finally 改写、替代返回和抛出、同一 binding 的可写别名、冷路径及回边。[结果与实参槽](../../tests/fixtures/compiler-correctness/small-values/artifacts) · [地址观察](../../tests/fixtures/compiler-correctness/optimization/lowering/value-address)
- 逃逸闭包的一个用例从 72 B 减到 48 B，保留偏移 24、32 的两个托管引用，另一个泛型用例从 56 B 减到 32 B，保留偏移 24 的引用。debug／release 均在 moving／minor GC 后调用闭包，并核对 getter 的求值次数、原子字段的当前值和对象身份。[闭包布局与行为](../../tests/fixtures/compiler-correctness/optimization/lowering/value-snapshots)
- Clang 22.1.8 对 Darwin ARM64、AAPCS64、SysV AMD64 和 Win64 四个家族生成了独立的 LLVM IR 和汇编。检查 32 B HFA／同尺寸混合字段、48 B 聚合、padding、packed、16 B 对齐，以及寄存器耗尽和隐藏结果参数。Scoop 的 ABI 单测直接断言分量、按值栈传递、私有副本对齐和整条签名的寄存器分配。Win64 后端还检查 statepoint 重写前后的 `sret`、16 B 对齐的实际副本，并发射三种 Windows profile 的对象。[Win64 后端测试](../../compiler/codegen/src/tests/scoop_abi/windows.rs) · [目标分类测试](../../compiler/codegen/abi-plan/src/aggregate/tests.rs) · [完整签名测试](../../compiler/codegen/abi-plan/src/tests.rs)

nuc12 的 Core i7-12700H 在 x86_64 Linux 上分别运行 GNU 动态链接和 musl 静态链接的程序。每个环境共通过 14 项定向测试、19 个变体和 104 次子进程调用，含双向 C 聚合互调、errno 回调、最后一次实参槽转发、字段投影和搬迁后的读取。[互调](../../tests/fixtures/compiler-correctness/direct-c/artifacts) · [GC 字段根](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots)

导入成员和值类型的四个跨产物用例也改用独立 C 调用方。测试将函数声明绑定到实际发布的 Scoop 符号，由目标 C 编译器决定 24 B 三字段结构体的调用方式。此前测试手写 LLVM 调用，把 SysV 的 `byval` 属性也用于了 AArch64。[导入成员的原生调用方](../../tests/fixtures/language/imported-members/runtime.c) · [导入结构体的原生调用方](../../tests/fixtures/language/imported-struct-values/runtime.c)

最终 Rust workspace 通过 6,551 项测试，另有 3 项标为忽略。fixture runner 自身的 86 项测试中，82 项通过、4 项按平台跳过。本机完整 fixture 发现 4,382 项，适用于 macOS 的 4,350 项全部通过，另外 32 项有目标平台限制。首次全跑后，对 33 个失败项用配套的 15.0 原生库、开发 sysroot 与修正后的测试重新验证。最终覆盖 4,615 个变体、13,754 次子进程调用和 39 个 golden 检查。复核内容包括原生调用方、异常路径共享快照的实际根、现有常量折叠和循环入口 poll，以及发行部署版本。[测试入口](../../tests/fixture_runner/README.md)

独立 provider／consumer 基准使用同一份源码、release 目标代码与独立编译的 C 静态库。`compare.py build` 接受对应版本的工具目录、sysroot、目标、C 编译器和工作目录。`compare.py measure --before … --after … --case … --runs 11` 先各预热一次，再交错执行两份程序并校验每次输出。每批与直接前一批对照，远端固定同一颗逻辑 CPU。基线为 `021d30a76`，五批依次为 `9689eaec0`、`b0420086b`、`47fabbfbb`、`cf3dd58a3`、`4be102491`。补充最后一次使用分析后，三种环境中面向各自目标的最终基准可执行文件均与第五批逐字节相同。六字段转发用例在每次迭代中调用独立 C 对象里的 `advance_six`，按值传入并返回 48 B。早期纯算术版本的调用已被 LLVM 内联成标量循环，因此采用保留 C 调用的版本测量转发。固定迭代数为 80,000,002，闭包用例为 10,000,000 次创建并轮换保留 64 个实例。[复现脚本与工作负载](../../tests/benchmarks/value-snapshots/compare.py)

下表列出端到端耗时中位数与四分位距（括号内），单位为毫秒。耗时变化按未取整的中位数计算，负值表示更快。text 列为最终可执行文件代码段的字节数。

| 平台 | 单独变更与工作负载 | 变更前 ms（IQR） | 变更后 ms（IQR） | 耗时变化 | text B（前 → 后） |
| --- | --- | ---: | ---: | ---: | ---: |
| M4 Pro | 聚合 ABI，四 Double 往返 C | 530.25（4.26） | 111.48（7.45） | -79.0% | 184,584 → 184,500 |
| M4 Pro | 实参／结果槽，六 Double 往返 C | 797.78（5.79） | 665.51（7.06） | -16.6% | 184,500 → 184,468 |
| M4 Pro | 字段入口，递归读取两个字段 | 303.27（1.93） | 367.36（4.68） | +21.1% | 184,468 → 184,388 |
| M4 Pro | 冷路径取址，每 4096 次一次 | 56.64（0.36） | 56.76（0.37） | +0.2% | 184,388 → 184,388 |
| M4 Pro | 逃逸闭包，轮换保存 | 63.12（1.06） | 49.59（0.82） | -21.4% | 184,388 → 184,372 |
| nuc12 GNU | 聚合 ABI，四 Double 往返 C | 1256.52（30.07） | 1256.54（5.06） | ≈0.0% | 265,409 → 265,409 |
| nuc12 GNU | 实参／结果槽，六 Double 往返 C | 1306.69（10.15） | 1185.14（4.06） | -9.3% | 265,409 → 265,377 |
| nuc12 GNU | 字段入口，递归读取两个字段 | 1397.22（18.70） | 220.59（1.87） | -84.2% | 265,377 → 265,201 |
| nuc12 GNU | 冷路径取址，每 4096 次一次 | 70.45（3.00） | 70.49（0.03） | +0.1% | 265,201 → 265,201 |
| nuc12 GNU | 逃逸闭包，轮换保存 | 97.49（1.81） | 86.13（0.28） | -11.6% | 265,201 → 265,201 |
| nuc12 musl | 聚合 ABI，四 Double 往返 C | 1264.10（4.65） | 1256.54（34.48） | -0.6% | 333,614 → 333,614 |
| nuc12 musl | 实参／结果槽，六 Double 往返 C | 1275.04（33.58） | 1101.83（19.30） | -13.6% | 333,614 → 333,550 |
| nuc12 musl | 字段入口，递归读取两个字段 | 1398.15（17.57） | 210.73（1.01） | -84.9% | 333,550 → 333,422 |
| nuc12 musl | 冷路径取址，每 4096 次一次 | 70.53（7.00） | 70.55（7.18） | ≈0.0% | 333,422 → 333,422 |
| nuc12 musl | 逃逸闭包，轮换保存 | 99.23（18.37） | 86.91（1.98） | -12.4% | 333,422 → 333,422 |

M4 的四 Double 往返 C 用时下降 79.0%。SysV 将同样的 32 B 普通结构体放在栈上，GNU 和 musl 在各自 ABI 变更前后的完整二进制均逐字节相同。六 Double 用例在 M4、GNU、musl 上分别下降 16.6%、9.3%、13.6%。在 M4 的 C 调用处，转发结果地址后，栈帧从 128 B 减到 64 B，省去返回后的 48 B 复制。GNU 和 musl 的对象均保留对 `advance_six` 的调用，并把收到的隐藏结果地址传给它。

两字段递归调用在 nuc12 GNU、musl 上分别下降 84.2%、84.9%，在 M4 上增加 21.1%。M4 调用者的循环体省去每次 48 B 的整值写入，直接传递两个浮点寄存器，栈帧从 144 B 减到 64 B。递归入口仍需保存和恢复寄存器。

三个环境的冷取址用例在各自变更前后的完整二进制均逐字节相同，计时差异归为运行波动。逃逸闭包在 M4、GNU、musl 上的中位耗时分别下降 21.4%、11.6%、12.4%，其中 musl 基线的四分位距为 18.37 ms。

## 7. foreignCallback 的宿主线程寿命

原生回调进入 Scoop 时，每次调用都会创建独立的 TaskContext。先前的实现还会在回调返回时丢弃线程当前的 TLAB 和预留块。现在同一登记上的后续调用可以继续使用剩余空间。每次调用仍单独执行 GC 握手、恢复 Context、处理异常并归还 token 的活动租约。触发 minor 或 full GC 时，收集器在停稳期间统一退役各线程的分配区。[运行时规范 3.1、3.5、4.3](../specs/SCOOP-RUNTIME-SPEC.md)

宿主通过现有的 `scoop_rt_attach_foreign_thread()` 持有线程登记。iOS 的 UIKit 主循环和 HarmonyOS 的 libuv owner 在交付窗口事件、异步 I/O、帧通知及无障碍动作时复用这项登记。未预先登记的外部线程仍由 trampoline 临时挂接，直到本次回调的 token 收尾结束。POSIX 的显式 detach 和线程退出共用同一条退役路径。pthread key 保存实际登记，在 Darwin 的 C TLS 已被清理时，runtime 仍能处理宿主析构函数交付的最后一次回调。[宿主挂接入口](../../runtime/src/thread/foreign.c) · [移动窗口规范](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-WINDOW-SPEC.md)

在 M4 Pro 上将 nursery 上限设为 1 MiB，让每个工作线程完成两个分配对象的回调后保持空闲。1、8、16、32 个空闲线程对应的 nursery 占用分别为 128 KiB、1 MiB、1 MiB、1 MiB。一次 minor GC 后四组均降至 0，随后线程能继续分配并正常退出。仓库回归还覆盖显式 detach 后重新挂接、`pthread_exit`、析构重入和 shutdown 时的登记及累计分配数。[线程寿命回归](../../runtime/tests/foreign_attachment_lifetime_test.c)

iOS 17 模拟器运行了 UIKit 窗口与输入法、Metal Surface、主队列 asyncio，以及 Swift / Objective-C 宿主的 moving-GC 回调。HarmonyOS Native SDK 26.0.1.120 构建了窗口 / Surface 和 asyncio 两个 ARM64 release HAP，本轮的鸿蒙验证止于打包。macOS、iOS 模拟器及 nuc12 上的 glibc、musl 均运行了线程寿命回归。[iOS 宿主用例](../../tests/ios-native-app/README.md) · [鸿蒙窗口用例](../../tests/hmos-native-app/window/README.md) · [鸿蒙 asyncio 用例](../../tests/hmos-native-app/asyncio/README.md)

2026-12-04 使用 release 构建，与 `ced0bbbf0` 的 runtime 对照。同一 C 循环调用可复用的 `foreignCallback`，每个进程预热 512 次、计时 100,000 次并校验返回值。新旧版本交错运行九轮。下表为单次回调耗时中位数（ns，基线 → 本次），nuc12 的两个 libc 均固定在同一逻辑 CPU 原生执行。标量签名为 `(context, Long, Int) -> Int`，聚合签名按值传入并返回含四个 Double 的 struct。

| 平台 | 主线程，标量 | 主线程，四 Double | 预挂接工作线程，标量 | 按次挂接工作线程，标量 |
| --- | ---: | ---: | ---: | ---: |
| M4 Pro / macOS arm64 | 213.6 → 54.4 | 216.5 → 54.2 | 214.8 → 55.6 | 274.6 → 271.5 |
| nuc12 / Linux x86_64 glibc | 455.4 → 202.8 | 468.6 → 215.1 | 502.4 → 236.6 | 777.4 → 778.2 |
| nuc12 / Linux x86_64 musl | 499.4 → 181.5 | 513.3 → 195.9 | 501.2 → 181.7 | 694.8 → 698.0 |

单独开启 GC 统计后，三个环境每组的累计分配量均为 3,216,512 B。主线程的 minor GC 从 12,563 次降到 3 次，预挂接工作线程从 12,564 次降到 3 次。按次挂接的工作线程前后均为 12,564 次，该路径的耗时中位数变化在 1.2% 以内。
