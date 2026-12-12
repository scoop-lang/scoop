# Scoop 内部编译错误的预防设计

2026-12-13 · 已实施。初始分析基于 [`2eb31ba6b`](https://github.com/scoop-lang/scoop/tree/2eb31ba6b4002a2774bbb46eb50e44803466c8fd)。第 1 到 7 节保留设计时的故障描述与取舍，涉及旧实现的源码链接指向该基线。编号接入前的问题见[结构性复核](ICE-ANALYSIS.md)。

## 实施结果

- [数值调用绑定](../../compiler/hir-lower/src/globals/consts/numeric_calls.rs)按声明映射实参，常量和普通静态初始化复用计算逻辑。[默认值准备](../../compiler/hir-lower/src/defaults/preparation.rs)保存成功模板或失败原因。第 1 节六项用例现按表中编号与位置验收。
- [MIR](../../compiler/mir/src/source_callable_materializations.rs)复用 `StrongCallableDefinitionOwner`，按三种归属构造签名和成员。[LIR 根来源](../../compiler/lir/src/calls/roots.rs)从函数读取存储类型。[缓存](../../compiler/scoop/src/cache/store.rs)只在独占锁上提供发布。[HIR 失败](../../compiler/hir-lower/src/current_lowering.rs)保留首条错误和展示顺序。[查询](../../compiler/lsp/src/cli/query.rs)按请求形态准备文档。
- [工具调用](../../compiler/driver/src/generated_c.rs)、[协议](../../compiler/protocol/src/framing.rs)、[布局](../../compiler/driver/src/request/preflight/production/layout/errors.rs)和[链接闭包](../../compiler/driver/src/artifact_production/layout/error.rs)按具体失败原因区分外部错误与内部错误。[语言服务](../../compiler/lsp/src/diagnostics.rs)在 `data.code` 中保留上游编号。
- [求解器](../../compiler/hir-lower/src/call_resolution/constraints.rs)取消独立的环境下标，直接返回本声明的 owner 和 callable 两组实参。条件与捕获变量只参与本次求解。失败中的变量和 term 仍被重载及导入泛型诊断使用，因此保留跨会话检查，未采用第 5.1 节的作用域生命周期方案。[ABI 计划](../../compiler/lir/src/abi/planning.rs)由请求逐项构造，目标分类仍在 codegen。
- LLVM 最终站点、真实对象、独立输入的引用归属等仍须检查。用例覆盖具体失败条件，保留有其他用途的 ICE 编号。

[诊断目录](RULES.md#ice0301)和[代码注册表](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/source/src/diagnostic/code.rs#L477)有 13 类 ICE。一个编号覆盖多个失败条件。即使某个条件已无法构造，同一编号下的其他检查仍可能有用。保留现有编号，按具体失败条件验收。

## 1. 可复现的问题与目标输出

在 `ea0d2d232` 上使用 macOS ARM64 的 release 构建，常量与默认参数的 18 个负例均匹配当时的预期，其中下表六项明确期待 `ICE0501`。下表给出替换后的**完整主错误集合**，每例各一条，编译失败且不发布产物。

| 现有用例 | 触发条件 | 目标主诊断与位置 |
| --- | --- | --- |
| [const-conversion-argument](../../tests/fixtures/language/core-operations/const-conversion-argument/diagnostics.json) | `3L.toInt(1)` 多传实参 | `E0701`，调用表达式，说明期望 0 个、实际 1 个 |
| [const-wrong-argument](../../tests/fixtures/language/core-operations/const-wrong-argument/diagnostics.json) | `7.compareTo(rhs = 3)` | `E0702`，实参名 `rhs` |
| [const-edited-parameter-old-name](../../tests/fixtures/language/core-operations/const-edited-parameter-old-name/diagnostics.json) | 导入的 core 已将 `count` 改为 `distance` | `E0702`，旧实参名 `count` |
| [const-unknown-method](../../tests/fixtures/language/core-operations/const-unknown-method/diagnostics.json) | `3.shiftBits(distance = 2L)` 没有对应数值 intrinsic | `E1518`，方法名 `shiftBits` |
| [invalid-forward](../../tests/fixtures/language/default-preparation/invalid-forward/diagnostics.json) | `first` 的默认值省略了 `invalid` 的错误参数 | `E0501`，定义处的 `"wrong"`，消除重复错误和调用点 ICE |
| [mutual-cycle](../../tests/fixtures/language/default-preparation/mutual-cycle/diagnostics.json) | `first` 和 `second` 的默认值互相展开 | `E0722`，`second` 默认值内的 `first()`，保留现有环诊断 |

影响还包括编辑器。[语义诊断入口](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/analysis/src/semantic/diagnostics.rs#L64)遇到内部错误会提前返回。实测把 `3L.toInt(1)` 与独立的 `1 / 0` 常量放入同一文件，调换顺序后两次查询的诊断列表都为空。改为 `3L.toInt()` 后能看到除零错误。修复后前者应同时显示 `E0701` 和 `E1519`。

同一份包含 `invalid-forward` 函数的内存文档，在 10 次独立 LSP 查询中有 7 次返回 `E0501`，3 次只返回内部错误消息。这个观察用来设计不同访问顺序的确定性测试，次数不作为验收阈值。

## 2. 常量调用先绑定，再计算

适用[语言规范 8.5](../specs/SCOOP-SPEC.md#L1101)、[8.6](../specs/SCOOP-SPEC.md#L1164) 和 [9.1.2](../specs/SCOOP-SPEC.md#L1298)。改动限于 HIR lowering。数值常量仍只接受精确匹配 core 声明的操作，不增加可在编译期执行的函数种类。

### 2.1 入口与失败归属

[整数方法](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/consts/integer_calls/method.rs#L121)、[中缀调用](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/consts/integer_calls/infix.rs#L66)和[浮点调用](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/consts/floating_calls.rs#L75)目前都能在处理原始 AST 时发出内部错误。将它们共用的调用形态检查放在取得声明之后、执行数值运算之前。

1. 保留现有字面量候选、期望类型与 receiver 推断。候选试探只在自己的上下文产生结果，选中后才提交观察记录。不能先把字面量固定成 `Int`。
2. 从现有 typed intrinsic 登记取得 callable、运算种类、声明形参名及 infix 属性。当前 core 与导入 core 使用同一条绑定路径。完整环境中找不到允许的常量操作、调用形式不允许或同名普通函数不具备常量资格时，报告 `E1518`。已确定的 core 声明错误、依赖解码失败和内部登记矛盾各自保留原因。
3. 对已知声明复用 [CandidateArgumentMap 的映射规则](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/arguments/mapping.rs#L65)和 [ArgumentShapeFailure](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/arguments.rs#L110)。按实际声明映射数量、名称、spread 和尾随 lambda。现有失败枚举没有实参位置，在[遍历实参](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/arguments/supplied.rs#L55)时将原因与 `SourceInputId` 一起返回，整组失败单列。未知名称指向名字，非法 spread 指向 `*`，整组数量错误指向调用。常量专用入口直接报告该规则。保留普通重载入口现有的候选聚合规则。
4. 按已选签名和原求值顺序取得常量操作数。移位量为 `Long`，普通二元操作按对应签名检查。类型不符在操作数上报 `E0501`，嵌套表达式失败时沿用它自身的错误。成功后才计算数值并记录一次对应调用。

### 2.2 求值器能接收的输入

绑定产生短期的、模块私有的运算值。下表中的接收者已计入操作数。每个具体运算只属于一个分支，运算种类决定元数，由构造分支带入所需值。

| 运算 | 必须携带的数据 | 无法再传入的状态 |
| --- | --- | --- |
| 整数或浮点一元运算 | 对应一元操作和同类数值 | 额外的右操作数 |
| 整数或浮点二元运算 | 对应二元操作、左值和右值 | 缺少右值，或把浮点值交给整数运算 |
| 整数除法、取余 | `IntegerDivRem` 和两个整数值 | 缺少除数。除数为零仍是求值时的 `E1519` |
| 数值转换 | 已确定的转换方向和一个对应源值 | 向转换函数提供第二个值 |

在绑定处穷尽匹配操作种类，直接调用固定参数个数的计算函数。将[整数计算](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/consts/integer_values.rs#L32)混用的一元、二元操作拆开，两个分支不能继续接收相同的完整操作枚举。浮点直接复用[已有的一元和二元函数](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/consts/floating_values.rs#L33)。求值入口不接受 AST 实参切片或可选右值。数值位宽与目标类型的动态关系保留在首次绑定处，不为每个位宽另建类型层次。

[普通静态初始化探测](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/globals/static_initializers/floating.rs)也使用数值计算函数。它和强制常量上下文共享成功的计算逻辑。探测无法折叠时仍交给原有普通表达式检查，不提前发出常量专用诊断。保留[现有编辑态观察测试](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/editing/tests/static_calls.rs)覆盖的调用次数和来源。

## 3. 默认参数把失败原因传给使用者

[当前实现](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/preparation/resolve.rs#L22)以本次调用前后诊断条数是否增加来解释 `None`。已失败的参数再次被访问时，缓存只返回 `None`，于是正常的失败复用也可能触发 `ICE0501`。反过来，恰好增加了无关诊断也不能说明这次失败有原因。

### 3.1 分开回答「能否省略」和「用什么展开」

[调用形态](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/calling.rs)由签名、继承关系和导入接口决定。重载选择只需要知道形参是必需、有默认值，还是省略时构造空数组的 vararg。默认值类型错误不能使形参变成必需参数，也不能让另一个重载胜出。无效构造器签名在声明阶段保留其失败原因，不能把残留的参数列表当成完整接口送入默认值查找。

按 [SourceDefaultKey](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir/src/source_interfaces/default_keys.rs#L14) 的声明所有者和形参位置，在 [DefaultPreparation](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/preparation.rs#L45) 内合并准备状态与 `Lowerer.default_templates`。每个有默认来源的参数只有一个状态。

| 状态 | 请求时的行为 | 允许的后继 |
| --- | --- | --- |
| 待处理 | 已登记声明且确定有默认来源时，首次访问开始准备 | 准备中 |
| 准备中 | 当前展开栈再次访问同一个键，返回带 `E0722` 的环错误 | 由原先进入的栈帧结束准备 |
| 成功，持有 `DefaultExprTemplateRef` | 直接借用对应的本地或导出模板 | 本次分析内不变 |
| 失败，持有原始错误 | 返回同一原因，终止依赖它的展开 | 本次分析内不变 |

待处理可以用已登记参数在结果表中尚无条目表示。缺失声明、越界位置、必需形参和空数组省略均没有该含义。已导入的完整模板直接使用。继承来源仍按[原继承规则](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/inherited.rs)选择和替换类型，多来源冲突保留 `E0721`。

`prepare_default` 和 `resolve_default_argument` 返回显式的成功或失败结果。将解析移到实参填充处，[instantiate_default](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/instantiate/mod.rs#L50) 只接收成功模板。[导出接口](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/preparation/interfaces.rs)、core 合同和 GC 效果分析从同一张表读取成功值。导出接口需要的任一模板失败就停止生成该接口，禁止把失败按无默认值导出。准备状态和错误不写入 HIR 产物。

### 3.2 原始错误的产生与提交

在默认表达式的准备范围内，直接出错时保留出错参数的键和非空错误集合，沿用[现有诊断来源类型](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/source/src/diagnostic.rs#L46)记录文件、位置和附属信息。依赖失败时共享原始错误，多个独立原因都保留。已有表达式接口返回 `Option` 的位置，由本次准备的诊断接收处记录直接错误，嵌套默认展开失败时显式传入依赖原因。退出时恢复外层上下文。取消单独返回。完整源码中没有产出模板、没有错误来源也没有取消，仍是内部缺陷，不能构造普通失败。

以 `invalid-forward` 为例，先准备 `invalid` 时在 `"wrong"` 记录 `E0501`。`first` 再请求它时，两个失败结果指向同一处定义。先访问 `first` 时，递归准备 `invalid` 得到相同结果。调用者无需重新发出诊断，两个顺序都只在定义处报告一次。

- **候选试探**沿用[现有的上下文副本](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/expr.rs#L212)。选中成功分支时连同模板和观察结果一起提交。淘汰分支不提交普通诊断或展开依赖，真正的内部错误仍沿用现有传播路径。
- **选中的失败路径**通过 [commit_layer_diagnostics](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/expr.rs#L265) 传回原始错误。只对父上下文已登记的同一参数复用失败原因。副本内新建的局部声明只传回已绑定源码的诊断，不能把副本里的实体或模板 ID 写回父表。同一原始错误重复提交时，按原定义、规则、位置、消息和附属信息合并，保留不同错误。
- **编辑器查询**沿用[取消时丢弃副本](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/editing/bodies.rs#L143)的规则。默认值失败仍可有[已完成的调用观察](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/editing/bodies/prepared.rs#L55)。若只从试探副本取回诊断，不能据此把尚未在父上下文分析的定义标为已完成。该定义首次被独立查询时照常收集观察，原始错误只报告一次。未完成语法保留不可用结果，取消后可重试。新源码快照重新准备。

### 3.3 环的定位

按[语言规范 8.5.1](../specs/SCOOP-SPEC.md#L1114)，所有声明的默认值都要检查，即使无人调用。一次选定调用只对实际省略且使用默认值的形参建立展开依赖。显式传值、传空数组和普通函数体递归都不会形成这条边。

展开栈在每条依赖上记下目标键和调用点的文件及跨度。再次遇到活动键时，取从该键到当前回边构成的环，排除进入环之前的路径。只在环内实际省略参数的调用边中，按目标声明的登记顺序和形参位置选定第一条，报告这条边的调用点。沿继承关系查找来源时没有新调用，不把 override 的形参位置当成调用点。登记顺序在登记时保留，局部声明按源码顺序处理，不能使用 [HashMap 枚举顺序](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/defaults/preparation/editing.rs#L5) 或查询先后。跨文件时使用保存的调用点文件。

这样从 `first` 或 `second` 开始都会在 `second` 内的 `first()` 报一次 `E0722`。栈帧退出时复用这次失败。无需预先分析所有候选的函数体，也无需再建一份全局依赖图。

## 4. 可以直接排除的内部矛盾

以下各项来自代码检查，未发现对应的用户源码复现。每项可以独立交付。只在实际产生矛盾的接口上收紧输入。

### 4.1 MIR 的 callable 和 ODR 归属 · `ICE0701`

[MIR 构造函数](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/mir/src/source_callable_materializations.rs#L34)同时接收 materialization 和独立的 `Option<OdrGroupId>`。[调用方](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/mir-lower/src/source_callables.rs#L88)先[按上下文求 group](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/mir-lower/src/lib.rs#L349)，再由构造函数重新分支检查，最后以 `expect` 收尾。改成以下三个构造入口，隐藏可自由组合的入口。

| 入口 | 要求的身份数据 | 由入口派生的结果 |
| --- | --- | --- |
| 无替换 | 仅函数、构造器、访问器或生成 callable 的 ID | 强定义的签名主体，不接收 group |
| 泛型应用 | 模板、`PersistentCallableApplicationId` 和对应的 `OdrGroupId` | 普通模板以应用作区分，生成模板沿用生成 callable 的区分规则 |
| 初始化应用 | 生成 callable 的 ID、`PersistentInitializationUnitId` 和对应的 `OdrGroupId` | 以生成 callable 作区分的 ODR 成员和签名主体 |

在 HIR → MIR 的唯一转换处分解上下文，从同一条应用或初始化记录取出身份与 group。入口内部同时构造上下文、成员和签名主体。这样消除多带或漏带 group、初始化配普通模板的组合。两个类型合法的 ID 仍可能引用不相干的实体，保留首次解析引用的错误和实际编码、哈希失败。派生 equality 继续走 exact owner 路径，保留 `Unit` 特例。持久身份算法和编码不变。

### 4.2 普通 statepoint 的来源类型 · `ICE1101`

[StatepointLiveValue](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir/src/calls/roots.rs#L30) 同时保存来源和一份可独立填写的类型。[LIR lowering](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir-lower/src/safepoints/roots.rs#L102) 复制类型，[codegen](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/function/roots.rs#L99) 又读回来源并比较。删除副本，只保留 `source`、非空有序的 `leaves` 和 `restore`。

在 LIR 的函数数据上提供一处按来源借用类型的访问方法。参数取签名的逻辑存储类型，局部变量和临时值取各自定义的类型。生成叶偏移与发射 LLVM 值都通过此方法读取。根计划在最后一次影响来源、类型或活跃性的变换之后建立。后续变换若改变这些输入，必须重建受影响的计划。继续检查来源有效性、来源唯一性、叶偏移边界、真实存储和搬迁结果。

**机器发射仍可能改变站点集合。** 沿用[优化后的根处理](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/statepoint/finalization.rs#L5)与[实际发射回调](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/emission/callable_object.rs#L44)。按 owner 和 `SafepointId` 将实际站点与对象中的 LLVM v3 stackmap 一一核对，包括零根站点。已删除的候选不补记录，全部删除时登记中的 GC 表引用为 null。遵守[实现规范 2.5](../specs/SCOOP-IMPL-SPEC.md#L660)、[2.19](../specs/SCOOP-IMPL-SPEC.md#L2407) 和[运行时规范 3.2](../specs/SCOOP-RUNTIME-SPEC.md#L456)，不改 GC ABI。

### 4.3 编译缓存的锁和操作 · `ICE2201`

[缓存操作](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/scoop/src/cache/store.rs#L207)同时接收 store 和独立的锁，再检查命名空间和锁模式。让共享锁、独占锁各自持有取得时的目录、键和文件锁，两者均可查找，只有独占锁提供发布操作。操作不再另收 store 或键。待执行的构建和补充 dump 操作只保存独占锁，等待锁的分支不持锁。调用方无法再用共享锁发布或把另一个目录的锁交给当前 store。

保持[现有并发顺序](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/scoop/src/snapshot/prepared/ordinary_execution.rs#L65)。共享锁未命中则释放，取得独占锁后再次判断是否已有结果，避免重复构建。锁竞争、文件错误和工作进程失败仍需处理。命中时沿用原有更新判断，不读取或复核命中产物。

### 4.4 诊断集合与查询参数 · `ICE2501`、`ICE2502`

- [CurrentConeHirStageError::Lowering](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/request/preflight/current_hir/errors.rs#L64) 允许空诊断集，取不到首项时回退到 `ICE2501`。在 HIR 产生失败时直接携带首条真实错误和其余诊断，[合并生成器警告](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/request/preflight/current_hir/lowering.rs#L98)时保留原有展示顺序，警告不得充当失败原因。成功路径的诊断集仍可为空。若上游实际无法解释失败，在上游报告该内部缺陷。
- [LSP 查询命令](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lsp/src/cli/query.rs#L80)把 [QueryKind](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lsp/src/cli/query.rs#L221) 拆成多个独立条件后还有「查询缺少文档」的内部错误。一次穷尽匹配得到能力查询、工作区符号查询或携带文档的请求。只对第三类读文档和发送打开通知，路径或读取错误保留原诊断。完整语义结果缺少应有的[重命名来源](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/analysis/src/semantic/rename/anchors.rs#L63)仍须报告内部错误，不完整编辑输入沿用不可用结果。

## 5. 保留在明确边界的检查

### 5.1 类型求解器 · `ICE0601`

[推断变量](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/constraints.rs#L21)带 session ID，环境 ID 只有索引。[现有测试](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/tests.rs#L558)可以把第二个会话的变量送进第一个会话，求解时才发现错误。这里可尝试一项范围很小的 Rust 类型改造。

在候选求解入口用 `for<'s>` 限定一次新建会话，让会话、环境、变量、含变量的 term 和约束对同一个私有生命周期 `'s` 保持不变性。只允许入口在该作用域内创建一个会话，禁止从裸索引重建变量。嵌套候选会得到不同的作用域，外层求解器无法接收内层变量。仅给变量带普通借用生命周期不足以区分两个同时存活的会话。

主要成本在[失败结果](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/constraints.rs#L211)。当前若干原因携带变量和 term 离开候选。必须先在作用域内把它们转成原声明、实参来源、已知类型和具体约束原因，保留候选比较及诊断所需的结构。若做不到局部收敛，保留现在的会话检查。不得把这项改造扩展到整个 HIR，或为绕开借用限制擦除身份。

即使采用上述设计，外来声明类型参数仍须按实际 binder 归属判断。`InferenceFailure::Internal` 继续中止候选选择，普通约束无解仍产生候选失败。两条路径均有独立测试，不能让后续候选成功掩盖前者。

### 5.2 ABI 请求和计划 · `ICE1201`

[AbiPlanSet](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir/src/abi/planning.rs#L81) 的两个公开 arena 按请求序号索引。[现有分类器](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/abi-plan/src/lib.rs#L25)已经逐项按序映射，[生产 driver](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/lir_pipeline.rs#L34)也在同一函数内连续完成准备、分类和消费。没有观察到串用计划的实例。

若收紧接口，将结果 arena 设为私有。由 LIR 数据结构对自身两组请求按原顺序逐项映射，codegen 提供两种单项分类操作。每个请求恰好产生一个结果，任一分类失败则不返回集合。IR crate 不实现目标分类。driver 继续把同一份准备结果交给分类器并立即[完成 LIR](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir-lower/src/lower_profile.rs#L5)。

这个改动能排除在构造时漏填、重排或多填结果，不能证明两个等长集合来自同一次准备，也不能证明分类器给出的寄存器和布局正确。保留实际的目标与 ABI 检查。由于当前只有一条生产路径，此项优先级低于第 4 节。

### 5.3 已有合适表示的部分

| 编号 | 已有约束 | 仍须检查的事实 |
| --- | --- | --- |
| `ICE0301` | [当前 Cone 的解析结果](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/ast/src/parsed_sources/current_cone.rs#L123)一起持有源码、文本和诊断上下文 | 首次组合时的来源与顺序，以及[导入语义世界和 core 协议](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/current_input.rs#L157)是否属于当前编译 |
| `ICE0401` | [函数与 FunctionOrigin](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/function_declarations.rs#L13)一同分配 | 来源所指实体是否存在，文件与跨度能否映射到当前源码 |
| `ICE2201` | [已准备的源码节点](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/scoop/src/snapshot/prepared/model.rs#L120)已持有自己的依赖投影 | 多个并发任务的实际完成和失败顺序 |
| `ICE2301` | [Invoke 已是终结指令](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir/src/instruction.rs#L719)，正常和异常出口只表达一次 | LLVM 构造和优化后产生的新 IR 是否通过 verifier，真实值与操作数类型是否相容 |

这些检查只在组合独立输入或产生新数据时进行。下游复用已经完成且未变化的结果。

## 6. 外部失败和真实内部错误的分流

下面列出静态追踪得到的路径。转换测试用具体错误值验证分类和原因链。处理原则是由知道原因的那一层决定分类，包装时保留编号、原始原因和附属信息。没有明确分类的嵌套错误按具体枚举分支处理，避免解析英文文案或按整个模块改号。

| 路径 | 需要保留的原因 | 仍属内部错误的对照 |
| --- | --- | --- |
| [生成 C 的工具调用](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/toolchain/src/c_bridge_invocation/command.rs#L171) → [driver 回调](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/generated_c.rs#L28) → [CodegenError](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/error.rs#L77) | driver 在包装前取 `ToolchainError::code()`，启动失败为 `E2202`，非零退出为 `E2203`。保留 stderr 和原始错误链。codegen 无需依赖 toolchain | 工具成功后自产对象的 atom 边界或重定位违反合同仍为 `ICE2302` |
| [协议帧编码](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/protocol/src/framing.rs#L125) → [子进程响应](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/child_protocol.rs#L252) | 帧分配和真实表示容量不足为 `E2205`，管道通信失败为 `E2204`。收到的版本不符、内容非法分别为 `E2501`、`E2502` | 自产响应缺字段或映射出非法位置仍为 `ICE2501` |
| [布局导出](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lir-lower/src/layout_exports/error.rs#L31) → [布局生产](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/request/preflight/production/layout/errors.rs#L60) | 实际计数溢出、分配失败和编码容量不足为 `E2205` | 已选布局缺应有的 callable 或 descriptor 仍为 `ICE1201` |
| [链接闭包](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/slib/src/link_object/layout_link_closure/error.rs#L28) → [产物生产](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/driver/src/artifact_production/layout/error.rs#L47) | 分配或索引容量不足为 `E2205`，真实文件操作失败为 `E2201`。外部产物不相容在首次消费时沿用对应的 E24 规则 | 自产闭包的 consumer 不匹配、重复引用或错误投影仍为 `ICE2401` |

例如 `Resource(WireError)` 还要看 [WireErrorKind](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/wire/src/error.rs#L29)。`Allocation` 表示分配失败，外部字段越界应按输入格式处理。[编码错误](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/wire/src/cbor/encode.rs#L127)中的 `OutputSinkMismatch` 也不能归入容量不足。同样的区分适用于[哈希包装的编码失败](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/wire/src/digest.rs#L57)。

[语言服务](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lsp/src/diagnostics.rs#L90)目前接收内部错误字符串，[转换层](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/lsp/src/convert.rs#L19)统一填入 `ICE2502`。上游已有内部编号时，将原编号与消息一起传给响应的 `data.code`，保留 JSON-RPC 的内部错误状态。只有查询自身的关系缺失才选用 `ICE2502`。真正的内部错误仍中止受影响的分析，禁止过滤掉 ICE 后继续消费损坏的 HIR。

## 7. 实施顺序与验收

实施前对照[实现规范 2.11](../specs/SCOOP-IMPL-SPEC.md#L1902) 和 [2.20](../specs/SCOOP-IMPL-SPEC.md#L2437)。凡改变公开诊断选择、定位或工具响应约定，先在对应规范明确规则，随后同步诊断目录及受影响的工具说明。本文不改变语言合法性、stage 依赖、产物格式或 runtime ABI。

| 顺序 | 可独立交付的改动 | 必须看到的结果 |
| --- | --- | --- |
| 1 | 第 2 节的常量绑定 | 第 1 节前四项精确通过。同一条 core 参数改名后，旧名失败、新名成功。覆盖整数、浮点、中缀、非法 spread、除零、嵌套错误和普通静态初始化回退 |
| 2 | 第 3 节的默认值准备与失败传播 | 后两项各只报一次原始错误。增加多个调用者共享失败、两个独立错误、跨文件环、显式传值断环、同一函数不同形参、构造器、枚举 variant、继承、局部捕获和 vararg 省略的对照 |
| 3 | 第 6 节的错误分流，按包装路径分别提交 | 在现有错误转换测试中构造具体原因，逐层断言公开编号和原因链。每条路径同时覆盖真实的内部矛盾。无需实际耗尽内存或移走工具 |
| 4 | 第 4 节的四组内部表示，分别提交 | 正常调用方无法再表达指定错误组合。验证持久身份不变、普通与异常路径的根正确、共享命中与竞争后复查正确、空成功诊断和无文档查询正常 |
| 5 | 第 5 节的求解器与 ABI 方案，按独立收益决定是否采用 | 若采用，证明跨会话变量无法传入，或计划按请求完整构造。同时保留外来声明、错误目标等仍可发生的失败测试。不以此阻塞前四项 |

验收时区分三个观察面。

1. **用户侧**使用现有 release CLI fixture 比对完整诊断集合、位置、退出状态和失败不发布。六项以外的相关负例仍应报告原有具体错误，特别是[跨枚举构造器的环](../../tests/fixtures/language/default-preparation/variant-cycle/diagnostics.json)仍定位到 `helper()`。不能只断言输出不含 ICE。合法程序的求值、调用与运行结果优先放在所属 Cone 测试中。
2. **编辑器侧**在[默认值查询测试](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/editing/tests/defaults.rs#L101)中显式枚举先查定义、先查依赖方、先查调用方和取消后重试。比较同一快照完成查询后的编号、文件、跨度与次数，检查[独立语义信息](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/editing/tests/defaults/failures.rs)仍可用。用 `scoop-lsp query diagnostics` 的内存文档复核第 1 节两组实例，交换独立声明顺序后应保留两处对应错误。
3. **内部合同**在原模块用正常构造路径覆盖每个分支。已经无法构造的错误组合由 Rust 类型检查约束，删除只服务于旧非法组合的测试，不开放绕过构造的入口。保留[求解器内部失败](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/hir-lower/src/call_resolution/tests/invariants.rs)、[搬迁](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/tests/moving_gc/relocation.rs)和[实际发射的站点与根数](https://github.com/scoop-lang/scoop/blob/2eb31ba6b4002a2774bbb46eb50e44803466c8fd/compiler/codegen/src/tests/object_partition/optimized.rs#L56)等针对性检查，覆盖零根、部分或全部站点消失和实际对象不匹配。GC stress 仅用于相关 GC 专测。

完成标准是六个已知源码用例都有正确诊断，每个已改接口明确排除了哪种非法组合，外部失败和真正的内部缺陷都能追溯到原始原因。将检查换成 `unwrap`、`unreachable!`、静默丢弃或统一改成普通错误，都不满足这一标准。
