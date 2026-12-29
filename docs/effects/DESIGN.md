# Scoop 静态效应系统与任务绑定设计

本文定义源码规则和编译阶段分工。语言行为、产物和运行时约定以[语言规范](../specs/SCOOP-SPEC.md)、[编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md)、[运行时规范](../specs/SCOOP-RUNTIME-SPEC.md)及[路线图](../ROADMAP.md)为准。示例省略了无关的业务声明。

目标是让编译器找出一路传播到程序入口的异常、缺失的环境数据和违反库约定的调用。普通函数继续直接调用，只在效应来源和有行为要求的边界写契约。跨 Cone 的调用方通过 ExportHir 取得结果。进入 LocalConcreteHir 时擦除效应行，留下实际执行的操作。

**HIR 给每个表达式、语句和块推导立即效应行，同时计算控制流出口。** 普通效应记录执行过程中对外产生的要求。`Throw` 由还能越过当前边界的异常出口得到。单个输入就能触发的条件可以保留到调用处。需要同时命中多个输入时，按 §7.5～7.6 对实际行为取上界。

本版吸收了[初稿审查](REVIEW.md)、[受限 emit 审查](EMIT-REVIEW.md)和[递归与高阶调用审查](RECURSION-REVIEW.md)的反例。三份审查的行号分别指各自审查时的版本。可从[逐节点验算](#64-逐节点验算)、[泛型 catch](#65-泛型-catch-的条件效应)、[递归求解](#75-递归终止性和发布)和[放宽顺序](#76-何时退回保守上界)阅读具体规则。

| 阅读入口 | 内容 |
| --- | --- |
| [1. 从调用链看整体规则](#1-从调用链看整体规则) | 为什么检查边界，如何阅读推导结果 |
| [2. 源码语法](#2-源码语法) | 声明、类型、行表达式与词法作用域 |
| [3. 效应行的语义](#3-效应行的语义) | 效应身份、集合、契约、函数类型 |
| [4. 引入与消除](#4-引入与消除) | 标记、载荷、绑定、读取、闭包 |
| [5. 从表达式到块再到函数](#5-从表达式到块再到函数) | 节点结果、出口条件、顺序组合、调用、循环、函数发布 |
| [6. Throw 与异常边界](#6-throw-与异常边界) | 捕获、清理、泛型异常转换、跨挂起交付、入口策略 |
| [7. 约束求解](#7-约束求解) | `emit` 规范化、正向实例化、包含判定、递归和保守上界 |
| [8. 替换现有 Context](#8-替换现有-context) | 源码迁移、精确键、任务快照、存储 |
| [9. 编译阶段与产物](#9-编译阶段与产物) | HIR 分工、导出、擦除、诊断 |
| [10. 评审与验收](#10-评审与验收) | 规则取舍、规范更新和验证范围 |

## 1. 从调用链看整体规则

设应用有同步读操作 `readProfile`。它读取当前请求的用户，可能阻塞调用线程，可能因外部数据错误抛出 `ProfileException`。以下用 `IO` 表示访问外部数据，用 `Blocking` 表示需要调用方允许当前线程阻塞。两者的含义都来自声明它们的库。

```scoop
public effect IO
public effect Blocking { internal handle }
public effect CurrentUser(User)

using(user: CurrentUser)
fun readProfile(): Profile !{IO, Blocking, ..} =
    decodeProfile(readBytes(user.path))

fun loadProfile(): Profile = readProfile()

suspend fun showProfile(user: User) forbids {Blocking} {
    handle(CurrentUser(user)) {
        try {
            val profile = onWorker { loadProfile() }
            display(profile)
        } catch (e: ProfileException) {
            displayFailure(e)
        }
    }
}
```

这里 `onWorker` 是普通挂起函数，把当前绑定快照带到专用线程池运行回调，挂起等待结果，定义见 §4.1。设读取和解码合计只报告示例中的效应，显示操作行为空。设调度和结果交付自身的行 `S` 不含 `Blocking`、`CurrentUser` 或 `Throw<ProfileException>`，且回调失败的精确上界在交付时仍然可用。若实际库只能交付宽泛的 `Throwable`，则按 §6.6 保留这个上界。

| 位置 | 仍需向外报告的效应 |
| --- | --- |
| `readProfile` | `{CurrentUser, IO, Blocking, Throw<ProfileException>}` |
| `loadProfile` | 与 `readProfile` 相同 |
| `onWorker { loadProfile() }` | `S + {CurrentUser, IO, Throw<ProfileException>}` |
| 整个 `try/catch` | `S + {CurrentUser, IO}` |
| 整个 `handle` 及 `showProfile` | `S + {IO}` |

把 `onWorker { loadProfile() }` 改成 `loadProfile()` 会违反 `forbids {Blocking}`。保留 `onWorker` 并去掉 try/catch 则会多传播 `Throw<ProfileException>`。删除 `handle` 后，`showProfile` 的参数 `user` 仍然存在，但它没有安装 `CurrentUser` 绑定。编译器应能分别解释这三种情况。

设计只跟踪声明过的行为、必需绑定和语言异常。`!{}` 不承诺确定性、无分配、无内存读写、线程安全或可供优化器删除调用。本设计不引入可恢复的操作、continuation 捕获、隐式调度或自动重试。`suspend`、`@NoGC`、`@Unsafe` 和原生调用模式沿用现有执行规则。

## 2. 源码语法

### 2.1 声明和使用

```scoop
public effect IO
public required effect Transaction { internal handle }
public effect Clock
public effect Random
public effect Read<T>
public effect Write<T> { internal handle }

public effect RequestId(String)
public effect TenantId(String)
public effect Deadline(Long)
public effect Context<T: ref>(T)

public effectalias Nondeterministic = {Clock, Random}
public effectalias SyncIO = {IO, Blocking}

fun compute(x: Int): Int !{} = x * 2
fun sample(): Int !{Random, ..} = nextValue()

fun <T, effect E> run(block: () -> T !E): T !E = block()

fun <T, effect E> runOnUI(block: () -> T !E): T !E
    where Blocking !in E = block()

fun <A, B, effect E, effect F> both(
    first: () -> A !E,
    second: () -> B !F
): (A, B) !{..E, ..F} = (first(), second())

fun simulate() forbids {..Nondeterministic} {
    advanceSimulation()
}
```

`effect` 声明一个有名字的效应。括号里可指定一个载荷类型。要提供多项关联数据，可用普通 tuple、struct 或 class。`effectalias` 为一组效应命名，展开后没有独立身份。`effect E` 出现在函数泛型列表里时声明一个**行参数**，它代表一整个集合。普通类型参数与行参数分属两种绑定，类型参数不能展开为行，行参数不能用作类型、值或 `ask` 的键。

### 2.2 语法骨架

下面的 EBNF 只展开新增部分。`Type`、`Expr`、`Block`、`Name`、`QualifiedName`、`Visibility`、类型参数及类型实参复用现有语言规则。`[ ]` 表示可选，`{ }` 表示重复，引号中的符号为源码字符。

```ebnf
EffectDecl   = [Visibility] ["required"] "effect" Name [TypeParams] ["(" Type ")"]
               ["{" Visibility "handle" "}"]
AliasDecl    = [Visibility] "effectalias" Name "=" FixedSet
Atom         = QualifiedName [TypeArgs]
EffectParam  = "effect" Name
RowRef       = QualifiedName
FixedItem    = Atom | ".." AliasRef
AliasRef     = QualifiedName
FixedSet     = "{" [FixedItem {"," FixedItem} [","]] "}"
RowItem      = Atom | ".." RowRef
RowSet       = "{" [RowItem {"," RowItem} [","]] "}"
OpenSet      = "{" {RowItem ","} ".." [","] "}"
RowTerm      = RowSet | RowRef | "(" Row ")"
Row          = RowTerm { "+" RowTerm | "-" FixedSet }
RowSpec      = "!" (RowSet | RowRef | "(" Row ")")
BodySpec     = RowSpec | "!" OpenSet
Exclusion    = "forbids" FixedSet
EffectWhere  = Atom "!in" RowParam
RowParam     = Name
UsingItem    = (Name | "_") ":" Atom
UsingPrefix  = "using" "(" UsingItem {"," UsingItem} [","] ")"
Query        = ("ask" | "askOrNone") "<" Atom ">" "(" ")"
HandlerItem  = Atom ["(" Expr ")"]
HandleExpr   = "handle" "(" HandlerItem {"," HandlerItem} [","] ")" Block
```

- 效应声明和集合别名在包级定义，遵守同 Cone、包限定名、import、import alias 和 public import 规则。`effect`、`effectalias`、`using`、`forbids` 等采用上下文关键字。在规定的完整位置解析新构造，普通同名名称仍可用。`handle(...) { ... }` 无接收者时优先按词法块解析，`obj.handle(...) { ... }` 仍是普通调用。`ask` 与 `askOrNone` 在无接收者、尖括号内的唯一实参解析为效应应用的专用形式下生效。反引号保留普通名称用法。
- `Atom` 要求一个完整效应应用。`handle` 中携带载荷的项可省略可由值推断的类型实参。`Throw<T>` 是语言定义的效应族，`T` 必须满足 `Throwable` 上界。普通的同名声明不能代替该族。
- `RowRef` 可引用行参数或效应集合别名。`FixedSet` 可以含普通类型参数构成的效应应用，按 §3.1 投影、替换后不允许集合成员资格依赖行变量。`+`、`-` 同优先级，左结合。差集的右侧限于固定集合。`!{..E, ..F}` 等于 `!(E + F)`。`..` 单独出现只允许在有正文的 `OpenSet` 末尾，表示并入正文的推导结果。
- `BodySpec` 和 `Exclusion` 按此顺序放在形参表及可选返回类型之后、`where` 或正文之前。允许只写其中之一。构造器及 getter/setter 在自身签名末尾使用同一语法。函数类型的效果后缀为可选 `RowSpec` 和可选 `Exclusion`，跟在相应箭头的结果类型后。返回函数值时用括号划分内外层，如 `fun make(): (() -> Int !{Random}) !{}`。后缀默认归最近仍在解析的箭头，不能把 `!` 接在任意非函数类型上。
- `EffectParam` 可与普通函数类型参数混排。调用处只显式提供原有类型实参，行实参由 HIR 求出。`EffectWhere` 是函数 `where` 中的一种条件。它不改变现有类型条件的含义。只有行参数的函数也能写该条件。
- `using` 是声明前缀，位置与当前 `context` 前缀一致。`HandlerItem` 的 `CurrentUser(user)` 采用构造器式写法，只在 `handle` 项中绑定数据，不能作为单独的表达式保存。标记项写 `Blocking`。`CurrentUser = user`、`CurrentUser` 缺载荷、`Blocking()` 或用普通命名实参绑定均不合法。

### 2.3 用法速查

文中的 `hits` 和 `emit` 是 HIR 用于表达推导结果的数学记号，不增加源码关键字、可调用函数或运行时操作。省略行或使用开放行即可保留推导出的条件项。显式封闭行仍按 §3.2 发布作者写出的上界。

| 写法 | 对调用者的承诺 |
| --- | --- |
| 有正文，省略整行 | 发布推导出的行 |
| `!{}` | 不向外传播被跟踪的效应 |
| `!{IO}` | 最多有 `IO`，调用者按 `{IO}` 检查 |
| `!{IO, Blocking, ..}` | 在推导结果上加入 `IO` 和 `Blocking` |
| `!E` | 以所代入的整行为上界 |
| `!{Audit, ..E}` | 允许 `Audit` 和 `E` 中的效应 |
| `!(E - {Blocking})` | 上界为从 `E` 去掉 `Blocking` 后的集合 |
| `forbids {Blocking}` | 要求对外的行不含 `Blocking` |
| `where Blocking !in E` | 限制实参行 `E`，即使正文没有执行回调也要满足 |
| `() -> Unit forbids {Blocking}` | 接受将来执行时能证明不会向外传播 `Blocking` 的回调 |

## 3. 效应行的语义

### 3.1 身份、可见性与集合

无载荷声明默认为行为标记。库作者用 `required effect` 表示执行根不能遗留的无载荷需求。所有载荷效应（含普通库声明的 `Context<T>`）隐式 required，允许显式重复说明这一属性。`required` 只在 `effect` 声明前作修饰词。该属性属于声明，所有类型实例继承它。别名展开、跨 Cone 导入、签名实例化均保留声明身份，调用者不能重标。它只影响执行根检查，不修改行的包含、过滤、`emit`、处理权限或运行时表示。


一个效应行（effect row）是对一次求值可能向外传播的效应的上界。用 `∅` 表示空行，用 `Ω` 表示任意效应，用 `R ⊆ S` 表示 `R` 比 `S` 更精确或二者等价。`Ω` 是分析中的保守上界，涵盖未来从其他 Cone 引入的效应。缺失签名、遗失静态信息和已证明的空行必须区分。

用户效应按声明的类型化身份和有序的普通类型实参比较。先展开透明别名，再对类型实参递归擦除函数行、缺席条件等仅用于效应检查的精化。其余普通类型信息保留，包括泛型应用、函数的接收者、参数、结果和挂起性。`Read<User>` 与 `Read<Order>` 不同，`Read<Base>` 也不覆盖 `Read<Derived>`。`Read<() -> Unit !{}>` 和 `Read<() -> Unit !{IO}>` 表示同一标签。

这项投影只定义标签身份。用于赋值、调用和存储的值类型仍保留行。即使 `T` 是由回调推得的 `() -> Unit !E`，`Read<T>` 的身份也不会随 `E` 增长而变化。所有别名、掩码、处理项、绑定键和异常家族在普通类型替换后遵守同一规则。对载荷及可写位置另做 §3.4 的检查。

标记和载荷效应不在普通类型层次中，不接受构造、继承、`is`、`as` 或运行时反射。`Throw` 是唯一有专门控制流语义的效应族，覆盖关系见 §6.1。

`effectalias` 只允许引用效应或其他固定集合别名，定义处绑定并检查可见性，直接和间接循环均报错。集合并集满足交换、结合和幂等律，`{IO, IO} = {IO}`。展开同一别名两次不重复产生行为。`handle` 与 `using` 列表有实际求值或取值顺序，列表内重键另按 §4 处理。

公开行和别名中的效应声明、载荷类型、类型实参、上界和排除项均须对接口使用方可见。推导行和正常返回条件也遵守此规则，包括触发集合、输出集合和排除项引用的声明。私有效应逸出时，在声明和引入点诊断。可以在库内真实处理它，调整声明的可见性，或为可由公开异常父类覆盖的情形给出更宽的公开上界。不可通过隐藏标签改变调用者看到的行为。

### 3.2 如何形成对外契约

令 `B` 表示正文求值加 `using` 入口需求的推导行，`D` 表示写出的行，`F` 表示禁止集合，`P` 表示发布行。对每个可调用实体按以下规则处理。

| 形式 | 发布行 `P` | 定义处的义务 |
| --- | --- | --- |
| 有正文，无效果后缀 | `B` | 完成推导 |
| 有正文，开放行 | `D ∪ B` | `D` 只含显式项和具名展开，末尾 `..` 由 `B` 提供 |
| 有正文，封闭行 | `D` | 对所有合法实参证明 `B ⊆ D` |
| 无正文，有显式行 | `D` | 校验行合法、覆盖入口需求，禁止末尾 `..` |
| 无正文，只有 `forbids` | `Ω − F` | 后续实现满足这个上界 |
| 无正文，全部省略 | 接口普通抽象方法按 §5.7 关联接收者行，其余取 `Ω` | 来源丢失时无缺席保证 |

有 `forbids` 时额外要求 `P ∩ F = ∅`。因此封闭行和禁止项互相矛盾时，即使当前正文为空也要报错。`forbids` 检查的是完成局部处理后的对外效果，允许内部使用正确的 handler。禁止某操作在整个调用树中发生需要不同的分析，本文不作此承诺。

封闭行可有意放宽实现，方便稳定公共 API。把 `!{IO}` 写在具有 `{IO, Blocking}` 的实现上会报错。`!(E - {Blocking})` 也只声明上界。实现若直接在调用线程执行 `block()`，对可能含 `Blocking` 的 `E` 就无法满足它。

接口槽位可以按 §5.7 传递关联行。需要统一上界的抽象成员、extern 和无源码的 intrinsic 由提供者填写契约。原生调用继续受 ABI 约束，显式声明不会让 C 异常合法穿越 Scoop 栈。编译器已知的运算使用对应语言规则提供来源。未知外部行为在严格边界必须有可用的声明，不能由消费方凭调用点意图缩小。

### 3.3 函数类型与分派

保留现有 receiver、参数逆变、结果协变和挂起性规则。把 `f` 赋给期望函数类型 `g` 时，额外要求调用 `f` 的行是调用 `g` 的行的子集。该规则逐层应用，回调参数本身继续位于逆变位置。可写存储及现有 invariant 泛型实参不能借此协变。

```text
() -> Int !{}  <:  () -> Int !{Random}  <:  () -> Int !{Random, IO}
```

函数类型中的 `forbids F` 表示上界 `Ω − F`。与显式行同时出现时要求该行已经满足禁止项。直接回调形参可以保留实参的更精确行，详见 §5.6。已按宽类型存入可写位置的函数，读取时只能用该位置保证的上界。

分支、循环回边、默认函数值、try 的正常结果和最终返回值合流时，每个可能交付的值都必须是共同类型的子类型。从整个值的协变位置开始，沿函数结果保持方向，沿参数或 receiver 翻转方向。进入不变位置后要求双向兼容。对同一类型位置上的调用行，分别处理以下三种情况。

| 位置 | 共同类型的要求 | 推导时机 |
| --- | --- | --- |
| 协变 | 覆盖各来源的实际行为。对带条件交付的值按 §5.5 合并行为上界 | 可随来源和行为增长 |
| 逆变 | 共同许可必须包含于每个来源的许可。推导时取各许可的交集 | 等所有可能来源稳定后求交，或使用已给定的目标逐一检查 |
| 不变 | 每个来源与共同契约双向包含 | 等来源稳定后逐一验证，不能取单向上界 |

这些规则按类型嵌套逐层应用。两个独立行参数的交集通常无法用 §7.2 的规范形表示。无法推导共同类型时要求显式指定可逐一验证的目标类型。不得把交集换成并集，也不能因某轮尚未看到一个来源就认定它不限制输入。

```scoop
fun invokeNow(f: () -> Unit !{}) !{} { f() }
fun skip(f: () -> Unit !{Throw<B>}) !{} { Unit }

fun choose(flag: Boolean) !{} {
    val selected = if (flag) ::invokeNow else ::skip
    selected { throw B() }
}
```

两个分支自身的调用行都为空。`selected` 的输入必须能同时传给两个分支，回调的允许行是 `∅ ∩ {Throw<B>} = ∅`。最后一行调用在回调实参处报错。

```scoop
interface Button {
    fun onClick(handler: () -> Unit forbids {Blocking}) !{}
}
```

这里的 `!{}` 约束注册动作。`button.onClick { saveFile() }` 若调用了带 `Blocking` 的同步保存操作，在传入回调时就报错。即使注册函数从不立即调用回调，形参约束也必须成立。执行该回调的事件循环如果还要求处理异常或提供数据，应把这些要求一并反映在回调合同中。

`override` 实现必须接受槽位允许的所有输入，不能额外要求回调更纯或行实参满足更多条件。对每个合法输入，实现发布行须包含于槽位的发布行。结果类型按上述型变规则检查。`using` 的有序入口取值另有 §4.2 的要求。继承多个要求的实现逐一满足合同。

接口方法可以独立量化效应行。以下 `E` 只在方法签名内绑定，`Middleware` 本身没有行参数。

```scoop
public interface Middleware {
    public fun <effect E> invoke(next: () -> String !E): String !{Trace, ..E}
}

class Logged : Middleware {
    public override fun <effect F> invoke(next: () -> String !F): String !{Trace, ..F} {
        trace()
        try { return next() } finally { trace() }
    }
}
```

假定 `trace()` 只有 `Trace`，`reader.read()` 发布 `!{Blocking, Throw<IOException>}`。对同一个静态类型为 `Middleware` 的值，`middleware.invoke { "hello" }` 得到 `!{Trace}`，`middleware.invoke { reader.read() }` 得到 `!{Trace, Blocking, Throw<IOException>}`。两次求解互不影响，交换顺序也一样。实现可以把 `E` 改名为 `F`。若无条件增加 `Blocking`，取空行即可违反输出上界。若额外要求 `Blocking !in F`，取含 `Blocking` 的回调即可违反输入许可。即便实现完全忽略回调，经接口调用时仍按槽位计算。这些规则对从 `.slib` 导入的接口同样适用。方法级普通类型参数仍受语言规范 §3.2 的限制。

**调用行的包含不保证正常返回条件的蕴含。** 接口调用、开放虚调用以及只知道名义上界的泛型调用读静态槽位契约。即使槽位有正文或默认实现，也只能按结果类型判断是否可能正常返回。由语言分派规则直接确定实现的调用按 §5.3 使用该实现的契约。不能根据当前工程内恰好可见的实现、内联或后端去虚化收紧条件。

效应不参与候选分区、最具体选择、类型实参推断或重载身份。只有效果不同的同形函数是重复声明。结构化成员要求可在已选签名上附注效果上界，选中唯一成员后再检查约束，失败不回退到另一个候选。此规则与普通类型 `where` 条件参与选择的规则分开。

### 3.4 行擦除后的类型与存储

普通类型身份相同的两个值可以有不同的静态契约。运行时匹配只证明擦除后的类型。对 `Any` 恢复、`is` 成功分支、`as`、反射和 catch 绑定，先按普通类型判断实际可能匹配的对象，再检查目标视图是否安全。这个检查不能改变运行时的命中顺序。

- 若有未丢失的静态来源，须证明所有可能流入的值都满足目标视图。只知道运行时类型时，视图必须对该类型所有合法的行精化都成立。直接读出未知函数时用保守上界 `Ω`。每进入一次函数参数位置就翻转方向，逆变位置取 `∅`，再次反转后取 `Ω`。例如只知道运行时类型的高阶函数可能只接受纯回调。不变应用必须同时保证读写安全，未知行不能满足这个要求。无法证明则拒绝取得这个视图。
- 同一擦除后身份可独立访问的存储，包括泛型 companion 的共享字段和动态绑定槽，必须有统一的读写契约。按普通类型实例化声明中固定的字段或载荷契约。来自被擦除类型实参的无约束函数位置用统一的 `Ω` 视图。写入值须可赋给存储类型，读出时只能取得该类型保证的行，可写别名要求双向兼容。不能在两次查找时各自选择不同的契约。
- 例如 `Slot<T>` 的 companion 有 `var saved: T?`。经 `Slot<() -> Unit !{Throw<B>}>` 存入的函数，不能再经 `Slot<() -> Unit !{}>` 读成空行函数。固定声明 `effect PureCallback(() -> Unit !{})` 则在所有写入点都要求空行，读取时保留该保证。
- 泛型 helper 将仍依赖普通类型实参的条件随签名或模板带到 HIR 应用处检查。不得通过增加按行区分的单态化实例、全局槽或运行时类型来解决冲突。

## 4. 引入与消除

### 4.1 无载荷标记与库定义的处理边界

操作的定义者可以通过开放行引入标记，也可通过显式契约向外报告标记。标记的行为由库规定。`public effect Blocking { internal handle }` 允许外部声明和检查 `Blocking`，直接消除只在声明 Cone 内可见。`public handle` 允许使用者处理，`private handle` 遵守文件可见性。处理可见性不能超过效应自身。省略处理子句时，**无载荷标记默认不能直接消除，带载荷效应默认允许在其可见范围内提供值**。这让 `IO` 能表示已经发生的访问，也让 `CurrentUser` 可以直接由应用提供。受限处理只影响引入 handler 的位置，不限制其他 Cone 调用已经定义好的处理函数。

```scoop
public suspend fun <T> onWorker(block: () -> T): T =
    submitAndAwait {
        handle(Blocking) { block() }
    }
```

假设 `submitAndAwait` 将闭包投递到专用线程池，调用方挂起，调度本身的行是 `S`，且该函数对回调的行 `F` 发布 `S + F`。那么 `onWorker` 对行 `E` 发布 `S + (E - {Blocking})`。若放在处理块外的日志、投递或同步等待也阻塞，`S` 中的 `Blocking` 保留。若线程池在队列满时改在调用线程内联执行，库需要如实报告这个分支。

标记 `handle` 是库作者对这段实现语义的显式承诺。HIR 检查可见性、作用范围、类型与集合关系，无法证明线程池调度、锁或事务实现正确。`handle(Blocking)` 自身不切换线程。库需用真实执行测试验证承诺。语言不根据 `blocking`、`withExecutor`、`dispatch` 等函数名消除任何效果。

### 4.2 数据读取和入口需求

```scoop
public effect CurrentUser(User)
public effect RequestId(String)
public effect TenantId(String)

using(user: CurrentUser, id: RequestId)
fun record(): String = formatRecord(user, id, ask<TenantId>())
```

| 构造 | 结果 | 新增的必需效应 |
| --- | --- | --- |
| `ask<A>()`，`A` 的载荷为 `P` | `P` | `{A}` |
| `askOrNone<A>()` | `Option<P>` | `∅` |
| `using(x: A)` | 入口取得不可重新绑定的局部值 `x: P` | `{A}` |
| `using(_: A)` | 入口检查存在，不引入名称 | `{A}` |

两种查询都只接受带载荷的效应。可选查询在读取时取当前值，未绑定返回 `None`。它不会建立后续 `ask` 的静态保证。若载荷本身为 `Option<T>`，`Some(None)` 与未绑定的 `None` 可区分。查询不消费绑定。

`using` 可用于顶层、成员、扩展、局部的具名函数，以及计算属性和抽象属性。普通、泛型、挂起、abstract、interface 成员沿用各自已有声明限制。属性前缀同时应用于 getter 和已有 setter。不能放在构造器、`init`、存储或委托属性、lambda、函数类型、release、extern、intrinsic 或 `@NoGC` 上。lambda 需要值可在正文显式 `ask`。无正文的 `using` 声明只规定合同。

实现入口在所有普通实参求值后、用户正文前，按序执行一次必需读取，包括未用项和 `_`。同一个具名局部不会因后续重绑定而改变。挂起恢复时不重新读取。名称只在正文中可见，不与普通形参或 setter 参数重名。`using` 列表本身不生成隐藏实参，传播了相同行的中间函数也不增加查询。

覆盖与被覆盖的 `using` 列表在替换后按数量、顺序和精确键匹配，允许改变名称。这保留了原来入口读取的顺序和时机。函数类型只带调用效果，不携带这些局部名和读取指令。多个继承来源对入口列表要求冲突时诊断。函数引用的适配器不重复读取。

### 4.3 绑定和词法作用域

```scoop
handle(CurrentUser(user), RequestId(request.id), TenantId(request.tenant)) {
    record()
}
```

设 `H` 为处理项集合，`vᵢ` 为各载荷表达式。用 §5 的节点结果 `S = (M, C)` 和顺序组合 `▷` 表示整个表达式。`M` 是普通效应，`C` 包含正常值和异常等出口。

```text
S(handle(H) { body }) =
    S(v₁) ▷ … ▷ S(vₖ) ▷ (M(body) − H, C(body))
```

没有载荷时直接取最后一项。普通效应的过滤只作用于正文。

1. 解析每个效应应用，按替换后的载荷类型检查表达式。泛型实参可由单个载荷沿普通参数推断规则确定，不得通过正文中希望消除的效应反推。无法唯一确定时写出实参。
2. 在外层环境中从左到右各求值一次，先取得所有载荷，再安装新绑定。某项异常或提前转移时不执行后续项和正文。需要让后一个值看到前一项时写嵌套 `handle`。例如 `handle(RequestId(ask<RequestId>())) { ... }` 仍要求外层提供 `RequestId`。
3. 同一列表中的相同键报错。定义处已相同的立即诊断，普通泛型替换后才合并的键在 HIR 应用处诊断。`using` 列表同理。嵌套块允许同键遮蔽。成功安装的绑定按相反顺序恢复，后续安装失败也要撤销已经安装的部分。
4. 正文是当前 callable 的词法块，具有自己的局部作用域和正常结果。`return`、带标签跳转、`break`、`continue`、抛出和 `finally` 遵守原有控制流。块内的清理看到内层绑定，块外的清理看到恢复后的绑定。挂起不退出作用域。没有数据的项只参与 HIR 推导。
5. `handle` 只减去当前正文立即产生的那部分行。返回值携带的函数行、保存的回调和实际参数的行都不能一起删掉。`Throw` 家族禁止出现在处理项中。

### 4.4 闭包里保存了什么

```scoop
fun late(id: String): () -> String =
    handle(RequestId(id)) { ({ ask<RequestId>() }) }

using(id: RequestId)
fun captured(): () -> String = { id }
```

`late` 的调用行是 `∅`，返回的闭包调用行是 `{RequestId}`。闭包创建时没有读取该值，将来执行时必须重新满足需求。`captured` 的调用行是 `{RequestId}`，返回的闭包调用行是 `∅`，因为闭包捕获了已经取出的局部值。两者的普通机器签名不携带行参数。

## 5. 从表达式到块再到函数

### 5.1 每个节点的推导结果

名称、类型、重载、跳转目标和实参映射由现有 HIR 规则确定。对每个表达式、语句和块 `n`，在给定的类型、行参数和局部值环境中，假设控制已进入 `n`，计算 `S(n) = (M(n), C(n))`。用 `Θ` 表示全部语言异常的集合 `{Throw<Throwable>}`。在集合公式中，`Throw<T>` 也可直接表示对应的异常家族集合。

| 记号 | 含义 |
| --- | --- |
| `M(n)` | 当前求值可能产生、尚需外层承担的普通标记和必需绑定，满足 `M(n) ∩ Θ = ∅`。包括跳转或永不返回之前的行为 |
| `C(n)` | 可能离开节点的控制流出口。正常值 `Fall(v)`、函数返回 `Return(target, v)`、`Break(loop)`、`Continue(loop)`、异常 `Raise(X)` |
| `X(n) = exceptions(C(n))` | 合并所有 `Raise` 所带的异常家族集合，满足 `X(n) ⊆ Θ` |
| `R(n) = M(n) ∪ X(n)` | 节点的**立即效应行**，供父节点组合、局部约束及诊断使用 |

`v` 是结果的静态信息，包括值内各函数位置的潜在行。`target` 和 `loop` 使用已绑定的目标身份。每个非异常出口写成 `g ⇒ p`，含义是只有行实参满足 `g`，出口 `p` 才可能发生。省略的条件为 `true`。对动作、目标和所需结果相同的出口取条件之或，例如同一合流处的 `Fall(Unit)`。后继若要区分所带的值，则按值来源分别保留条件，直到消费该值。不同循环目标、不同待返回的闭包不能只按动作种类合并。

异常出口直接以行 `X` 表示。`raises(X)` 在给定行实参后，若 `X` 非空则产生 `Raise(X)`，否则没有出口。多个异常出口的 `X` 可取并。不能只保留“可能抛出”这个条件，必须保留具体会传出的异常家族。清理覆盖旧出口后不能再把子节点原始的 `Throw` 并回来。

| 节点 | `R` | `C` |
| --- | --- | --- |
| `Unit` | `∅` | `Fall(Unit)` |
| 裸 `return` | `∅` | `Return(f, Unit)` |
| `while (true) {}` | `∅` | `∅` |
| 可能正常完成也可能抛 `A` 的 `Unit` 调用，无其他效应 | `{Throw<A>}` | `Fall(Unit)` 与 `Raise({Throw<A>})` |
| 创建 `{ throw A() }`，没有立即求值的其他操作 | `∅` | `Fall(v)`，`v` 的调用行含 `Throw<A>` |

每个节点都要满足同一条保证。对满足静态前提的任一执行，遇到的未消除普通需求包含在 `M` 中，越过节点的每个转移都有对应出口。每个逸出的语言异常都由 `X` 覆盖。允许保守地多算。无法证明某路径不可达时保留它。未知外部行为用契约或 `Ω`，不能用空行代表未知。

### 5.2 条件效应与顺序组合

#### 5.2.1 何时产生条件项

`hits(R, A)` 判断行 `R` 与固定集合 `A` 是否相交。`emit(R, A, B)` 在命中时贡献固定集合 `B`。下式给出对一组具体行实参的含义。

```text
hits(R, A)    = (R ∩ A ≠ ∅)
emit(R, A, B) = B    当 hits(R, A)
              = ∅    其余情况
```

`A` 和 `B` 可以是异常家族、普通标记、必需绑定或它们的固定组合。固定的含义见 §7.2。`R` 可以是已推导的行表达式，规范化后每个 `emit` 只读取一个行参数。`hits` 为真表示效应上界允许这条路径，不能据此断言运行时一定沿此路径执行。

第一版的出口条件只保留 `true`、`false` 和若干 `hits(Eᵢ, Aᵢ)` 的逻辑或。`Eᵢ` 是当前签名的独立行参数。给定上界只用于排除不可能命中的条件。若 `E` 允许 `Throw<A>`，`hits(E, {Throw<A>})` 仍随实参变化，不能在定义处直接改成 `true`。

#### 5.2.2 条件怎样作用于节点

`gate(g, Y)` 的精确含义是只在 `g` 成立时保留 `Y`，对行和出口集合都适用。`gate(true, Y) = Y`，`gate(false, Y) = ∅`。以下等式描述给定具体行实参时的行为。精确 `gate` 对第二个参数的并集分配。**分配过程中一旦放宽合取，就不能继续依赖这条等式改变分组。** 求摘要时，在每个结构化组合位置按 §7.2.4 确定顺序。

| 被限制的结果 | 条件传播 |
| --- | --- |
| 固定行 `K` | `gate(hits(E, A), K) = emit(E, A, K)`。条件取或时，各项的结果取并 |
| 非异常出口 `h ⇒ p` | 得到 `(g ∧ h) ⇒ p`。保留 `p` 的目标与值，包括 `Fall`、`Return`、`Break` 和 `Continue` |
| 异常出口 `raises(X)` | 得到 `raises(gate(g, X))`。每个可能逸出的家族都受条件限制 |
| 一个节点 `S = (M, C)` | 分别限制 `M` 和 `C`。只限制异常行会漏掉普通行为和后继的执行条件 |

记 `falls(n)` 为所有 `Fall` 出口条件之或，`abrupt(n)` 为去掉 `Fall` 后的带条件出口。`reach(P)` 表示出口集合 `P` 中至少有一种动作可以发生，等于所有非异常出口条件之或再并上 `hits(exceptions(P), Θ)`。空析取为 `false`。`falls`、`reach`、`X` 和函数的正常返回条件都从同一份已传播的出口集合投影。局部放宽影响该出口的所有使用处。

#### 5.2.3 顺序与分支

顺序组合 `S(a) ▷ S(b)` 只把 `a` 的正常出口连到 `b`。若 `b` 不依赖前段所带的值，令 `g = falls(a)`。下面以 `a ▷ b` 简记组合后的节点。

```text
M(a ▷ b) = M(a)      ∪ gate(g, M(b))
C(a ▷ b) = abrupt(a) ∪ gate(g, C(b))
R(a ▷ b) = M(a ▷ b) ∪ exceptions(C(a ▷ b))
```

精确组合下有 `falls(a ▷ b) = g ∧ falls(b)`。若合取需要放宽，后继读取上式所得 `C(a ▷ b)` 中的正常出口，不能另存一条用不同分组算出的 `falls`。若 `b` 依赖前段的值，沿各条 `gᵥ ⇒ Fall(v)` 传入 `v`，分别计算 `gate(gᵥ, S(b[v]))` 再取并。两种情况都保留前段的普通需求和全部非正常出口 `abrupt(a)`。遇到 catch 或 finally 时先按 §6 变换出口，再投影立即行。

分支合并 `S(a) ⊔ S(b)` 分别对 `M`、`C` 取并。出口按 §5.1 区分，值信息按 §3.3 汇合。`if` 先计算条件表达式，只从其正常出口进入可能的分支。缺少 else 的语句在条件可能为假时有一条 `Fall(Unit)` 路径。普通运行时布尔值不成为行参数。无法按已有信息排除的分支都要保留。

不可达子节点仍须通过普通类型、作用域、跳转合法性及显式契约检查。外层不合并这些节点的执行结果。例如不可达调用不能掩盖非法的回调传参，也不要求外层为这次不会发生的调用提供绑定。

### 5.3 表达式与调用

| 表达式或动作 | 局部规则 |
| --- | --- |
| 常量、普通局部读取 | `M = ∅`，产生 `Fall(v)`。值类型里的函数行随 `v` 传递 |
| 创建闭包、函数引用、声明局部函数 | 只计算立即执行的部分，如绑定引用的 receiver。正文另求摘要，执行声明本身不会调用正文 |
| 构造器、运算符、属性、委托、解构、插值和迭代 | 按实际选中的初始化、委派、访问器、适配器和隐式调用顺序组合 |
| 惰性初始化 | 在可能触发初始化或重抛先前失败的访问处计入初始化契约，含实际可能发生的初始化环异常 |
| `when`、短路、`?.`、`?:` | 顺序计算 subject、条件、模式提取和 guard。仅从对应正常出口进入后继测试、选中分支或右值。跳过右值的正常路径仍贡献结果 |
| `return e`、`throw e` | 先保留 `M(e)` 和 `abrupt(e)`。将每个 `g ⇒ Fall(v)` 改成 `g ⇒ Return(target, v)` 或 §6.1 的带条件异常出口 |
| `break`、`continue` | 产生对应目标的跳转，无正常值。跳转离开 try 时先经过 §6.3 的清理 |
| `ask`、`askOrNone`、`using` 和 `handle` | 依 §4 计算普通效应。载荷求值与正文分别保留各自的出口 |
| `try` 表达式或语句 | 先计算正文，再在各自的命中条件下分析 handler，最后合并清理出口，见 §6.2～6.3 |

对已选中的调用，令 `σ` 是普通类型实参和本次调用行变量的替换，`T′` 是代入后的静态结果类型。用 `mayReturn(T′)` 表示仅凭结果类型得到的上界。若 `T′` 为 `Nothing` 等已知没有正常值的类型，取 `false`，其余情况取 `true`。根据语言确定的调用方式选择发布行 `P` 和本次调用的正常返回条件 `N_call`。

| 调用方式 | `P` | `N_call` |
| --- | --- | --- |
| 直接确定实现，发布行来自正文推导，含开放行 | 实现的发布行 | `mayReturn(T′) ∧ normalize(σ(N_f))` |
| 直接调用显式封闭签名，或只能取得行上界的外部声明 | 声明的发布行 | `mayReturn(T′)` |
| 实现未直接确定的虚调用，包括有正文的开放成员、带默认实现的接口和按泛型上界分派 | 静态槽位的发布行 | `mayReturn(T′)` |
| 只保留普通函数类型的值 | 该类型的调用行 | `mayReturn(T′)` |

直接确定实现的依据包括普通非虚调用、final 实现以及按语言规则直接选择实现的 `super` 调用。对推导发布行的实现，`N_f` 来自 §5.5 或导入的签名。若它仍在递归分量中则保留依赖，不能将暂时缺少事实当作外部上界。`mayReturn(T′)` 是确定的布尔上界，不引入两个行条件的合取。`true` 只保留正常后继，不能据此删除异常出口。

`Fall(T′)` 是独立的值来源。`T′` 包括槽位的完整结果契约以及本次行替换。即使基类正文没有任何 `deliver`，也不能用它替换虚调用的 `Fall(T′)`。绑定和未绑定的方法引用在调用时仍按原槽位分派。对每个槽位的合法输入逐层验证覆写结果。例如槽位返回接受 `!E` 的函数而覆写返回只接受 `!F` 的函数时，要求 `E ⊆ F`，即使两个方法及返回函数的调用行分别相同也不能省略。

最后一步调用动作 `invoke` 单独计算。`normalize` 只做 §7.2 的精确变换。

```text
Q         = normalize(σ(P))
M(invoke) = Q − Θ
C(invoke) = raises(Q ∩ Θ) ∪ gate(N_call, {Fall(T′)})

S(call) = S(callee / receiver)
        ▷ S(arg₁) ▷ … ▷ S(argₘ)
        ▷ S(materialize₁) ▷ … ▷ S(materializeₙ)
        ▷ S(invoke)
```

1. 按[语言规范 §8.5.3](../specs/SCOOP-SPEC.md#853-求值顺序与调用处实例化)求值。函数值或显式接收者先求一次，再按源码顺序求显式实参，最后按形参声明顺序复用已求值的结果、构造 vararg 和求实际选用的默认值。没有的步骤省略。
2. `P`、可用的 `N_f`、参数和结果类型内部的行及默认值摘要共享一次替换。接收者、显式实参和默认值的求值都在 `invoke` 之前，不能用 `N_call` 或目标的 `emit` 限制它们。空行不能证明一定返回，含 `Throw<A>` 也不能证明一定抛出。结果类型内的潜在行只随正常值传出。
3. `consume(first(), throw A(), later())` 保留 `first()` 和可达的 `A()` 构造及抛出。`later()`、默认值和目标调用都没有执行。`throw makeA()` 中若操作数本身只能抛 `B`，则只有 `B` 逸出。
4. 默认表达式在声明处按独立节点推导，保存立即行、带条件的正常出口和正常值的潜在行，引用其已绑定的参数。`fun banner(id: String = ask<RequestId>()): String !{} = id` 的正文满足空行。`banner("manual")` 不需要绑定，`banner()` 要求 `RequestId`。产生函数的默认值还参加 §7.3 的实参约束。

[实现规范 §2.2](../specs/SCOOP-IMPL-SPEC.md#22-hir)及[现有值块处理](../../compiler/hir-lower/src/stmt/blocks.rs)会把某些表达式拆为有序前置语句和结果。表达式的摘要覆盖两部分，已移入前置语句的求值按实际位置只计算一次。`Unreachable` 自身没有出口，不能漏掉前面已经发生的转移，也不能凭它补一个异常。

#### 5.3.1 操作处的局部证明

在建立行方程前，依据已完成类型检查的 HIR 计算各操作入口的局部事实。事实只引用稳定值的绑定身份及确切的内建操作。真假分支分别细化，短路右侧带入左侧成立所需的事实。合流只保留所有正常前驱都成立的事实。提前 `return`、`throw` 等退出不向后续正常语句提供前驱。循环保留所有回边均成立的事实或退回保守输入。赋值、别名写入、调用和挂起会使可能改变的事实失效。无法证实稳定性时保留原陷阱。分析独立于尚未求解的函数行与正常返回摘要。

- 除数非零且满足相应操作的其余运行时前提时，可去掉该操作的算术陷阱。不能忽略有符号边界或其他检查。
- 同一固定长度数组的 `0L <= i && i < a.size` 证明 `a[i]` 安全。`a.size > 0L` 证明 `a[0L]` 安全。标准正向半开区间 `0L..<a.size` 的元素在循环体中满足同样边界。可变长度容器、重载比较、其他数组和包含右端点的区间不能直接沿用该证明。
- 已选目标为内建 `Array` 或 `MutableArray` 的标准长度读取和直接下标操作时，适用同一边界规则，包括标准库中直接包装内建读写的 `get` 和 `set`。接收者、下标和右值仍分别求值。接口视图和自定义重载保留自己的行。循环中的下标证明不改变求值范围、创建迭代器或调用 `Iterator.next` 的契约。
- 对同一稳定值已确定 `Some` 分支或已成功通过类型检查时，允许消除对应解包或强转的隐式异常。不能从块行整体减掉同类异常，操作数求值、其他操作、显式抛出仍各自计入。catch、finally 和条件发射依据筛选后的实际出口计算。
- `Option<T>` 的变体模式、标准 `isSome` / `isNone` 读取，以及编译器派生的同类型选项与 `None` 的比较，都能判定外层变体。嵌套选项的内层仍需单独证明。普通成员、扩展属性和用户重载的相等运算不能建立这种事实。
- 结构成员约束和已确定的直接实现保留实际行，泛型打印不应无条件引入 `Throw<Throwable>`。虚调用仍使用槽位契约。参数化工厂的回调负位置可从已确定的普通类型实参和声明视图取值，所有传入值仍须在调用点复查。
- 后续可研究 `requirePositive` 等函数正常返回提供的事实。当前不引入通用后置条件语法、不借助 SMT，也不在下层重做推导。

### 5.4 块与循环

空块的结果为 `(∅, {Fall(Unit)})`。非空块从左到右累积前缀的结果，再接上尾值表达式。每一步从前缀的正常出口取得下一条语句的入口条件。组合位置由已绑定的块、分支和求值顺序确定，不能为了化简 `gate` 任意重排或重新结合。即使精确语义相同，重新分组也可能改变 §7.6 的放宽结果。

```text
S(block) = S(stmt₁) ▷ … ▷ S(stmtₙ) ▷ S(tail)
R(block) = M(block) ∪ exceptions(C(block))
```

语句块在正常末尾取 `Unit`，值块从实际到达的正常前驱取值。最后一步没有正常后继时，不制造 `Unit` 或临时结果。局部声明的初始化、赋值目标和右侧、模式绑定及隐式调用都在所属语句中按实际顺序组合。嵌套块先完成自己的捕获、清理或绑定处理，再把结果交给父块。

循环把出口连回对应的条件或迭代入口，按 §7.5 对回边求不动点。合并所有可达求值的 `M`，即使循环没有出口也保留这些效应。按[语言规范 §8.7](../specs/SCOOP-SPEC.md#87-循环控制)处理目标。

- `while` 从条件进入，`do/while` 先进入正文。可能为假的条件出口和本循环的 `g ⇒ Break(loop)` 分别贡献各自条件下的 `Fall(Unit)`。`g ⇒ Continue(loop)` 带着 `g` 连回完整的条件求值，包括前置语句。
- `for` 的源表达式在进入本循环控制区之前求值，`iterator()` 只调用一次。每轮及 `continue` 带相应条件进入下一次 `next()`，`None` 给出正常出口，`Some` 才进入绑定及正文。
- 只消费以本循环为目标且经过内层清理后仍存在的跳转。外层跳转、`Return` 和 `Raise` 带原有条件向外传。每个入口合并初始边和回边的条件，直到稳定。`while (true)` 若唯一出口是条件为 `g` 的 `break`，循环的正常出口条件就是 `g`。

### 5.5 函数边界与返回值

每个函数、局部函数、lambda、匿名函数、构造器和访问器单独推导。表达式体从根表达式取结果，块体从根块取结果。初始化单元同样从自己的根节点计算，默认表达式按 §5.3 在使用处生效。对有正文的函数 `f` 有

```text
B_f = using(f) ∪ M(body_f) ∪ exceptions(C(body_f))
    = using(f) ∪ R(body_f)

P_f = B_f        （省略行）
    = D ∪ B_f    （开放行，D 为显式部分）
    = D          （封闭行，须证明 B_f ⊆ D）
```

`using(f)` 是入口读取需要的标签集合，在用户正文外执行。正文的 catch 或内部同键绑定无法消除它。按 §3.2 再检查 `P_f` 上的禁止项。函数只接收以自己为目标的 `Return`，合法函数边界没有悬空的循环跳转。

#### 5.5.1 正常返回与虚调用

正常完成的尾值和返回动作在清理之后才交付。记 `deliver(f)` 为根节点中交付合法尾值的 `g ⇒ Fall(v)` 和指向本函数的 `g ⇒ Return(f, v)` 所给出的全部 `(g, v)`。保留每个值自己的条件，再计算

```text
N_f = mayReturn(resultType(f)) ∧ ⋁_{(g, v) ∈ deliver(f)} g
```

没有正常交付时取 `false`。`N_f` 和 `P_f` 分别描述可能正常返回和可能产生的行为。`P_f = ∅` 的函数可以正常返回，也可以永不返回。直接确定且从正文推导发布行时，调用处使用 `N_f`，见 §5.3。普通函数类型和开放分派槽位均不承诺某个具体正文的 `N_f`。签名不传播函数内部的跳转目标。

以下使用 §6.5.2 的 `returnOnA`。回调返回 `Nothing`，只有捕获 `A` 才能正常结束。`A`、`B`、`C` 是互不相交的 final 异常，构造行为空。

```scoop
open class Base {
    public open fun step(block: () -> Nothing) { returnOnA(block) }
}

class Child : Base() {
    public override fun step(block: () -> Nothing) { Unit }
}

fun through(receiver: Base) forbids {Throw<C>} {
    receiver.step { throw B() }
    throw C()
}
```

令 `a = {Throw<A>}`。基类正文有 `P_base(E) = E − a`、`N_base(E) = hits(E, a)`。覆写的 `P_child(E) = ∅` 满足槽位上界，`N_child(E) = true`。传入只抛 `B` 的回调时，基类正文不能正常完成，覆写却直接返回。`through(Child())` 会抛 `C`。因此通过 `Base` 调用要取 `N_call = true`，在 `through` 报告违反禁止项。第一版不向槽位发布更窄的正常条件，那需要每个实现对所有合法输入另外满足 `N_impl ⇒ N_slot`。

#### 5.5.2 带条件交付的函数值

函数值自身的潜在调用行不会因交付而进入 `B_f`。对结果中的协变位置，令 `L(v)` 为该位置的行为上界。按 §7.2.4 组合各来源的 `gate(g, L(v))` 并取并集。只有所带结果相同的来源可先合并条件。不能先把所有来源的条件并成 `N_f`，再用它限制每个不同的值。

```scoop
fun replacement(): () -> Unit {
    try {
        return { Unit }
    } finally {
        return { throw B() }
    }
}
```

每条返回语句都要满足显式类型约束。推导省略的潜在行时，只汇合经过清理后能交付的值。本例调用 `replacement()` 的行是 `∅`，返回函数的调用行是 `{Throw<B>}`。创建闭包时没有执行其正文。清理中的返回覆盖了原返回值。

对逆变位置，先保留可能交付的来源，再对共同许可求交。设 `V` 为稳定后存在合法行实参使交付条件成立的所有值来源，`Accept(v)` 为该位置在来源 `v` 上的许可。在定义处不能排除的来源都进入 `V`。当 `V` 非空时，共同许可 `D` 必须满足

```text
对每个 v ∈ V，D ⊆ Accept(v)
可表示时推导 D = ⋂_{v ∈ V} Accept(v)
```

交集按相同的外层行参数计算。第一版不根据各条返回路径的条件临时放宽许可。固定集合的交可按 §7.2.2 过滤。若能证明某个来源的许可包含于其余所有许可，直接取它即可。若交集无法精确归约到 §7.2.1，例如两个不受限的独立行参数 `E ∩ F`，要求显式目标并逐一证明。不能用单元素输入上的结果拼出一个声称等于交集的行。对不变位置再证明反向包含。空的 `deliver(f)` 不产生正常值。需要结果契约时仍按显式类型和 §5.6 的省略规则处理。

沿用 §3.3 的 `skip` 和 `invokeNow`。前者接受可能抛 `B` 的回调但不会调用它，后者只接受空行回调并立即调用。

```scoop
fun selectCallback(flag: Boolean, stop: () -> Nothing): (() -> Unit) -> Unit {
    if (flag) return ::skip
    try {
        stop()
    } catch (_: A) {
        return ::invokeNow
    }
}

fun useSelected() {
    val k = selectCallback(false) { throw A() }
    k { throw B() }
}
```

两种返回函数自身的调用行均为空。`::skip` 是可能来源，`::invokeNow` 还带有 `hits(E, a)`，其中 `E` 为 `stop` 的行。定义处两者都可能交付，共同回调许可为 `{Throw<B>} ∩ ∅ = ∅`。在 `k` 的实参处报错。若只看到第一条返回时就接受实参，随后新增的返回路径将使这次调用实际抛出 `B`。

§7.5 只让来源、条件和协变行为随迭代增长。逆变许可可能收紧，不变要求也可能被新来源打破。依赖它们的检查须使用最终共同契约。若推导该契约和使用它推导来源形成不能分离的环，要求在相应类型位置给出显式契约，再独立验证各来源。

**许可之间独立成环也适用这一规则。** 正向闭包后保留每条交付边的来源、类型位置和行替换。在确定共同许可时，先沿这些边归约到已知的值来源。恒等转发不增加许可限制。对 `D(E) = E ∩ D(E)` 取实际来源的最大共同许可 `E`。若没有可交付的值，适用上面的空来源规则。若消去恒等转发后仍有未定的逆变或不变依赖环，第一版要求显式契约，再对所有边复查，不能从空行开始迭代许可。

同步求解时，第一阶段只发布协变行为和交付来源。逆变槽暂取交的单位元 Ω，不能用这个暂值批准调用。第二阶段固定来源，沿每条交付边传播真实限制，每轮读同一份上轮摘要。若分量有 n 个节点，任一不重复访问节点的来源路径最多经过 n 个节点。经过这些传播后再检查一轮，仍引入新限制意味着有非恒等的循环依赖，须给出嵌套契约。这个判据只用于来源已经固定的许可传播。正向闭包不设迭代次数限制。

例如一条递归返回边把 `(E,F)` 替换成 `(F,∅)`，另一条返回接受 `!E` 的函数。完整检查要求 `D(E,F) ⊆ E` 和 `D(E,F) ⊆ D(F,∅)`，因而 `D(E,F) ⊆ D(F,∅) ⊆ D(∅,∅) ⊆ ∅`。显式写出空许可可以通过。若同样的行位于可写的 `Cell` 类型实参中，就必须证明相等。即使立即行与正常出口都没变，仍须保留这些替换并检查每一条返回边。

同一来源在不同轮次的近似值不代表两个可同时观测的别名。例如被闭包捕获的回调数组，第一轮元素的返回值还在底部，下一轮才得到回调的异常行。只把跨正文实际读取的捕获加入方程。对同一交付边上的同一不变位置，按元素的读方向累积正向事实，在第二阶段确定参数许可，收敛后用最终方程双向检查该位置。不能在更新近似值时就强求前后轮相等。不同赋值、分支或返回来源的合流始终保留不变位置的相等义务，不能以读上界替代写契约。

### 5.6 何时自动产生行参数

- 有正文的具名函数，每个省略效果的直接函数值形参获得独立的新行参数。`forbids` 可给它增加缺席约束。只有调用、转交或返回该值时，行才进入对应位置。回调形参即使从未执行也要检查显式参数契约。
- 函数返回值、局部不可变值、lambda 和匿名函数省略行时，保留正文推导的函数行及其与输入的关系。返回 `block` 与调用 `block()` 的结果不同。普通泛型 `identity<T>` 在 `T` 为函数类型时保持该静态类型携带的行，不为行生成新的机器实例。
- 需要在多个形参、返回值和条件中命名同一行时显式声明 `effect E`。一次调用复用同一个替换，另一次调用重新实例化。命名函数的行参数只在声明边界量化。普通可变局部和字段不做隐式多态泛化。由初始化式推断类型的只读存储属性保留初始化式交付的单态函数行。跨 Cone 访问时由 getter 发布，不允许将构造器私有的行变量暴露给读取者。
- 除 §5.7 的实例、关联行和封闭写入外，抽象成员、外部声明、可写位置和无法从来源推导的嵌套函数类型中，未写的行按 `Ω` 处理。写了 `forbids F` 则为 `Ω − F`。需要保存更精确关系时，应给出可验证的显式行或传递已知类型。无正文的高阶 API 要明确发布输入和输出的行关系。
- `MutableArray<T>(n) { … }` 显式给定元素类型时，先检查初始化结果能写入 `T`，再按 `T` 固定读写契约。例如 `Callback` 是省略行的函数类型别名时，`MutableArray<Callback?>(n) { _ -> None }` 的初值没有回调，后续仍可写入 `Some(callback)`，读取的回调按 `Ω` 检查。初值缺少载荷不能让两个不同的可写契约互相赋值。
- 取得多态函数引用时按期望函数类型实例化。若缺少确定所需的输入行，保留可由直接声明引用继续实例化的签名，存入普通单态函数位置前须有确定且兼容的实例。不得在同一可写槽的不同读取中重新选择互相矛盾的行。

```scoop
fun <T> evaluate(block: () -> T): T = block()
fun <T> defer(block: () -> T): () -> T = { block() }
fun <T> ignore(block: () -> T): Unit = Unit
```

```text
evaluate   ∀T,E. (() -> T !E) -> T !E
defer      ∀T,E. (() -> T !E) -> (() -> T !E) !{}
ignore     ∀T,E. (() -> T !E) -> Unit !{}
```

例如 `ignore(makeCallback())` 仍会执行 `makeCallback()`。它不承担所得回调将来执行时才产生的效果。

### 5.7 随值传递的效应

省略普通类型和只省略效应后缀的直接函数值 `val` 使用同一初始化式规则。显式上界、禁止项和别名内的契约继续逐一检查。求值产出一个闭包与将来调用闭包分开计算。捕获的值、返回结果、只读属性和绑定方法引用保留能在其声明作用域中表达的关系。

```scoop
interface Reader { public fun read(): String }
class Loader(val reader: Reader) {
    fun load(): String = reader.read()
}
class Button(val action: () -> Unit) {
    fun click() = action()
}
fun makeButton(action: () -> Unit): Button = Button(action)
fun load(reader: Reader): String = reader.read()
```

1. 普通接口的无正文、无效应后缀、没有高阶行关系的抽象方法有独立的关联行。通过静态槽位调用时，代入接收者在该槽位上的行。具体值转换为接口时，按 HIR 已确定的实现关系取目标的发布契约。还可能覆写的目标采用允许后续覆写的上界。接口向父接口投影按声明的槽位关系进行。多条来源取并。不能从恰好已链接的实现列表推断上界。显式上界、带禁止项的槽位、默认实现和显式行多态方法保留 §3.3 的规则。未标注的高阶方法不能凭空得到输入与输出的关系。
2. 主构造器保存的只读回调和带关联行的只读参数，按每个实例的输入独立绑定。构造器的立即行不含尚未执行的回调。实例方法和读取属性的结果允许引用接收者提供的行。上例 `load`、`Loader.load` 和 `Button.click` 分别传播对应输入的行，`makeButton` 把输入行带入返回值。每个参数、每次构造和调用均独立实例化。不能把构造器局部的自由变量作为 getter 的自由变量发布。
3. 每个被精化的名义声明有固定的、按声明位置排列的正向行。签名中的普通形参可以为这些位置引入新的行变量。合流按同一位置取并，未知位置用允许的最大行。可写别名仍须双向成立。经擦除或无法静态追溯来源时不得把未知当作空行。递归的名义存储展开到再次出现同一声明前停止，未知边按上界处理，不在求解轮次中增加新的类型层级。
4. 仅对能枚举全部写入的私有直接回调存储推导共同契约。初始化和每个赋值都是独立来源，令 `Wᵢ` 为各写入的潜在行，要求 `Wᵢ ⊆ S`，读取取 `S = ⋃ Wᵢ`。可选回调的 `None` 不贡献调用行。读取依赖所有写入者，即使写入者在另一递归分量或定义在读取之后。跨调用不能沿用最近一次写入来收窄。外部可写、共享擦除位置、未定逆变及无法表达的自由变量按 §3.4 和 §5.6 检查。
5. 实例回调直接传给已知固定上界 `U` 的形参时，可向构造输入传回约束 `E ⊆ U`。多个位置取交，传入的实际行仍分别作为正向来源。只对可识别的直接来源使用这一规则，不从期望返回行、条件发射、未知虚调用或逆变位置反推。固定上界先确定，再求正向闭包并复查全部使用和写入。没有证据时不得从空近似值批准调用。

例如 `a: Reader` 来自空行的内存实现，`b: Reader` 来自发布 `!{Blocking}` 的磁盘实现，`load(a)` 和 `load(b)` 分别得到空行与 `{Blocking}`。若 `Reader.read` 显式声明 `!{Blocking}`，两者都必须按该上界调用。任何通过槽位的调用都保留按结果类型确定的正常出口，不能借关联行继承某一实现不返回的结论。

这些精化只存在于 HIR 契约中，跨 Cone 保存输入、结果和接收者的对应位置。实例行不改变普通类型身份、布局、重载、单态化或运行时分派。

## 6. Throw 与异常边界

### 6.1 异常家族与抛出

`Throw<T>` 表示动态类型能被 `catch (e: T)` 匹配的全部语言异常。`Throw<Child> ⊆ Throw<Parent>`。`Θ` 包含直接继承 `Throwable` 的类型，`Throw<Exception>` 不覆盖这些类型中的非 `Exception` 成员。开放家族保留未来子类。下文用 `A`、`B` 表示互不相交的具体异常，除非另有说明，构造行为空。

匹配以[语言规范 §11.7](../specs/SCOOP-SPEC.md#117-异常)的普通动态类型和派生关系为准。只擦除 §3.1 中的行信息。`Failure<Int>` 和 `Failure<String>` 仍是不同应用。相交、相减、判断 catch 遮蔽和运行时匹配必须使用同一种身份。依赖泛型参数且无法证明互斥时保留可能的匹配，差集保持符号形式。

```scoop
class Packet<T>(val payload: T) : Throwable()

fun unpack() !{} {
    val f: () -> Unit !{Throw<B>} = { throw B() }
    try {
        throw Packet<() -> Unit !{Throw<B>}>(f)
    } catch (p: Packet<() -> Unit !{}>) {
        val work = p.payload
        work()
    }
}
```

两个 `Packet` 的运行时应用相同。此 catch 能命中，但 §3.4 禁止把 `p.payload` 当成空行函数。诊断落在不安全的绑定上，不能把该分支视为不可达。`Throw<Packet<…>>` 仅给出匹配范围，本身不证明载荷的行。只匹配类型且不取得对象的 `catch (_: …)` 不产生这种精化。声明中固定为 `!{}` 的字段由所有写入点保证，仍可保留该契约。

对操作数能正常产生的异常值 `v`，记 `family(v)` 为其可能动态类型集合。`throw e` 的规则为

```text
M(throw e) = M(e)
C(throw e) = abrupt(e) ∪ ⋃_{g ⇒ Fall(v) ∈ C(e)} raises(gate(g, family(v)))
```

- 对已知的确切构造使用单个动态类型。即使类型允许派生，也不把该对象视作任意子类的实例。只知道静态上界时使用整个家族。未改变的 catch 绑定按 §6.2 保留命中集合。已丢失来源时不能仅用当前 Cone 的已知子类缩小上界。
- `!!`、可能失败的 `as`、整数除零、受检下标访问等分别可能引入 `UnwrapException`、`ClassCastException`、`ArithmeticException`、`IndexOutOfBoundsException`。在前序求值正常到达该操作时加入相应异常出口。可用前端已知事实排除不可能路径，不依赖优化级别或后端。
- 取消、清理和程序错误中的普通 `Throwable` 都参与推导。trap、`exit`、外部信号和 runtime fatal 本身没有可捕获的异常，也不会触发语言清理。死循环保留已经发生的普通效应，没有额外的退出动作。`Nothing` 仅说明没有正常结果。文档 `@throws` 不作为推导输入。
- `ask<A>()` 的静态义务是 `A`。在满足契约的调用中无需附加 `Throw<MissingContextException>`。动态缺失兜底见 §8.3。源码主动抛出该异常仍按普通 `throw` 处理。

普通整数除法和求余在除数可能为零时计入 `Throw<ArithmeticException>`。HIR 已确定除数是非零整数字面量时可以排除此出口，求值操作数的行为仍然保留。该精化不改变运行时指令或 NoGC 分类。

### 6.2 按顺序捕获与重抛

先计算 try 正文块 `T`。只把它的异常出口送入 catch 链。令 `Hᵢ` 为第 `i` 个捕获类型对应的家族，`Bᵢ` 为该 handler 的正文。每次匹配得到两个不同的信息。`hitᵢ` 是这次实际可能接收的异常集合，`gᵢ` 是 handler 的进入条件。

```text
X₀   = X(T)
hitᵢ = Xᵢ₋₁ ∩ Hᵢ
gᵢ   = hits(Xᵢ₋₁, Hᵢ)
Xᵢ   = Xᵢ₋₁ − Hᵢ

M₀ = M(T) ∪ ⋃ᵢ gate(gᵢ, M(Bᵢ))
P  = nonRaise(C(T)) ∪ raises(Xₙ) ∪ ⋃ᵢ gate(gᵢ, C(Bᵢ))
```

`nonRaise` 只移除异常出口，保留带条件的正常值、返回及循环跳转。`P` 是即将离开 try/catch 的全部动作。没有 catch 时直接取正文结果。没有 finally 时，整个节点的结果为 `(M₀, P)`。

- 每个 handler 在假定已进入的环境下计算，捕获变量绑定到 `hitᵢ`。`gᵢ` 限制该块的普通效应和所有出口。已知不能命中时不合并执行结果。泛型行可能命中时保留条件。重复和被遮蔽的 catch 仍按语言规则报错。
- 只有 `Xᵢ` 进入下一次匹配。handler 的新异常、返回和跳转直接进入 `P`。兄弟 catch 无法消除 handler 自己抛出的异常。若 `Timeout` 是 `IOException` 的子类，先捕获 `Timeout` 后，下一条 `IOException` 的进入条件只测试剩余家族。
- 对未改变捕获变量的直接 `throw e`，建方程时统一使用命中集合 `hitᵢ` 表示原样重抛。利用 `gate(gᵢ, hitᵢ) = hitᵢ`，该重抛项不再与自己的 catch 入口逐来源配对。即使位于递归分量中也在建图时确定此规则。保留外层顺序、分支和清理的限制，以及 handler 中其他动作的进入条件。若先吞掉 `Timeout`，再捕获并原样重抛 `IOException`，结果为 `X₀ − {Throw<Timeout>}`。重新构造包装对象按新异常计算。

```scoop
fun <T> readOrNone(block: () -> T): T? {
    try {
        return Some(block())
    } catch (_: IOException) {
        return None
    }
}
```

设 `IOException` 为示例库的异常类型。上例推导为 `∀T,E. (() -> T !E) -> T? !(E - {Throw<IOException>})`。传入同时阻塞、访问文件并可能解码失败的回调后，`Blocking`、`IO` 和无关的解码异常仍在。

### 6.3 finally 如何覆盖控制转移

有 finally 时，`P` 中每个待离开当前区域的动作在实际执行中都要先运行一次清理块 `F`。推导时按本层清理合并入口，令 `enter` 为能进入清理的条件，`resume` 为已进入清理后能正常结束的条件。`S(F)` 在假定已经进入清理的环境中计算。

```text
enter  = reach(P)
resume = falls(F)
M = M₀ ∪ gate(enter, M(F))
C = gate(resume, P) ∪ gate(enter, abrupt(F))
R = M ∪ exceptions(C)
```

`C` 公式第一项中的 `P` 已携带每个旧动作自己的条件。恢复旧动作使用外层条件 `resume`。旧动作 `g ⇒ p` 精确地在 `resume ∧ g` 下恢复，旧异常集合 `X` 在 `gate(resume, X)` 下恢复。产生新动作和普通需求使用外层条件 `enter`。清理的新动作 `h ⇒ q` 精确地在 `enter ∧ h` 下传出。先汇集本层入口再对清理结果施加限制，不能按任意的旧动作分组分别放宽后再合并。

这些都是可能性条件。即使某个新动作可能发生，仍然可能存在正常恢复的另一条路径。计算时不使用“没有发生新动作”作为恢复条件。合取按 §7.2.4 处理，清理结果中的返回值和循环目标仍要保留。

| 清理情况 | 对原动作的处理 |
| --- | --- |
| `P` 为空 | 没有清理入口。保留 `M₀`，不凭空加入清理代码的效应 |
| 清理正常完成 | 丢弃清理块自己的正常值，恢复 `p`，包括原返回值、原跳转目标或原异常 |
| 新动作实际离开清理 | 新的 `Return`、`Break`、`Continue` 或 `Raise` 替换这条路径上的 `p`。只再执行尚未经过的外层清理 |
| 清理有多个可能分支 | 能正常结束的分支恢复 `p`。其余分支产生各自的出口，不能全局删除原异常 |
| 清理内部捕获或局部跳转 | 内层 catch 捕获完的异常、只跳出内部循环的 `break` 已在清理块内处理。按清理块最终出口判断 |
| 清理永不返回、退出进程或挂起 | 永不返回和进程退出不恢复原动作。挂起期间保存原动作，恢复后继续计算清理结果 |

`finally { return makeValue() }` 中若 `makeValue()` 抛出 `B`，替换原动作的是 `Raise({Throw<B>})`。清理不会抹掉此前发生的普通效应，也无法撤销已经提交给其他任务的失败。嵌套清理由内向外应用同一规则。

[资源库的 use](../../sysroot/src/scoop.core/src/resources.scoop) 通过普通 try/catch 组合两次失败。正文和清理同时失败时，外层收到 `ResourceUseException`。单独失败按实际重抛处理。分析该库的正文或已发布契约即可，不将 `use` 展开成简单的 finally。

### 6.4 逐节点验算

设 `maybe` 的调用行是 `{IO, Throw<A>}`，可能正常返回 `Unit`。`B()` 的构造行为空。

```scoop
fun mix(fail: Boolean) {
    try {
        maybe(fail)
        while (true) {}
    } finally {
        throw B()
    }
}
```

| 节点 | 普通部分 `M` | 出口 `C` | 立即行 `R` |
| --- | --- | --- | --- |
| `fail` | `∅` | `Fall(Boolean)` | `∅` |
| `maybe(fail)` | `{IO}` | `Fall(Unit)`、`Raise({Throw<A>})` | `{IO, Throw<A>}` |
| `true` 与循环体空块 | 各为 `∅` | 各自正常完成 | 各为 `∅` |
| 整个 `while` | `∅` | `∅` | `∅` |
| try 正文块 | `{IO}` | `Raise({Throw<A>})` | `{IO, Throw<A>}` |
| `B()` | `∅` | `Fall(B)` | `∅` |
| `throw B()` 及 finally 块 | `∅` | `Raise({Throw<B>})` | `{Throw<B>}` |
| 整个 try/finally 及函数体块 | `{IO}` | `Raise({Throw<B>})` | `{IO, Throw<B>}` |

`maybe` 正常返回时执行死循环，只有抛 `A` 的路径进入清理。清理改抛 `B`，所以 `P_mix = {IO, Throw<B>}`。若删掉 `maybe(fail)`，整个 try 没有清理入口，函数行变成 `∅`。可见既不能只问表达式能否正常完成，也不能无条件把 finally 的行加进去。

### 6.5 泛型 catch 的条件效应

#### 6.5.1 将异常 A 转换为 B

```scoop
fun translate(block: () -> Unit) {
    try {
        block()
    } catch (_: A) {
        throw B()
    }
}

fun wrapper(block: () -> Unit) {
    translate(block)
}
```

设 `E` 为回调行，`a = {Throw<A>}`，`b = {Throw<B>}`。这里 `A`、`B` 是互不相交的 final 异常。`block()` 的普通部分是 `E − Θ`，异常部分是 `E ∩ Θ`，还可能正常完成。catch 只在 `hits(E, a)` 下执行，`throw B()` 在该条件下贡献 `b`。由此得到两个函数的发布行。

```text
P_translate(E) = (E − a) ∪ emit(E, a, b)
P_wrapper(E)   = P_translate(E)
```

| 回调行 `E` | 未匹配部分 | handler 贡献 | 调用行 |
| --- | --- | --- | --- |
| `∅`，例如 `translate { Unit }` | `∅` | `∅` | `∅` |
| `a` | `∅` | `b` | `b` |
| `{IO}` | `{IO}` | `∅` | `{IO}` |
| `{IO, Throw<A>, Throw<C>}` | `{IO, Throw<C>}` | `b` | `{IO, Throw<B>, Throw<C>}` |
| `b` | `b` | `∅` | `b` |

因此 `translate { Unit }` 和 `wrapper { Unit }` 都满足 `!{}`。如果 handler 改成读取 `CurrentUser` 后正常结束，新增项为 `emit(E, a, {CurrentUser})`。外层 `handle(CurrentUser(user))` 只过滤相应输出，不能删除产生该需求的输入条件所关联的其他效果。

#### 6.5.2 条件沿正常出口到达后继

```scoop
fun returnOnA(block: () -> Nothing) {
    try {
        block()
    } catch (_: A) {
        return
    }
}

fun after(block: () -> Nothing) {
    returnOnA(block)
    throw B()
}
```

`block()` 没有正常值。catch 本身的立即行为空，但它产生 `hits(E, a) ⇒ Return(returnOnA, Unit)`。到达函数边界后，这项变为正常返回条件。直接调用时，这个条件限制调用表达式的 `Fall` 出口。

```text
P_returnOnA(E) = E − a
N_returnOnA(E) = hits(E, a)
falls(returnOnA(block)) = hits(E, a)
P_after(E) = (E − a) ∪ emit(E, a, b)
```

若把 `return` 改为 `Unit` 并把后继直接放在同一函数的 try/catch 之后，`Fall` 上的条件得到相同的结果。若在恒真循环中改成跳出本循环的 `break`，这个条件转移到循环的正常出口。`continue` 只把条件带回迭代入口。

#### 6.5.3 条件沿清理恢复原异常

```scoop
fun restore(block: () -> Nothing) {
    try {
        throw B()
    } finally {
        try {
            block()
        } catch (_: A) {
            Unit
        }
    }
}
```

这里 `enter = true`，`resume = hits(E, a)`。清理自己的未处理效应为 `E − a`。只有内部 catch 正常完成时才能恢复旧 `B`，故 `P_restore(E) = (E − a) ∪ emit(E, a, b)`。行为空且没有正常结果的回调不会恢复 `B`。将回调的返回类型换成 `Unit` 后，它本身可能正常完成，旧 `B` 就必须无条件保留在上界中。

反过来，`try { block() } finally { throw B() }` 的 `block` 若返回 `Nothing`，只能由异常进入清理。此时 `enter = hits(E, Θ)`，`resume = false`，推导出的行是 `(E − Θ) ∪ emit(E, Θ, b)`。`E` 只有 `IO` 时不产生 `B`，已经发生的 `IO` 仍然保留。

#### 6.5.4 恢复旧异常需要两次命中

令 `returnOnB` 与 §6.5.2 的 `returnOnA` 结构相同，只把捕获类型换成 `B`。

```scoop
fun both(block: () -> Nothing) {
    try {
        returnOnA(block)
        throw C()
    } finally {
        returnOnB(block)
    }
}
```

只考察显式 `throw C()` 的贡献。令 `p = hits(E, a)`、`q = hits(E, b)`、`c = {Throw<C>}`。旧 `C` 带条件 `p`，清理的 `resume` 为 `q`。精确恢复需要 `q ∧ p`。两者互不蕴含，按 §7.6 保留内层条件 `p`，得到 `emit(E, a, c)`。清理自己抛出的异常另按 `enter` 计算。

同一回调第一次抛 `A`、第二次抛 `B` 时，两个 catch 分别命中，`C` 确实逸出。若两次都抛 `A`，清理会以 `A` 覆盖 `C`。此时上界还含 `C`，但必须同时保留清理产生的 `A`。

### 6.6 任务、回调与跨挂起交付

`Throw` 描述调用者能在**这个求值点**捕获的异常。存入任务、Job、continuation 或普通字段的异常对象是值。每个能把失败重新抛给用户代码的操作都要独立计算异常出口。仅在创建任务时把回调的整行并入，无法覆盖之后的交付。

第一版在交付点使用实现和类型契约能证明的上界。若失败只剩 `Throwable` 类型，或公开的恢复入口允许传入任意异常，交付点就要有 `Throw<Throwable>`。这可能要求调用者处理更宽的家族。没有跨任意共享存储恢复精确来源的假设，也不在行中引入任务身份。

| 操作 | 计入行的位置 |
| --- | --- |
| 直接调用挂起函数 | 同步完成或挂起后恢复都在原调用点产生正常值或异常。挂起本身不执行清理，不意味着 `Blocking` 或取消 |
| `suspendCoroutine` | 登记代码的普通效应在登记时发生。尚未完成就抛出、同步恢复失败和稍后恢复失败均在原挂起点处理。同步完成后登记又抛出按协议产生 `IllegalStateException` |
| `resumeWithException(e)` | 在恢复者处计算接收者、`e` 和恢复操作自身的异常，如重复完成。传入异常对象本身不等于在恢复者处抛出它 |
| `launch`、`async` | 启动处计入直接失败及快照提供的绑定需求。子任务的非取消失败由实际所属 Job 记录，不能用包围启动语句的 catch 消除 |
| `await`、`join` | 前者取得结果时可重抛目标失败。后者只等完成。两者都要考虑各自实际可能发生的等待者取消 |
| `coroutineScope` | 在作用域收尾交付其实际拥有的失败。未等待的子任务也可能使这里失败。按接收者和父子关系确定归属，不能按最近的词法块猜测 |
| 已存储的事件回调、托管回调 | 注册时检查回调类型和实际快照需求。普通闭包不自动捕获动态绑定。`foreignCallback` 在注册处传播闭包行减去 `Throw<Throwable>` 后的行为，trampoline 把异常转为状态，已知该来源的原生入口不再传播同一行。普通事件回调仍由执行入口负责调用行、失败处理或状态交付 |
| completion | 同步通知自身抛出时按调用路径传播。排队通知自身抛出会走未捕获终止路径，须在执行入口检查，其义务不能由注册处的 catch 解除 |

```scoop
suspend fun testScope() {
    coroutineScope {
        val owner = this
        try {
            val child = owner.async<Unit> suspend { throw A() }
            child.await()
        } catch (_: Throwable) {
            Unit
        }
    }
}
```

设 `A` 为非取消失败。内层 catch 处理它所保护的调用，包括 `await` 交付的失败。`coroutineScope` 仍可能在此后抛出 `A`。若只有宽上界，`testScope` 发布的异常部分包含 `Throw<Throwable>`。去掉 `await` 也不能删除作用域出口。见[现有行为测试](../../sysroot/src/scoop.core/consumer-tests/tests/structured/boundary/propagation.scoop)及[语言规范 §11.9.1](../specs/SCOOP-SPEC.md#1191-结构化并发)。

另一个例子是 `suspendCoroutine<Unit> { k -> cell.saved = Some(k) }`。登记闭包自身可以没有 `Throw<A>`。若别处取出 `k` 并执行 `k.resumeWithException(A())`，原挂起点仍能进入 `catch (_: A)`。不能从登记闭包的空行推断恢复成功。

这些关系由已绑定的原语契约与普通库实现、签名表达。若任务入口确实捕获回调的全部失败并保存，回调行 `E` 中尚需启动处承担的普通部分可以用 `E - {Throw<Throwable>}` 表示，另加启动动作自身的行。只有证明实际执行处已处理异常，才能通过 §3.2 的正文检查。仅写差集不能让异常消失。

[现有阻塞任务](../../sysroot/src/scoop.core/platform/native/coroutine_blocking.scoop)在工作线程捕获异常并借 continuation 交付。`handle(Blocking)` 只作用于工作块。投递、等待和恢复自身的行为另外计算。若在恢复处只能证明 `Throw<Throwable>`，§4.1 所说的 `S` 必须覆盖该上界。普通的 `!{..E, ..}` 不能缩小它。`withExecutor` 自身不保证目标适宜阻塞。

挂起中的清理及待转移的值遵守[语言规范 §8.2](../specs/SCOOP-SPEC.md#82-suspend-函数)。恢复失败从原挂起点进入 §6.2～6.3 的处理。只有实际可取消的操作才加入相应异常。登记、调度与排队通知见[§11.9](../specs/SCOOP-SPEC.md#119-协程原语)及[§11.9.3](../specs/SCOOP-SPEC.md#1193-executor驱动与阻塞任务)。无正文的边界必须给出足够的契约或采用未知上界，编译器不按普通库函数名推断特殊行为。

### 6.7 默认检查与严格检查

按输出类型选定入口后检查稳定行。**可执行程序的 `main` 正常推导和发布，native app DLL 的 `appInit` 仍隐式要求 `!{}`。** 普通库同名函数不接受入口检查。显式行上界、`!{}` 及 `forbids` 都是严格义务，违反时报告错误，入口策略不能豁免它们。

对实际 `main` 的发布行取可能上界。无载荷行为标记可到达根，仍保留在行中，调用方和回调仍能禁止它。未消除的 required 标记或必需绑定报 `E1134`。只要标记范围中可能有未知的 required 声明就拒绝，不能枚举当前已见标记作穷尽判断。有限正集合可逐项按声明身份检查，开放补集、全标记域和不能证明排除了必需项的未知行均不满足义务。异常与标记分开判定。所有可能逸出的 `Throw`（含隐式陷阱、清理失败和取消）合并为一条 `W1130`。沿可用路径按来源对异常分组，已经说明的异常不再重复报告。项目可在 `Cone.toml` 的 `[diagnostics]` 设 `unhandled-throw = "error"` 将此告警提升为错误，默认为 `"warning"`。独立源码也可在入口写 `forbids {Throw<Throwable>}`。

`appInit` 的正文和发布行都必须为空。宿主错误返回和运行时兜底不消除静态效应。编译器不自动插入 catch、清空行或改写退出码。

```scoop
public effect Blocking { internal handle }
public required effect Transaction { internal handle }
effect User(String)
fun read(): String !{Blocking, Transaction, User} = ask<User>()
fun main() {
    handle(Transaction, User("guest")) { read() }
}
```

这个 `main` 保留 `Blocking`，默认可执行。去掉任一处理项就会报告缺失的需求。显式 `!{}` 会拒绝遗留的 `Blocking`。若仅有 `throw IllegalStateException()`，普通 `main` 默认告警，`appInit` 报错。只创建带潜在行的闭包不等于调用它，独立任务另按 §6.6 检查。

启动前的 eager initializer 在两个入口的词法作用域之外，逐个检查所有 required 标记、必需绑定和下面的默认失败集合。core 提供普通可继承的 `RecoverableException : Exception`，由文件、网络、编码和解析等异常声明选择继承。示例的 `IOException`、`ProfileException` 属于该家族。策略按 core 声明的实际身份确定，不根据名字猜测。

```text
defaultFailures = {Throw<RecoverableException>, Throw<ResourceUseException>}
```

`ResourceUseException` 保持现有继承关系。默认检查单独包含它，以免正文抛出的可恢复异常与清理失败一起被包装后逃过检查。检查依据是实际可能逸出的外层异常家族，不能通过递归查看字段改变 catch 语义。其他自定义包装类型按其自己的家族检查。

| 边界 | 建议约束 |
| --- | --- |
| 可执行程序的 `main` | 允许行为标记，必需项报错，异常默认告警 |
| native app DLL 的 `appInit` | 隐式 `!{}`，任何未处理效应均是编译错误 |
| 启动前执行的各 eager initializer | 禁止遗留 required 标记及必需绑定，发布行与 `defaultFailures` 不相交。每个初始化单元独立检查 |
| 普通库函数、可继续传播的挂起调用 | 默认发布推导结果，不要求逐层捕获 |
| 请求、事件、独立任务的入口 | 由框架在回调类型或执行入口声明禁止集合，按需要约束阻塞或逸出异常 |
| 可能排队执行且自身失败会直接终止进程的 completion | 在回调契约上要求 `forbids {Throw<Throwable>}`，或由实际执行它的包装层捕获并交付失败。仅同步通知的路径仍向调用者传播 |
| 不提供语言异常捕获的 C 出口 | 继续满足原有禁止穿越 C frame 的约束。需要静态保证时检查全部 `Throw<Throwable>` 及无来源的必需绑定 |
| 有独立捕获与状态返回约定的托管回调、测试执行器 | 按实际的捕获、状态交付和绑定来源检查，保留宿主错误返回或测试失败语义，不叠加普通 `main` 的退出策略 |

`forbids {Throw<Throwable>}` 可以选择更严格的边界。它也包含可能逸出的程序错误和取消，不能借此自动吞掉 `CancellationException`。普通下标错误、强转错误、取消不属于建议的默认可恢复家族。`Throw<Exception>`、`Throw<Throwable>` 这样的宽上界与默认禁止集合有交集，也必须处理或改进提供方的契约。`!{}` 依旧检查全部被跟踪的效应。

必需绑定包括所有载荷效应，既包括 `Context<T>`，也包括普通库的 `CurrentUser`。根检查按效应种类进行，不能只枚举编译当前已知的声明。未知行不能证明根要求。普通库和可执行程序的 `main` 均可传播行为标记 `IO`。没有被策略覆盖的未捕获异常仍按现行规则退出，编译器不插入 catch、默认值或退出码。

## 7. 约束求解

### 7.1 从节点产生方程和检查义务

普通类型变量仍由现有类型推断求解。效应分析区分三种角色。

| 角色 | 生命周期 | 求解方式 |
| --- | --- | --- |
| 声明行参数 `E` | 一个显式或自动泛化的签名 | 在定义处对所有满足约束的输入证明契约，不能替调用者选一个有利的值 |
| 调用行变量 `α` | 一次调用或函数引用实例化 | 每次新建。从回调输入的正向包含约束求最小实例，同一次调用的所有位置共享替换 |
| 摘要未知量 | 节点的行为和出口、`P_f`、`N_f`、可能交付的值来源及其协变行为 | 正向部分依 §5～6 建立方程。逆变和不变位置按 §5.5.2 固定契约或等待来源稳定 |

`Ω`、`∅` 和绑定到声明的开放行参数均是完整的语义结果。迭代初值只是当前已知的下界，不能作为最终契约导出。

1. 按普通规则绑定名称、类型、分派槽和调用方式。试探候选不提交行约束。替换普通类型实参，按 §3.1 确定标签身份，保留有绑定的类型条件。按 §5.3 确定本次调用能使用的发布行与正常返回条件。
2. 给每个表达式、语句和块建立 `M`、`C` 方程，从同一组出口取得 `R` 和后继条件。把默认表达式、嵌套函数、函数值传播、结果类型位置以及函数的 `P_f`、`N_f` 纳入依赖。按 §5.5.2 分开可增长的正向事实与需要稳定来源的共同许可。
3. 对每次调用按 §7.3 从正向输入求行实例，将同一替换代入目标行、可用的正常返回条件、嵌套函数类型和实际使用的默认值。按 §7.2 精确规范化，不能在替换前用参数上界把触发条件展开成无条件结果。在递归中，实参下界和目标摘要任一端变化都要继续传播。
4. 区分计算下界的方程与必须成立的检查。赋值、回调、返回、覆写和封闭签名产生包含义务 `L ⊆ R`。先按 §3.3 确定方向，不变位置要求双向包含。`forbids` 和 `!in` 要求相应行与固定集合的交为空。带交付条件的义务按 §7.4.3 处理。
5. 按依赖顺序求解。无环节点按 §7.2.4 组合，环内按 §7.5 求正向闭包。待相关来源稳定后确定共同契约，完成所有依赖它的调用和检查。复查完整替换、定义处全称约束和入口策略。封闭签名可先为调用者提供上界，提供方仍须验证正文。未解变量或未经验证的临时许可不能进入成功签名。

### 7.2 行与条件的规范化

#### 7.2.1 允许的规范形

设 `Eᵢ` 是当前环境的量化行参数，`Uᵢ` 是由各自缺席约束确定的上界。一个行表达式 `R` 和一个控制流条件 `g` 归约为

```text
R = K ∪ ⋃ᵢ (Eᵢ − Hᵢ) ∪ ⋃ᵢⱼ emit(Eᵢ, Aᵢⱼ, Bᵢⱼ)
g = c ∨ ⋁ᵢ hits(Eᵢ, Gᵢ)
```

`K` 表示无条件输出，`Hᵢ` 掩去不再原样传播的标签，`Aᵢⱼ` 与 `Bᵢⱼ` 分别是触发集合和产生的集合。`c` 为布尔常量，`Gᵢ` 是触发出口的集合。没有透传项取 `Hᵢ = Ω`，没有条件项取 `Gᵢ = ∅`。`hits` 只判断是否至少有一个命中，不表示整个集合被包含。

规范形中的集合都是固定集合。它们可含已绑定的普通类型参数，但展开别名、替换实参并按 §3.1 投影后，不能按某个行实参的取值改变成员资格。特别地，不能把另一个行变量写进 `Bᵢⱼ`。每一项只需一个输入元素就能触发。普通类型关系未定时按 §7.2.3 和 §7.6 处理。

递归中固定的是区域划分和每条规则使用的过滤集合。摘要可以继续发现新的固定输出、透传或触发关系。例如新发现 `pass(i,r)` 后，汇总的 `Uᵢ − Hᵢ` 增加 `r`。不允许把这种仍会变化的摘要拿来当作另一条规则的排除集合、固定许可或 §7.3 的固定掩码。

#### 7.2.2 并、过滤与正向替换

| 运算 | 固定部分和透传项 | 条件项 |
| --- | --- | --- |
| `R ∪ S` | 固定部分取并。同一参数的排除集合取交 | 汇集两侧的项，再按下述规则合并 |
| `R − F`，`F` 固定 | `K` 减去 `F`，各 `Hᵢ` 并入 `F` | 输出集合变为 `Bᵢⱼ − F`，触发集合不变 |
| `R ∩ F`，`F` 固定 | `K` 与 `F` 取交，各 `Hᵢ` 并入 `Ω − F` | 输出集合变为 `Bᵢⱼ ∩ F`，触发集合不变 |
| 用行 `S` 替换 `Eᵢ` | `Eᵢ − Hᵢ` 变成 `S − Hᵢ` | 同时替换 `emit` 和 `hits` 的输入，按以下恒等式展开并保留外层参数的绑定身份 |

对固定集合 `K`、`H`、`A`、`B`、`D`，先把条件中的复合输入拆开。

```text
hits(K, A)             = (K ∩ A ≠ ∅)
hits(R ∪ S, A)         = hits(R, A) ∨ hits(S, A)
hits(R − H, A)         = hits(R, A − H)
hits(R ∩ H, A)         = hits(R, A ∩ H)
hits(emit(R, A, B), D) = hits(R, A) ∧ (B ∩ D ≠ ∅)
```

利用 `emit(R, A, B) = gate(hits(R, A), B)` 和 `B` 固定的前提，逻辑或对应输出并集。嵌套的正向替换可以直接化简。

```text
emit(R ∪ S, A, B)         = emit(R, A, B) ∪ emit(S, A, B)
emit(R − H, A, B)         = emit(R, A − H, B)
emit(emit(R, A, B), D, K) = emit(R, A, K)    若 B ∩ D ≠ ∅
                          = ∅                若 B ∩ D = ∅
```

例如 `emit(E − a, a, b) = ∅`，但 `emit(E, a, b) − a = emit(E, a, b)`（`a` 与 `b` 不交）。在进入转换函数之前过滤输入与在返回之后过滤输出有不同含义。先把 `a` 转成 `b`，再把 `b` 转成 `d` 时，来自 `a` 的路径化为 `emit(E, a, d)`。原本就来自 `E` 的 `b` 也要单独参与第二次转换。

以下是保持含义不变的等式。对已稳定的行可直接使用。递归传播中还要保留 §7.5 所需的各个来源，不能只凭当前行函数等价就删去事实。

- 同一参数上的 `hits` 取或可合并触发集合。条件恒假则删除对应项，恒真则将输出并入 `K`。`A ∩ Uᵢ = ∅` 或输出为空时，`emit(Eᵢ, A, B)` 为空。只知道 `A ∩ Uᵢ` 非空不能把它化成 `B`。
- 同一参数、同一触发集合可合并输出。同一参数、同一输出可合并触发集合。不能同时把不同触发和不同输出各自取并，否则会错误地让一个输入触发另一路输出。
- `((E − {IO}) ∪ (E − {Blocking})) = E`，而连续两次做差会排除两者。`emit` 也只按发生过滤的那个位置化简。出口条件在实例化时和行使用完全相同的替换。

#### 7.2.3 有限划分与普通类型参数

固定集合按本次方程出现的普通精确标签、已知单个动态类型、异常家族、必需绑定种类及其补集做有限划分。例如开放类 `A` 的确切实例是 `Throw<A>` 家族中的一个点，不能与可能的派生类混为一谈。每个开放家族保留其余成员，包括未来新增的子类。未列举的用户效应也保留剩余区域。可以用带排除项的类型树表示异常区域，无需枚举所有动态类型。`Ω` 减去一个标签仍含其他未知效应。

对 `Read<T>` 与 `Read<U>`，在 `T` 和 `U` 未确定时，不能仅凭名字不同证明互斥，也不能假定相同后相减。只有可证明相同、不同或完成实际替换后才按相应关系化简。若定义处的全称检查仍无法证明，报告无法证明。列表键碰撞等语言允许延后的应用检查随模板保留。

#### 7.2.4 在什么位置合并和放宽

`normalize` 只表示本节的等价变换。§5～6 公式中每个 `gate(g, Y)` 都在其所在的结构化组合位置处理。**先看该处的输入是否已经稳定。** 若两侧均不依赖当前分量内仍待求解的事实，按下列步骤处理。若有一侧依赖环内事实，整个组合按 §7.5 逐来源传播，不把某一轮的结果当作稳定输入。这个选择由方程依赖决定，不能随访问顺序改变。

1. **替换和过滤。** 对已绑定的类型、行和出口条件作同一次替换。按 §7.2.2 展开嵌套的 `hits`、`emit`，在各自发生的位置处理过滤。用固定上界排除不可能的触发，消去已证明的恒真和恒假条件。保留尚未决定的普通类型关系。
2. **汇集合取的两侧。** 按 §5～6 指定的入口汇集外层条件 `g`。对 `Y` 的非异常出口，按 §5.1 对相同动作、目标和所需结果的条件取或。对普通需求和异常行，分别按 §7.2.3 把固定输出划成互不相交的区域，汇集每个区域的触发条件。不同结果、不同目标、原样透传与固定输出分别处理。
3. **逐个结果组合。** 先处理恒假和恒真，再按 §7.6.1 合并 `g` 与每个结果的完整内层条件。能精确表示的部分保持精确。只对仍无法表示的部分选择上界。不能在第 2 步之前对某个分支或某一条 `emit` 提前放宽。
4. **生成摘要。** 将各结果取并，精确化简为 §7.2.1 的行和出口条件。从得到的 `C` 投影 `falls`、`reach`、`X` 和相应的交付来源。接下来的结构化节点消费这份摘要，不能重新展开已经放宽的内部条件。

具体而言，对行 `Y` 的一个非空固定输出区域 `D`，在普通类型关系已确定的划分下，内层条件为

```text
h_D = [D ⊆ K] ∨ ⋁_{i,j : D ⊆ Bᵢⱼ} hits(Eᵢ, Aᵢⱼ)
```

方括号表示固定的真假值。若两个输出集合只有一部分重叠，只在重叠区域汇集两者的触发。无条件输出使该区域的条件为 `true`。`Eᵢ − Hᵢ` 继续原样传递输入元素，不能把一个元素改成整个 `D`。不要求在存储中展开所有区域，等价的稀疏表示应给出同一分组结果。

#### 7.2.5 稳定行的统一表示

每个稳定子摘要参与下一次组合、进入其他分量、发布签名或在消费方完成实参替换时，都采用同一规则。取 `K = Q(0)`。从各透传范围和触发输出中扣除 `K`，即 `Hᵢ ← Hᵢ ∪ K`、`Bᵢⱼ ← Bᵢⱼ − K`。再对每个合法单元素输入 `[i:x]`，按 §7.4.1 查看 `Q([i:x]) − K`。若输出覆盖整个区域，记录触发该区域的关系。若在输入区域只输出原元素 `x`，记录透传。已证实为单元素的输入区域两者等价时统一选透传。未知基数或相等关系不能据此删去可能的行为。保留普通类型条件，按区域合并相同关系。相同划分下，本地与导入的签名应给出相同结果。

例如 `b ∪ F` 与 `b ∪ (F − b)` 均先归约为后者。对外层条件 `p = hits(E,a)` 放宽后都得到 `emit(E,a,b) ∪ (F − b)`。否则 `E` 不含 `a` 且 `F = b` 时，保留多余透传的一方会多报 `B`。这一步只作用于稳定的行，分量内仍按 §7.5 保留已被覆盖的来源。

### 7.3 在调用处求最小行

给定实参函数值，其求值行参与 §5.3 的调用顺序，**潜在调用行**参与本节的约束。以 `fun <T, effect E> run(block: () -> T !E): T !E` 为例，把 `E` 换成新的 `α`。若回调调用行是 `A`，则 `A ⊆ α`，最小解为 `α = A`。`A` 可以含调用者自己的量化行参数。

#### 7.3.1 可以推断的输入

已选择的结构成员也可提供直接来源。如果要求为单行参数 `!E`，且签名没有为 E 提供正向回调输入，将该要求的实现调用行（含默认值）作为 E 的正向输入，多个实现取并。具体方法可用其直接发布行，真正的虚调用或名义上界转发仍用槽位上界。若调用者已声明同形结构要求，使用它的契约转发。仅凭同形方法不能绕过独立的名义上界。已由回调确定的 E 仍需事后检查成员要求，不由成员反向放宽。成员调用和普通直接调用进入同一依赖图。这使打印的转换行可以来自已选 `toString`，无需枚举基础类型或识别某个库函数。

先规范化形参中的行。第一版从直接回调输入中收集下列正向约束，每个输入记为 `j`，每个待求变量记为 `i`。

```text
Aⱼ ⊆ Kⱼ ∪ ⋃ᵢ (αᵢ − Hⱼᵢ)
αᵢ ⊆ Uᵢ
```

`Aⱼ` 来自显式实参或实际选用的默认函数值，不含本次调用待反推的变量。它可含外层已绑定行参数的 `emit`。`Kⱼ`、`Hⱼᵢ` 和 `Uᵢ` 都固定。`Uᵢ` 是 `Ω` 减去该参数所有禁止项。缺席的尾项使用 `Hⱼᵢ = Ω`。同一变量在一个形参的多次出现先合并。

`emit` 只沿已知输入正向计算。对于 `translate { Unit }`，直接回调先给出 `∅ ⊆ α`，选取 `α = ∅`，随后 `emit(α, a, b)` 化为空。转发外层回调 `E` 时取 `α = E`，因此保留 `emit(E, a, b)`。对含本次未知量的条件输出，不从所需结果反推触发原因。

对单个尾项，令 `Lⱼ = Aⱼ − Kⱼ`。要求 `Lⱼ ∩ Hⱼᵢ = ∅` 且 `Lⱼ ⊆ Uᵢ`，否则该输入不合法。多个单尾项约束指向同一变量时，取所有 `Lⱼ` 的并集。禁止项不能从已要求的下界中静默扣除。

下例的两个回调共享一个行参数。假定回调值和外层 `user` 本身的求值行为空。

```scoop
fun <effect E> sequence(
    first: () -> Unit !E,
    second: () -> Unit !E
) !E where Blocking !in E {
    first()
    second()
}
```

| 步骤 | 结果 |
| --- | --- |
| 第一实参报告 `{IO}`，第二实参报告 `{CurrentUser, Throw<ProfileException>}` | 两个集合都必须包含于 `α` |
| 合并下界 | `α = {IO, CurrentUser, Throw<ProfileException>}` |
| 检查 `Blocking !in E` | 满足，调用返回上述行 |
| 外层 `handle(CurrentUser(user))` | 只剩 `{IO, Throw<ProfileException>}`。若 `user` 的求值有其他效应，还需按 §4.3 保留 |
| 外层匹配 `catch`，处理代码行为空 | 剩下 `{IO}` |
| 改用直接阻塞的第二实参 | 在 `sequence` 的回调实参处失败。包围整个调用的 `handle(Blocking)` 不能改变传入值的潜在行 |

#### 7.3.2 联合求解多个尾项

包含多个尾项时，单尾项输入给出的仍然只是下界。把所有输入一起求解。对每个输入先扣掉固定承诺，找出每个变量在该输入允许覆盖的范围，再收集只能由它承担的部分。

```text
Lⱼ     = Aⱼ − Kⱼ
Vⱼᵢ    = Uᵢ − Hⱼᵢ
badⱼ   = Lⱼ − ⋃ᵢ Vⱼᵢ
mustⱼᵢ = (Lⱼ ∩ Vⱼᵢ) − ⋃_{k ≠ i} Vⱼₖ
αᵢ*    = ⋃ⱼ mustⱼᵢ
```

1. 若 `badⱼ` 非空，至少一个必需标签无法由任何变量提供，报告冲突。标出该输入及排除标签的签名位置。
2. 将全部 `αᵢ*` 代回每一条原始包含约束。全部通过时得到逐项最小解。此检查要用包含判定，不能对含未知尾项的右侧直接做差。
3. 若没有冲突却仍有未覆盖的标签，正向输入不能唯一确定最小分配。报告歧义，指出可承担该标签的尾项。可以共享一个行参数，或在其他直接回调输入中给出足以区分它们的要求。

理由是每个合法解都必须包含各自的 `must`。若这些下界本身满足全部约束，它们就是最小解。若没有 `bad`，把所有变量取各自的上界一定可行。对任意一个变量，把它取为自己的 `αᵢ*`，其他变量取上界也可行。因此一旦所有下界同时代入却不可行，就不存在小于等于所有可行分配的解。

```scoop
fun <effect E, effect F> combine(
    a: () -> Unit !E,
    b: () -> Unit !F,
    c: () -> Unit !(E + F)
) !(E + F) where Blocking !in E {
    a()
    b()
    c()
}
```

| 输入行与约束 | 求解结果 |
| --- | --- |
| `a`、`b` 为空，`c` 要求 `Blocking` | 前两项不强迫任何标签。第三项只有 `F` 能提供 `Blocking`。最小解为 `E = ∅`、`F = {Blocking}` |
| 同样的输入，去掉 `where` | 两者都能提供 `Blocking`，没有额外要求，分配有歧义 |
| 同样的输入，`E` 和 `F` 都禁止 `Blocking` | `bad` 含 `Blocking`，约束冲突 |
| `a` 要求 `IO`，`b` 为空，`c` 也要求 `IO` | `a` 强制 `E` 包含 `IO`，代回已覆盖 `c`，`F` 取空 |

#### 7.3.3 推断范围和复查

每个待推变量都要有正向输入来源。只有结果、禁止条件、逆变子位置或条件触发位置不能作为来源。若一个输入的整个右侧在已知替换和化简后仍含待求变量的 `emit`，这条约束留到复查。不能删掉其中的条件项后拿剩余透传项推断下界。

例如 `b ⊆ (α − a) ∪ emit(α, a, b)`，其中 `a`、`b` 是两个互不相交的单元素集合。`α = a` 和 `α = b` 都合法，空行却不合法。强制 `α` 含 `a` 或 `b` 中的特定一个都会排除合法解。`hits(α, a)` 也不能反推 `α` 必须包含整个 `a` 家族。

依赖本次待求变量的实参、非固定的排除集合或其他无法化成 §7.3.1 的关系同样不用于反推。若没有足够的独立输入，报告推断范围受限。不能把无法证明的普通类型关系报告成已证实的冲突或歧义。

选定实例后，检查所有参数的完整类型、一般包含、逆变与不变位置、结果和禁止项。后置检查不回头选择更大的实例，也不重试重载。上述最小性只针对正向输入及独立上界。若 `Aⱼ` 含外层参数，`αᵢ*` 仍是这些参数的行表达式，检查必须按 §7.4 对所有合法外层输入成立。若 `Aⱼ` 依赖递归摘要，只在收敛后决定冲突或歧义。

哪些输入能用于反推，由声明形状和已固定的替换决定。不得因为当前下界为空，暂时将依赖待求变量的条件项删去，使一条复查义务变成正向输入。例如有 `∅ ⊆ α` 与 `b ⊆ emit(α, a, b)`，且 `a`、`b` 为不交的单元素集合。正向输入给出 `α = ∅`，复查失败。完整关系其实有最小解 `α = a`。第一版诊断正向推得的实例未满足条件，不把这种失败报告成所有实例都无解。

### 7.4 在定义处证明包含

#### 7.4.1 空输入和单元素输入

要证明对所有合法行实参都有 `L ⊆ R`，先将两侧归到 §7.2 的规范形。假定各参数独立且只有固定缺席约束 `Eᵢ ⊆ Uᵢ`。令 `0` 表示所有参数均为空，`[i:x]` 表示仅第 `i` 个参数取单元素集合 `{x}`。`x` 是一个普通标签或一个异常动态类型。对任一规范形 `Q`，有

```text
Q(0)     = K
Q([i:x]) = K ∪ ({x} − Hᵢ) ∪ ⋃_{j : x ∈ Aᵢⱼ} Bᵢⱼ

Q(E₁, …, Eₙ) = Q(0) ∪ ⋃ᵢ ⋃_{x ∈ Eᵢ} Q([i:x])
```

最后一式成立，因为每个透传元素都来自一个输入元素，每个 `emit` 的触发也只需要一个命中元素。固定部分取并仍为自己。因此全称包含等价于

```text
L(0) ⊆ R(0)
对每个 i 和 x ∈ Uᵢ，L([i:x]) ⊆ R([i:x])
```

必要性来自这些输入本身合法，充分性来自任意输入都可按上式分解。出口条件的蕴含 `g ⇒ h` 同样检查空输入和所有合法单元素输入，将集合包含换成布尔蕴含。不变位置要求双向证明。没有条件项时就退化为固定部分与同一输入标签的透传检查。

实际比较沿 §7.2.3 的有限划分，按所有相关固定集合切分输入。对同一区域内的 `x`，命中的输出集合相同，另外保留“原样传出这个 `x`”这一项。不能把单个 `x` 当成整个区域。比如对可含多个成员的区域 `D`，`emit(E, D, D)` 在输入一个成员时就能输出全体，`E ∩ D` 只输出该成员。无法证明为单元素的开放区域不能当成单元素处理。无需枚举输入区域的所有子集。

设这次比较有 `p` 个行参数，固定集合共同划分出 `m` 个非空区域。除空输入外，只需分别检查每个参数的每个可用区域，最多 `p × m` 组。每组要比较一组输出区域及是否原样传出该输入。若把所有可能的触发关系展开成表，最多有 `p × m²` 个输入区域到输出区域的关系。可直接保留稀疏的 `emit` 项。这个界限针对已经划分的区域，不要求按这些区域构造所有可能的输入行。

#### 7.4.2 判空和禁止项

由单调性，最大可能行是把每个参数代入各自的上界。

```text
max(Q) = K ∪ ⋃ᵢ (Uᵢ − Hᵢ) ∪ ⋃ᵢⱼ emit(Uᵢ, Aᵢⱼ, Bᵢⱼ)
```

`Q` 恒空等价于 `max(Q) = ∅`。固定禁止集合 `F` 的检查等价于 `max(Q) ∩ F = ∅`。例如要证明 `translate` 的输出不含 `B`，既要排除直接传入的 `B`，也要排除能触发它的 `A`。只写 `where Throw<B> !in E` 不足以证明这一点。

最大输入不能代替一般包含检查。例如 `emit(E, a, b) ⊆ E` 在 `E = Ω` 时成立，取 `E = a` 时却失败。也不能用最大输入替换要发布的 `hits`、`emit` 或原样重抛的 `hitᵢ`。

#### 7.4.3 带前提的检查义务

§7.4.1 可直接比较两个已规范化的行，或证明两个已规范化的出口条件间的蕴含。对 `g ⇒ (L ⊆ R)`，先判断它是否属于这个范围。即使各部分单独可表示，完整义务也可能需要两个独立输入。

例如仅在捕获 `A` 后才交付潜在行为为 `F` 的闭包，要求交付的闭包不会抛 `B`。设 `a`、`b` 为对应异常集合，精确义务为

```text
hits(E, a) ⇒ (F ∩ b ⊆ ∅)
```

空输入和全部单元素输入都满足它，`(E, F) = (a, b)` 却失败。把左侧写成 `gate(hits(E, a), F ∩ b)` 仍需要两个输入同时存在，不能直接套用分解式。

- 对协变行为，可将前提作用到实际行为上，先按 §7.2.4 或 §7.5 求出覆盖 `gate(g, L)` 的规范行，再证明该行包含于 `R`。本例得到 `F ∩ b ⊆ ∅`，因此不能接受可能抛 `B` 的回调。
- 对显式要求、逆变许可与不变位置，按 §3.3 和 §5.5 逐一验证所有需要检查的来源。不得把前提当作扩大允许行的理由。即使某路径不贡献执行结果，§5.2.3 要求的显式契约检查仍须完成。
- 只有义务已归约为受支持的形式时才使用单元素证明。仍无法证明时按 §7.6.3 诊断或按已有普通类型规则延后。

### 7.5 递归、终止性和发布

#### 7.5.1 固定正向方程的范围

依赖图按 §5～6 的结构化组合位置建立，包含子节点、顺序与分支、循环回边、调用与实参替换、实际使用的默认表达式、函数值传播和初始化。按强连通分量的依赖顺序求解。外部分量的已稳定摘要和导入的签名直接实例化。无环的组合使用 §7.2.4。自递归、互递归和循环回边使用下述同一套规则。

进入一个有环分量前，固定以下信息。

- 节点和组合位置、跳转目标、有限的值来源与类型位置、行参数身份。来源按已绑定的值产生位置及其用途区分，随来源增长的潜在行不参与来源身份。调用替换是有限位置间的依赖，不能按递归深度或路径复制位置。
- 依 §7.2.3 划分的区域。纳入本分量和调用替换所需的固定集合，包括上界、过滤、触发、输出、异常家族、绑定种类及外部签名中的区别。普通类型关系按固定假设处理，仍未决定的关系保留条件或按 §7.6.3 处理。
- 可以参与正向推断的约束及其固定掩码。§7.3 中的 `Vⱼᵢ` 固定。显式上界、已发布的槽位契约和未知外部行为按已知契约处理。本地尚待推导的槽位行保留正向依赖，虚调用的 `N_call` 仍按结果类型确定。最终检查义务不参与选择传播规则。

只让协变行为、出口、可交付来源和正向调用下界进入增长方程。逆变许可和不变要求依 §5.5.2 等待相关来源稳定。若正向方程本身又依赖这些尚未确定的许可或相等关系，要求显式给出涉及的嵌套类型契约，用该契约切断依赖并验证所有来源。不能在迭代中猜测一个许可并据此筛掉返回路径。

普通类型实参持续增长的递归仍执行现有泛型递归检查。只改变行实参时，对同一签名作正向替换。若需要反向猜测行参数或无法形成有限正向方程，要求显式契约打断相应依赖，不发布某一轮的近似下界。

#### 7.5.2 按来源记录事实

设 `r`、`d` 为划分后的非空区域。一个条件来源是无条件的 `⊤`，或 `[i,r]`，后者表示 `hits(Eᵢ, r)`，其中 `r ⊆ Uᵢ`。没有来源表示 `false`，多个来源表示逻辑或。对分量内每个位置，分别记录下列事实。

| 位置 | 事实 | 含义 |
| --- | --- | --- |
| 行的固定输出 | `⊤ → d` | 无条件输出整个区域 `d` |
| 行的原样透传 | `pass(i,r)` | 输出 `Eᵢ ∩ r` 中的原元素，允许透传的范围 `Uᵢ − Hᵢ` 随迭代增长 |
| 行的条件输出 | `[i,r] → d` | 输入命中 `r` 时输出整个 `d` |
| 条件与出口 | `⊤` 或 `[i,r]`，附着在相应条件或动作、目标及值来源上 | 该来源足以保留相应的可能性 |
| 附着于值的潜在行为 | 按来源和协变类型位置记录上述行事实 | 仅在交付或调用等相应位置使用，不计入创建值的立即行 |

将各位置的事实集合合称 `Z`。**`Z ⊑ Z′` 当且仅当 `Z` 中每个位置的事实集合都是 `Z′` 中相应集合的子集。** 即使一个条件来源已经被无条件事实覆盖，仍须保留到分量稳定。两个摘要解释成相同的行函数，迭代中也可能含有不同的来源。可以压缩存储，组合和变化判定须等价于上述逐来源表示。

#### 7.5.3 逐来源传播

当一次组合有输入依赖当前环时，两侧都按上述来源参与。已稳定的操作数先按 §7.2.4 汇集到各个结果，再把恒真条件拆成 `⊤`，其余命中项按输入区域拆成 `[i,r]`，透传单独保留。分量内仍可增长的操作数直接使用已有事实，不做上述恒真覆盖化简。传播规则只读取固定信息和已经存在的事实。

1. 并集累积事实。与固定集合取交、做差只过滤相应区域。`hits` 读取能命中的输出来源，透传元素在相交区域产生对应的输入来源。`emit` 把每个命中来源连到指定的固定输出区域。`falls` 和 `reach` 收集相关出口的每一个来源。
2. 正向替换将实参的输出和被调用者的输入相接。透传继续传递同一个元素，命中测试按相交区域触发，固定输出可以无条件触发。目标摘要和实参都可能增长，任一侧新增事实都要与另一侧已有事实组合。`P_f`、`N_f`、默认值和结果类型使用相同的实参关系。
3. 对 `gate(g, Y)`，将每个外层来源与每个内层输出或出口来源配对，结果取并。若某一侧没有事实，暂时没有这一对的贡献，仍保留依赖。对每一对，以下规则始终不变。

对二元配对的同批增量，完整覆盖 `J(δX,Y) ∪ J(X,δY) ∪ J(δX,δY)`。任意一侧新增时可以与已经更新的另一侧配对。两侧都只查轮初快照会漏掉最后一项。

| 外层来源 | 内层来源或行为 | 产生的事实 |
| --- | --- | --- |
| `⊤` | 任意 | 原内层事实 |
| `[i,r]` | 无条件输出或出口 | 输出或出口附上 `[i,r]` |
| `[i,r]` | `[j,d]` 触发的输出或出口 | 同一来源保留一次。若由固定关系可证外层蕴含内层，保留外层，否则保留内层。附带的输出、目标和值来源不变 |
| `[i,r]` | 原样透传 | 保留该透传事实，精度边界见 §7.6.1 |

例如 `p` 与内层两个来源 `q`、`p` 组合时，若二者互不蕴含，就分别得到 `q`、`p`。即使第二个来源后来才到，也不能改用 `p ⇒ (q ∨ p)` 撤销先前产生的 `q`。禁用的是对仍在增长的整组条件作蕴含化简。固定来源之间的判断不随迭代改变。

#### 7.5.4 单调性、收敛性与覆盖性

未发现的行和出口从没有事实开始。`I` 为入口、原子操作、语法确定的局部出口和已有契约给出的初始事实。显式上界和未知外部行为按契约进入 `I`，不能初始化为空。令 `Δ(Z)` 表示按 §7.5.3 和正向方程从 `Z` 可推出的事实。

```text
Z₀   = I
Zₙ₊₁ = Zₙ ∪ Δ(Zₙ)
```

- **单调性。** 若 `Z ⊑ Z′`，每个已有前提或来源对在 `Z′` 仍然存在，固定的过滤和配对结果不变。§7.3 的 `must` 对增长的实参只做固定过滤与取并。因此 `Δ(Z) ⊑ Δ(Z′)`。新增正常出口可激活后继，新增命中可激活 handler，新增清理正常出口可恢复旧动作。没有规则依赖“当前尚未发现另一来源”。
- **收敛性。** 固定位置和区域有限，触发关系、透传、出口与来源的组合也有限。每次有效更新至少增加一项事实。只要每个新增事实最终都传到全部依赖位置，迭代就会停止。比较变化时必须包含出口条件、触发关系和交付来源。只比较 `R`、`max(Q)` 或某类出口是否已存在都会漏掉更新。
- **最小性。** 取任意包含 `I` 且对传播规则封闭的事实集合。它包含 `Z₀`，若包含 `Zₙ` 则也包含 `Δ(Zₙ)` 和 `Zₙ₊₁`。所以迭代停止时得到这一偏序下的最小闭包，结果与工作队列的访问顺序无关。最小性限于所选的正向规则。对互不蕴含的 `p`、`q`，`p ∧ q` 有 `p` 和 `q` 两个上界。若合取本身不可表示，就不存在同时包含真实合取又比二者都精确的可表示上界。
- **覆盖性。** 每一对来源的结果都覆盖精确合取。所有来源对的并覆盖完整组合。固定过滤和正向替换保持包含，因此对任一合法输入，用最终上界按精确语义传播一步，所得行为仍包含于该上界。按有限执行前缀归纳，真实出口和不返回前已发生的普通需求都由摘要覆盖。这个结论以显式契约和各项检查最终成立为前提。

分量稳定后，按 §5.5.2 确定逆变许可和不变位置，复查带替换的每条返回边、一般包含、调用歧义、禁止项、型变与入口。统一按 §7.2.5 发布。不能把合并后的条件代回环内重新放宽或收窄。下游只使用发布的规范形。

#### 7.5.5 最大行不变时仍须传播

例如 `f` 调用 `g` 并把 `A` 捕获后转为 `B`，`g` 的一个分支调用回调，另一个分支调用 `f`。两者转发同一个行参数 `E`。只看异常部分，记 `Y = E ∩ Θ`，`T = (Y − a) ∪ emit(E, a, b)`，沿用 §6.5 的 `a`、`b`。

```text
X_f = (X_g − a) ∪ emit(X_g, a, b)
X_g = Y ∪ X_f
```

| 同步迭代 | `X_f` | `X_g` |
| --- | --- | --- |
| 0 | `∅` | `∅` |
| 1 | `∅` | `Y` |
| 2 | `T` | `Y` |
| 3 | `T` | `Y ∪ emit(E, a, b)` |
| 4 | 不变 | 不变 |

第 2 轮才得到 `A` 到 `B` 的触发项。第 3 轮即使 `max(X_g)` 与前一轮相同，`X_g` 对输入 `a` 的结果也已改变。稳定后实例化 `E = ∅` 不会报告 `B`，实例化 `E = a` 则会报告 `B`。

#### 7.5.6 正常返回条件相互依赖

沿用 §6.5 的 `returnOnA`、`returnOnB`，令 `p = hits(E, a)`、`q = hits(E, b)`。`mapA` 把 `A` 转为 `B`，其余异常原样传出。

```scoop
fun mapA(block: () -> Nothing): Nothing = try {
    block()
} catch (_: A) {
    throw B()
}

fun f(flag: Boolean, block: () -> Nothing) {
    if (flag) returnOnB(block) else g(flag) { mapA(block) }
}

fun g(flag: Boolean, block: () -> Nothing) {
    returnOnA(block)
    f(flag, block)
}
```

设 `s(E) = (E − a) ∪ emit(E, a, b)`，以 `σ(h)(E) = h(s(E))` 表示将传给 `g` 的回调行代入条件。则 `σ(p) = false`、`σ(q) = p ∨ q`。只看正常返回，记 `F = N_f`、`G = N_g`。精确的合取关系和本版的逐来源求解如下。

```text
F = q ∨ σ(G)
G = p ∧ F
```

| 同步迭代 | `F` 的来源 | `G` 的来源 |
| --- | --- | --- |
| 0 | `∅` | `∅` |
| 1 | `{q}` | `∅` |
| 2 | `{q}` | `{q}` |
| 3 | `{p, q}` | `{q}` |
| 4 | `{p, q}` | `{p, q}` |
| 5 | 不变 | 不变 |

表中每轮分别传播一次这两个方程。第 2 轮 `p` 与 `q` 互不蕴含，保留内层 `q`。第 3 轮代入 `s` 产生两个来源。第 4 轮新增的 `p` 与自身组合，已有 `q` 保留。最终两个正常条件都为 `p ∨ q`。若允许任意合取，精确方程的解为 `F = q`、`G = p ∧ q`。第一版可能多保留后继，例如 `E = a` 时的 `f`。同一回调先抛 `A` 再抛 `B` 时，`g(true, block)` 可以正常返回，这条路径不能丢。

若每轮合并 `F` 的来源再使用 §7.6.1 的稳定条件规则 `W`，消去 `G` 会得到 `Fₙ₊₁ = q ∨ σ(W(p, Fₙ))`。由于 `W(p, q) = q` 而 `W(p, p ∨ q) = p`，从 `false` 出发便在 `q` 与 `p ∨ q` 之间振荡。只把这种计算的结果并入旧值也不够。若内层先到 `p` 再到 `q`，累积的结果只有 `p`。先到 `q` 再到 `p` 则累积为 `p ∨ q`。§7.5.3 的固定配对避免了两种问题。

### 7.6 何时退回保守上界

#### 7.6.1 稳定条件的组合

只在 §7.2.4 规定的两侧均已稳定、同一结果的来源已经汇集之后，对该结果组合外层条件 `g` 与内层条件 `h`。顺序执行的外层是前缀的正常条件，handler 的外层是命中条件，恢复旧动作的外层是 `resume`，清理产生新动作及普通需求的外层是 `enter`。不能交换内外层来改变精度。

| 被限制的结果 | 处理 |
| --- | --- |
| `gate(false, Y)`、`gate(true, Y)` | 分别取空和 `Y` |
| 固定输出区域 `D` | 用其完整条件 `h_D`，无条件区域的 `h_D = true`。按下式得到 `W(g, h_D)` 再附到 `D` |
| 非异常出口 `h ⇒ action` | 得到 `W(g, h) ⇒ action`，保留原目标和所带的值 |
| 透传项 `Y` | 在上述恒假、恒真情形之外，保留 `Y`。若 `hits(Y, Ω) ⇒ g` 则精确，直接重抛属于这种情况。否则仅舍弃这项上的外层限制 |

按 §7.4.1 判断已规范化条件间的蕴含。依次应用下式，`false` 和 `true` 也满足相应的蕴含规则。

```text
W(g, h) = g     若能证明 g ⇒ h
        = h     若能证明 h ⇒ g
        = h     其余情况，保留内层条件作为上界
```

前两种结果等于精确合取。比如 `Timeout` 属于 `IOException` 时，同时命中两个家族可以化成命中 `Timeout`。最后一种只保证 `g ∧ h ⇒ W(g, h)`。输出区域的条件若为假则删去，为真则并入 `K`，否则每个 `hits(Eᵢ, A)` 贡献 `emit(Eᵢ, A, D)`。同一节点内仍能精确表示的其他结果不受影响。

**覆盖合取不保证对内层条件单调。** 令 `p = hits(E, a)`、`q = hits(E, b)`，`a`、`b` 互不相交。`q` 蕴含 `p ∨ q`，而 `W(p, q) = q` 不蕴含 `W(p, p ∨ q) = p`。因此 `W` 不适用于递归中整组仍可增长的条件。也不能把 `p ∧ q` 改成 `hits(E, a ∩ b)`。`E` 同时含两者就能使合取成立，见 §6.5.4。

#### 7.6.2 先合并同一结果，再局部放宽

```scoop
fun afterChoice(flag: Boolean, block: () -> Nothing) {
    returnOnA(block)
    if (flag) returnOnB(block) else returnOnA(block)
    throw C()
}
```

第一行产生正常条件 `p`。两个分支都以 `Fall(Unit)` 继续，先把其条件合为 `q ∨ p`。因此到达最后一行的条件为 `W(p, q ∨ p) = p`，显式 `throw C()` 贡献 `emit(E, a, c)`，其中 `c = {Throw<C>}`。若提前分别放宽再合并，将得到 `W(p, q) ∨ W(p, p) = q ∨ p`，只抛 `B` 的回调也会多报 `C`。

同理，`gate(p, emit(E, a, c) ∪ emit(E, b, c))` 与 `gate(p, emit(E, a ∪ b, c))` 必须得到同一个 `emit(E, a, c)`。若两个输出不同，按 §7.2.4 的区域分别处理。以下例子展示固定输出与透传并存时的精度。

```scoop
fun recover(block: () -> Unit, fallback: () -> Unit) {
    try {
        block()
    } catch (_: A) {
        fallback()
    }
}
```

设两个回调的行分别为 `E`、`F`。精确结果需要 `(E − a) ∪ gate(hits(E, a), F)`。只有输入含 `A` 且 `F` 包含某个标签时才能由第二项输出该标签。单独输入 `(a, ∅)` 和 `(∅, b)` 都不产生 `B`，合并为 `(a, b)` 却产生 `B`，不再满足 §7.4 的分解式。

第一版在定义处发布 `(E − a) ∪ F`。因此即使调用时传入空行的 `block`，仍可能报告 `fallback` 的效应。若定义处已保证 `Throw<A> !in E`，整个 handler 直接排除。若 handler 的行是 `{IO} ∪ F`，则只放宽 `F`，仍保留 `emit(E, a, {IO})`。若定义处就知道 `fallback` 的行是固定集合 `K`，则精确保留 `emit(E, a, K)`。

#### 7.6.3 放宽方向与未知信息

放宽只适用于推导实际可能发生的行为。**不能扩大待证明的允许集合。** 对类型嵌套先按 §3.3 确定包含方向。若要以近似的 `L′ ⊆ R′` 证明 `L ⊆ R`，须保证

```text
L ⊆ L′ ⊆ R′ ⊆ R
```

- 可以扩大被检查的行为，或用更严格的许可证明原要求。`forbids` 与 `!in` 始终使用原禁止集合。不变位置两向验证。不能把右侧尚未证明会触发的 `emit` 当成无条件许可，也不能为使包含成立而反选触发行。
- 固定集合是否相交仍依赖普通类型时，优先保留有绑定的类型关系。若推导实际行为必须立即决定且不能排除相交，保留可能命中的输出和可能未匹配的剩余行为，只放宽无法确定的部分。若证明许可仍缺依据，报告无法证明，或按语言已有的普通类型规则延后到具体应用处。
- 来源丢失时使用可见契约，调用行完全未知时用 `Ω`，实际交付的未知语言异常用 `Throw<Throwable>`。正常出口另按 §5.3 判断。不能将未知来源当作空行或无出口。
- 允许提供方发布较宽的行为上界，所有调用者都必须承担该上界。证明提供方满足既定合同时，仍要对照原来的许可。下游不能靠读取私有正文缩小已经发布的行为。

## 8. 替换现有 Context

### 8.1 从按类型绑定迁移

旧语法按精确静态类型动态绑定，中间调用者不推导静态需求。依据[语言规范 §8.3](../specs/SCOOP-SPEC.md#83-静态效应与任务绑定)，`using` 声明入口读取，`ask` 在执行到该表达式时读取。两者产生相同的静态需求。中间调用者只传播行。可对照[前端绑定](../../compiler/hir-lower/src/expr/context.rs)、[有序参数记录](../../compiler/hir/src/context.rs)和 [MIR 降低](../../compiler/mir-lower/src/body/task_context.rs)。

core 用普通库声明提供按类型绑定能力。下例的 `Context` 和查询函数都走普通名称解析和泛型检查。

```scoop
public effect Context<T: ref>(T)

public fun <T: ref> currentContext(): T = ask<Context<T>>()

public fun <T: ref> contextOrNone(): T? = askOrNone<Context<T>>()
```

保留 `T: ref` 与原有 Context 的取值范围一致。其他用户效应可以自行选择值类型载荷。`currentContext` 的推导行是 `{Context<T>}`，`contextOrNone` 不要求外部提供绑定。后者直接替换[现有 intrinsic 声明](../../sysroot/src/scoop.core/src/context.scoop)，不再识别名为 `context_or_none` 的专用操作。显式类型参数和从期望结果推导 `T` 的普通调用继续使用泛型规则。

### 8.2 源码迁移

| 旧源码 | 迁移写法 |
| --- | --- |
| `context(logger: Logger)` | `using(logger: Context<Logger>)` |
| `context(_: A, b: B)` | `using(_: Context<A>, b: Context<B>)` |
| `context(value) { body }` | `handle(Context(value)) { body }`，按原表达式精确静态类型确定类型实参 |
| 先将 `impl` 赋给 `Service` 再绑定 | `handle(Context<Service>(impl)) { body }`，显式指定接口键 |
| `contextOrNone<Logger>()` | 保留普通库调用，或直接写 `askOrNone<Context<Logger>>()` |
| 依赖缺失异常选择备用实现 | `val logger = contextOrNone<Logger>() ?: fallback`，需要向下提供时再用 `handle(Context<Logger>(logger))` |
| 以不同包装类区分同类型的多个角色 | 可继续用不同普通类型，也可定义 `RequestId(String)` 和 `TenantId(String)` 两个效应 |

以下两段分别展示迁移前后的写法。假定 `Logger.write` 已有合适的调用契约。

```scoop
context(logger: Logger)
fun report(message: String) {
    logger.write(message)
}

fun initialize() = report("ready")

fun start(logger: Logger) {
    context(logger) { initialize() }
}
```

```scoop
using(logger: Context<Logger>)
fun report(message: String) {
    logger.write(message)
}

fun initialize() = report("ready")

fun start(logger: Logger) {
    handle(Context(logger)) { initialize() }
}
```

只有 `report` 在入口实际查找绑定。`initialize` 传播 `Context<Logger>` 和 `write` 的行。`start` 消除前者，保留后者。`using` 保留入口读取时机。若改写为正文中的 `ask`，查询发生在写下它的位置，需要检查内层重绑定与 `try` 的范围。

旧的 `context(value) { ... }` 在语法上是词法块。普通库函数即便接受尾随 lambda，也会改变 `return`、循环跳转和挂起边界。迁移统一使用 `handle` 块，退出旧前缀与旧表达式的专属语法，不保留一套平行实现。`context` 名称在旧语法退役后按普通名称规则使用。

现有使用 `context` 的抽象方法、接口及计算属性按同一表迁移，并为无正文槽位给出恰当的调用上界。例如只读取 `Request` 的抽象成员可以写成以下形式。

```scoop
interface Reader {
    using(request: Context<Request>)
    fun read(): Int !{Context<Request>}
}
```

### 8.3 从运行时缺失改为静态需求

有两个可观察的行为变化需要迁移调用者。

1. 旧程序可以在没有绑定时调用必需入口，并通过 `catch (_: MissingContextException)` 试探存在性。新语义下 catch 只能消除 `Throw`，无法提供 `Context<T>`。这种调用仍会把需求传到上层。应在选择点用可选查询，或显式提供默认值。
2. 原本只看普通参数和结果的函数值，现在也要符合静态调用行。把需要 `Context<T>` 的函数存到承诺 `!{}` 的位置会失败。可以让该位置保留需求，或在有绑定处先取出 `T` 并捕获这个值。仅在创建闭包时包一层 `handle` 不会捕获动态环境。

实际查找保留现有缺失分支及 `MissingContextException` 作为动态调用出错时的兜底。对所有必需载荷统一报告具体效应应用和来源，`using` 还保留声明与参数位置。入口读取仍位于用户正文外，显式 `ask` 位于调用点。可选查询沿用未命中直接返回 `None` 的路径。运行时不验证调用者的行，也不为新旧键同时查表。

### 8.4 键与载荷分离

当前 [ContextKey](../../compiler/identity/src/context.rs) 直接包装 `PersistentExactTypeId`，绑定、必需读取及可选读取分别从表达式类型或结果载荷取键。`RequestId(String)` 与 `TenantId(String)` 会在这套表示中冲突，因而需要把键和载荷类型分开。

- HIR 用 §3.1 投影后的标签身份作键，绑定、必需读取、可选读取和槽登记使用同一身份。键包括具体效应声明及其有序的普通类型实参，不能用名称、布局、源码行号或进程内槽号代替。取得的值类型由载荷声明替换生成。进入具体 HIR 前确定可跨 Cone 引用的绑定键身份。
- `Context<ServiceImpl>` 与 `Context<Service>` 互不匹配。`Context<Box<Int>>` 与 `Context<Box<String>>` 不同。透明 alias 保持等价。函数键仍保留原有 receiver、参数、结果与挂起性。`Context<() -> Int>` 和 `Context<suspend () -> Int>` 不同。
- `Context<() -> Int !{IO}>` 和 `Context<() -> Int !{}>` 共用一个键。按 §3.4 统一检查所有读写。允许把直接写入的函数值放宽到无约束的函数类型。禁止仅凭这个键用 `ask`、`askOrNone` 或 `using` 读出更强的保证。嵌套不变类型无法安全放宽时诊断。需要固定回调契约时可声明 `effect PureCallback(() -> Int !{})`，写入方统一检查。
- 运行时复用绑定树和单字托管引用槽。HIR 为每个携带数据的效应生成普通托管载荷对象，按具体效应应用注册键。安装时求值一次并保存载荷。读取时取得绑定对象并投影载荷字段，引用保持对象身份，值类型按值取得。槽位的缺失与已绑定的 `None` 分开表示。可选读取无需为查询分配新盒。普通标记没有槽、载荷或运行时操作。

具体键及其槽位登记格式需要随编译器和消费端一致演进。复用任务绑定操作不保证现行二进制记录原样不变。任何需要的格式更新在后续实现前写入相应规范并重建相关产物。

### 8.5 任务和作用域保持的行为

沿用[运行时规范 §9](../specs/SCOOP-RUNTIME-SPEC.md#9-task-local-context)与[实现规范 §2.16](../specs/SCOOP-IMPL-SPEC.md#216-task-local-context)的任务语义。动态绑定仍属于逻辑任务。

- 普通调用共享当前任务，内层同键遮蔽。具名入口局部和已经捕获的普通局部保持原值。
- 挂起保留有效绑定与恢复标记，真正驱动 frame 时进入所属任务，退出后恢复驱动者环境。协程跨线程不重新解析 `using`。
- 子任务在原约定的创建点继承快照，后续重绑定互相独立。引用对象本身的身份保持，绑定不提供锁或深复制。用户态绑定不能切换底层 execution。
- `foreignCallback` 在注册时捕获快照，每次进入从快照派生独立的绑定环境，完成或异常交付后恢复原环境。普通函数值创建不采用该规则。
- [core 的任务作用域](../../sysroot/src/scoop.core/src/coroutine_scope.scoop) 中 `context(job)` 改为 `handle(Context<Job>(job))`，要保持原先使用的精确 `Job` 键。`currentJobOrNone` 使用普通可选查询。父子关系、取消和调度协议不变。
- 保持现有 GC 根、移动后的引用更新、写屏障和生命期。`askOrNone` 不引入必需效应，但其读取仍可受到重绑定影响。数据绑定、`ask` 和 `using` 遵守 managed 值和现有 const、release、`@NoGC` 限制。静态标记的引入与消除不额外产生 GC 操作。

## 9. 编译阶段与产物

### 9.1 唯一的行求解边界

| 位置 | 输入、职责与输出 |
| --- | --- |
| Parser / AST | 记录声明、行表达式、前缀、查询、处理项和精确源码位置。保留省略、空行、具名展开和开放尾项的区别 |
| `scoop-hir-lower` | 在已绑定的表达式、语句、块和函数上建立出口与行方程。按 §7 求解正向依赖，确定共同契约，检查类型、调用、覆写和入口。包括生成方法、隐式调用、默认值、局部函数和泛型应用 |
| Semantic HIR | 成功结果具有完整类型、规范化的调用行、确定的结果契约和按调用方式选择的正常返回条件。依赖普通类型实参的检查记录为有绑定的条件，未解行变量和临时许可不进入成功产物 |
| ExportHir / `.slib` 源码接口 | 保留 §9.2 的签名、量化关系、条件项、约束、模板和必要声明，供下游 HIR 使用 |
| LocalConcreteHir | HIR 侧落实普通类型替换和具体键，移除行、行实参、`emit`、出口条件、检查项和纯标记 handler。保留具体绑定操作、闭包、调用和异常控制流 |
| MIR、LIR、codegen 与 runtime | 只消费已决定的执行操作、键与载荷表示，沿用异常、清理、协程和 GC 路径。没有行求解、运行时行对象或分派时的效果检查 |

[当前 HIR 流水线](../../compiler/hir-lower/src/pipeline/run.rs)已在正文解析、生成方法处理和必要模板导入之后集中检查语义。节点的 `M`、`C`、`R` 是这一阶段的分析结果，可用于诊断与语言服务。无需把每个节点的求解过程保存到产物。需要具体类型实参的条件在 HIR 具体化边界完成。`scoop-hir` 提供数据及必要的引用、格式表示，语言规则由 HIR lowering 负责。

[现有完成性分析](../../compiler/hir-lower/src/stmt/flow.rs)中的顺序、循环目标和清理组合可沿用其控制流语义。但它对能正常完成的表达式只给出 `Fallthrough`。§5 要求同时保留可能的异常出口以及相应家族，`Nothing` 路径也要根据真实操作区分抛出、跳转和无出口。仅用完成性判断会漏掉 §6.4 中进入 finally 的唯一路径。

`hits`、`emit` 与 `N_f` 只供 HIR 的效应分析使用。它们不引入运行时判定，不改变语言已有的完成性、返回类型或初始化检查。也不能据此删除真实分支、展开路径或挂起点。MIR 继续区分普通与挂起调用、GC 契约和真实异常边。不得从空行或消除的 `Throw` 推导 LLVM 的 `nounwind`、`memory(none)`、无 safepoint 或可删除调用。普通类型实参和执行契约相同、只有行实参不同的调用共用同一个单态化实例。行与出口条件不进入 mangle、物理 ABI、RTTI、TypeDescriptor、vtable 或接口槽身份。

### 9.2 跨 Cone 的信息

公开行中的所有类型按声明的可见域检查。行只出现在供 HIR 使用的签名中。即使函数带有 `@Export`，单纯出现在行中的类型也不占用原生参数或返回槽，无须对它们应用原生导出布局规则。默认表达式里的闭包按定义点的形参契约捕获，先前形参在默认模板中的局部绑定和正文里的绑定具有同一契约。

导出接口保留可引用的效应声明、类型实参、载荷类型、处理可见性、别名展开与来源。对每个可调用签名，消费方需要以下信息。

- 量化行参数的绑定身份、缺席条件、参数与结果内部的函数契约、发布行和 `using` 入口序列。§7.2 的每个 `emit` 保留输入参数位置、触发集合和输出集合，按声明 ID 和绑定位置引用，不依赖显示名称。
- §5.3 允许直接调用使用的 `N_f`，按常量和参数对应的触发集合表达。具体实现的正常条件只附着于该实现，不能把它作为开放槽位的承诺。即使导入了基类或接口默认实现的正文，虚调用仍使用槽位的 `P` 和静态结果类型给出的 `mayReturn(T′)`。
- 若有默认表达式，分别保留它的立即行、正常出口条件和结果契约。必要模板保留已解析的处理项、查询和实际类型条件。默认值在使用点只计入一次。
- 仍依赖普通类型实参的键相等条件、擦除后读写要求和其他允许在具体应用处检查的条件。跨 Cone 同样遵守 §3.4，不可通过泛型字段、catch 绑定或共享存储缩小行。

生产方完成通用检查，将 §5.5 的最终共同契约、§6.6 的交付上界和 §7.6 的局部放宽计入发布结果。消费方按调用方式选择契约，在调用点替换、精确化简，再检查本次实参和仍依赖具体类型的条件。分量内的来源事实、配对过程、私有出口图和 handler 正文无须随签名导出。下游不从优化正文重新推导更窄的结果。

例如，消费 `translate` 时按实参行决定 `emit` 是否产生 `B`。消费 `returnOnA` 时还要用 `N_f` 限制后继。消费 `recover` 时须沿用已放宽的上界，不能因为能看到内联正文就取得更强保证。行、条件项和正常返回条件的改变都属于源码接口变化，随现有依赖更新规则处理。纯机器链接不执行源码语义分析。

### 9.3 诊断与语言服务

优先在义务产生处报告实际行、要求、违反项及一条短的传播路径。对 `Throw` 区分原样传播、命中后产生和清理替换。触发条件导致失败时给出实参行中命中的部分及它产生的标签。保守放宽导致失败时指出保留了哪个上界，不把“无法排除”说成“一定发生”。若来自任务，指出实际交付位置。缺失绑定同时显示需要的键和附近不匹配的键。

- 逆变参数不兼容时，标出实参、共同许可和收紧该许可的来源。例如 §5.5.2 的诊断应指出 `::invokeNow` 要求空行回调。若递归依赖需要显式契约，指出形成环的具体类型位置。
- 虚调用后的代码导致失败时，说明所用槽位允许正常返回。不能把基类正文中只在某一条件下返回当作全部实现的保证。
- 区分正向输入冲突、缺少最小分配和正向实例未通过后置检查。最后一种指出实际选择的行与失败的完整义务。

```text
error: Blocking is forbidden in showProfile
  showProfile -> loadProfile -> readProfile
  introduced by the open effect row of readProfile

error: missing binding Context<Service> at main
  main -> initialize -> report
  provided Context<ServiceImpl> does not match Context<Service>

error: callback effect conflicts with Blocking !in E
  second requires {IO, Blocking} in sequence

error: ambiguous effect argument for combine
  Blocking in c can be supplied by either E or F

error: Throw<B> escapes mix
  maybe may throw A
  finally replaces the pending exception with B

error: Throw<B> is forbidden at the call to translate
  block may throw A
  the handler in translate maps Throw<A> to Throw<B>
```

`combine` 的例子假定去掉了禁止条件，`mix` 和 `translate` 的例子假定相应边界禁止 `Throw<B>`。若输入超出 §7.3.3 的推断范围，应指出需要显式契约或独立输入的位置。

跨 Cone 只能展示可用的导出签名和来源，在最后一个可见声明处停止。递归路径标明循环并停止展开，不为每次迭代重复报错。语言服务和文档生成复用 HIR 的发布行，区分显式上界、推导结果、立即调用和返回函数的潜在行。

| 编译器诊断 | 检查的义务 |
| --- | --- |
| `E1130` | 效应声明、键、行参数及使用位置是否合法 |
| `E1131` | 正文是否满足发布上界及禁止项 |
| `E1132` | 函数值、存储、类型视图和递归推导是否具有可证明的契约 |
| `E1133` | 调用点的行实参是否可推导、是否满足完整的约束 |
| `W1130` | 实际的可执行入口可能有异常逸出，按项目设置决定是否拒绝输出 |
| `E1134` | 所选程序入口或启动初始化器是否泄漏其边界禁止的效应 |
| `E1135` | 覆写是否满足继承槽位的效应契约 |

传播路径只在 HIR 的稳定复查中收集。顺序、分支、处理器与清理按 §6 过滤来源。每条路径只说明一种可能的来源，遇到虚槽、间接调用、显式发布上界或跨 Cone 签名时即停止向下展开。路径不参与行的相等性、递归收敛判断和接口序列化。入口选择只消费对应的本地诊断信息。

## 10. 评审与验收

### 10.1 规则与验收重点

对以下边界同时检查成功路径与应当拒绝的程序。

| 决定 | 本文采用的规则 | 评审时重点看什么 |
| --- | --- | --- |
| 默认出口检查 | 推导全部可捕获异常，`main` 允许行为标记、异常默认告警、必需项报错，`appInit` 强制 `!{}`，eager initializer 禁止 `RecoverableException`、`ResourceUseException` 两个家族、所有 required 标记及必需绑定 | 异常分类、双失败包装、直接继承 `Throwable` 的其他失败 |
| 泛型异常处理 | 保留由单个输入元素触发固定输出的 `emit` 及相应出口条件。稳定输入按相同结果汇集后才放宽 | 空回调不触发转换，原样重抛保留命中集合，分组不改变稳定节点的结论 |
| 正常返回 | 直接确定且从正文推导发布行时使用 `N_f`。未确定实现的调用按结果类型取上界 | 开放成员有正文、接口有默认实现时也能覆盖覆写返回后的代码 |
| 递归推导 | 在有限位置按固定来源增长，只对正向规则承诺最小闭包 | 受限合取的逐对传播、访问顺序无关、条件变化激活依赖 |
| 返回函数的许可 | 来源稳定后对逆变位置求交，不变位置双向检查。无法分离的依赖使用显式契约 | 条件新增返回路径时不能沿用先前宽许可 |
| 跨任务失败 | 在各实际交付位置分别计入，未知失败用 `Throw<Throwable>` | 局部捕获与作用域失败、取消、原始挂起和排队回调 |
| 谁能提供或处理 | 无载荷标记默认不可消除，数据默认可提供，可在声明上限制 `handle` 的可见性 | 公共效应是否允许第三方库实现处理边界，核心库和平台库的依赖方向 |
| 多项绑定 | 先在外层求出所有值，再安装，列表内重键报错 | 确保异常、提前退出、嵌套和泛型替换后的行为明确 |
| 泛化与推断范围 | 直接回调形参可自动泛化。对固定掩码与独立上界下的正向输入联合求最小解 | 多尾项的唯一解、歧义与冲突，以及需要显式签名的情形 |
| 精确键与载荷 | 普通键不包含行精化，必要时拒绝不安全的精化丢失。值载荷采用普通托管装箱 | 现有函数键的使用方式、可写嵌套、装箱成本和跨目标表示 |

### 10.2 相关规范与迁移顺序

修改效应系统时保持下列规范和调用方同步。

1. [语言规范](../specs/SCOOP-SPEC.md) §3.2、§8.1～8.8、§9、§11.7、§11.9、§11.18、§12.3～12.4 及相关 FFI 声明。依据 §8.3 传播中间函数的静态需求，更新覆盖、函数类型、控制流出口和入口约束。
2. [编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md) §2.1～2.3、§2.6、§2.9、§2.11、§2.13、§2.16、§2.20。规定 HIR 量化签名、条件项与正常返回条件的导出、擦除和绑定键投影，列出需要更新的源码接口与产物格式。
3. [运行时规范](../specs/SCOOP-RUNTIME-SPEC.md) §5、§7～9。明确动态绑定的键、值表示、任务和回调语义，保留现有异常展开和未捕获出口。
4. 按同一工具链重建 core、测试库与实际依赖，迁移用户态 `context` 源码、语言服务、格式化、文档工具和示例。遵循[编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)，不为旧语法和旧产物维护第二条通路。

### 10.3 可观察结果

下表给出可观察的验收条件。语义与库行为优先用 Cone 测试。失败诊断、跨产物、IR 与必须由外部进程控制的入口退出使用对应专测。

| 类别 | 正例 | 反例或对照 |
| --- | --- | --- |
| 语法与绑定 | 泛型载荷推断、多个项、别名、同名跨包、嵌套箭头 | `CurrentUser = user`、错误载荷、重键、循环别名、不可见处理位置 |
| 行计算 | 空行、开放行、嵌套差集、缺席、同变量不同掩码 | 上界过窄、未确定声明误作空行、把 `forbids` 当作删除 |
| 条件项 | `translate { Unit }` 和 `wrapper { Unit }` 都是空行。传入 `a` 得 `b`，直接传入 `b` 也保留 `b` | 误把上界允许命中当作无条件触发、将两条独立转换的触发和输出分别取并 |
| 条件出口 | `after` 与 `restore` 在 `E = ∅` 时都无 `B`，在 `E = a` 时都有 `B`。`both` 先收到 `A` 再收到 `B` 时保留旧 `C`，两次收到 `A` 时保留清理抛出的 `A` | 错把 handler 空行当作没有正常出口、只限制新异常、在清理或挂起时丢失返回值和跳转条件 |
| 规范化顺序 | `afterChoice` 只传入 `b` 时不新增 `C`。拆分、合并或交换同一输出的 `emit` 项得到相同结果 | 先对两个 `Fall(Unit)` 分别放宽，或把不同目标与不同结果混在一起 |
| 条件约束 | 固定过滤、嵌套替换、空输入和单元素包含、最大行检查禁止项 | §7.4.3 的 `(a, b)` 不能通过。只检查最大输入、从 `emit` 反推行、把两个非空测试合成一个集合交 |
| 保守上界 | `recover` 保留 `F`，同一 handler 中的固定行为仍有条件。未知匹配同时保留可能的未捕获部分 | 把整个结果放宽成 `Ω`、为了通过检查扩大允许的效果、按未稳定的条件剪枝 |
| 表达式、块和函数 | §6.4 的每层结果、默认值按需执行、带标签跳转、清理后返回闭包 | 只看末尾 `Unreachable`、提前退出后仍加入后续调用、把会返回的调用当成不会抛出 |
| 调用行推断 | §7.3 中单尾项共享下界、多尾项唯一解、含外层行的转发 | 区分无最小分配、无候选冲突、只有逆变位置和 §7.3.3 中未通过复查的实例 |
| 高阶结果 | 自动泛化、同一函数两次独立实例化、清理覆盖返回值。`selectCallback` 的共同许可为空 | 拒绝 `k { throw B() }`、不变位置只做单向检查、带逆变依赖的环沿用未稳定许可 |
| 递归与循环 | §7.5.5 即使最大行未变也传播触发项。§7.5.6 更换函数访问、来源到达和同批更新顺序，均得到 `F = G = p ∨ q` | 只更新异常集合、过早删除清理、漏掉较晚激活的 handler 或禁止项、按合并后的条件反复放宽 |
| 正常返回与分派 | 直接调用 `returnOnA` 保留条件。通过槽位调用 `step` 时在本地和跨 Cone 都应报告 `through` 可能抛 `C` | 对有正文的开放成员、默认接口实现或泛型上界分派错误使用正文的 `N_f` |
| 分量与签名边界 | [递归审查](RECURSION-REVIEW.md)中的重抛、同批新增、冗余透传与跨 Cone 组合给出一致结论 | 遗漏两次行替换才能到达的许可、经可写别名放宽契约、丢失虚调用的返回函数来源 |
| 捕获与清理 | 子类过滤、直接重抛、内部捕获后恢复、局部和外层循环跳转 | 兄弟 catch 误消除、无入口的 finally、清理返回值自身失败、`handle(Throw<X>)` |
| 回调与擦除 | 收紧实现、固定字段契约、同一普通身份复用 | 覆写扩大效果、泛型 catch 或共享 companion 取得不安全行、`Any` 和可写别名绕过检查 |
| 数据与退出 | 同载荷不同键、接口视图、泛型、`Some(None)`、值复制、嵌套退出和清理 | 只绑定实现类却请求接口、在旧绑定中初始化新值、返回后再读取未捕获的绑定 |
| 任务和调度 | 挂起后在原处捕获、注册快照、实际父作用域接收失败、GC 移动后取回同一对象 | 捕获 `await` 后误删作用域失败、未等待子任务、取消被误吞、注册处 catch 误消除排队失败 |
| 入口与产物 | 只靠导出签名及默认模板、跨 Cone 传递 `emit` 和 `N_f`、放宽结果一致、机器实例复用 | `use` 双失败逃过入口检查、默认入口与严格入口的区别、同名库函数与早于 `main` 的 eager 初始化、公开行泄漏私有声明、只改依赖行后应出现新诊断 |

入口与跨库诊断见[效应语言用例](../../tests/fixtures/language/effects/)和[原生应用入口反例](../../tests/fixtures/compiler-correctness/native-app/negative/)。行代数、控制流和递归求解见 [HIR 测试](../../compiler/hir-lower/src/tests/effect_rows.rs)。绑定迁移复用[现有 Context 语言用例](../../tests/fixtures/language/context/)、[core 查询行为测试](../../sysroot/src/scoop.core/consumer-tests/tests/context/query.scoop)与[阻塞任务实现](../../sysroot/src/scoop.core/platform/native/coroutine_blocking.scoop)中的真实组合。将原先故意漏掉必需绑定的运行测试按目的拆为编译诊断和可选查询行为。另以少量编译器专测确认纯标记处理不生成运行时操作、行及条件不进入具体机器签名也不产生运行时分支，实际绑定仍能跨清理、挂起和回调正确恢复。
