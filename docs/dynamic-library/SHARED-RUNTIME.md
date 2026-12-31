# Scoop 动态库如何共享运行时和对象

> **实现进度**　macOS、Linux、Windows、iOS、Android 和 HarmonyOS 已支持动态库独立交付、启动时组合与运行时加载。实际接口和命令见[使用说明](USAGE.md)，各阶段的设计见[独立模块](MODULES.md)。下文保留早期调研背景与实验结果。

调研基线为 `2eddc691f`（Scoop 0.1.4）。macOS ARM64 实验已在两种宿主下验证跨库传递具体对象和接口。移动 GC 改变了对象地址，两个库仍认出同一个对象。调研时已有 [native-app 设计](DESIGN.md)，当时尚未实现 `@Export` 和多模块启动。

## 1. 建议先交付什么

**把同一进程内相互传递 Scoop 对象的模块当作一个 Scoop 程序，允许它分布在多个原生二进制文件中。** 它们共用一份 runtime、一份 `scoop.core`、一个移动堆、一套线程与精确根登记。各库可以独立编译。第一步在最终链接时确定参加的模块，在第一个托管初始化器之前一次登记，之后可以由任意已登记模块发起调用或 GC。

| 使用场景 | 谁启动 | 业务如何调用 |
| --- | --- | --- |
| Scoop 可执行文件 + A、B | 编译器生成的程序入口先登记自身和依赖，再运行 `main` | 正常 `import`、函数调用、传对象、接口分派、抛出和捕获 |
| C、Swift、ArkTS 等宿主 + A、B | 宿主装载一组库，调用一次生成的 C 启动入口。启动库可以很小 | C 调用 A、B 各自导出的 C 符号，也可使用函数表。A 返回对象句柄，C 交给 B。B 在 Scoop 内直接回调 A |
| 宿主自行挑选一批已发布的库 | 在第一次托管调用前收集每个库的描述符，显式启动这批模块 | 复用相同调用和 GC 契约。要求库能独立交付，见第 6 节 |
| 程序已经在运行，又发现一个插件 | 需要真正的增量登记和发布 | 单独实现，见第 7 节。首版不用为它改动每次调用或 GC 的热路径 |

共享限于同一进程、同一运行时实例。两个独立进程之间仍需 IPC。宿主自带的 JVM、JS 引擎或其他内存管理机制各自工作，双方通过显式持有和释放引用配合。

首版建议支持**导出 Scoop 具体类型和接口、Scoop ABI 函数、可指定调用约定的 C ABI 函数**。两种函数都要求签名中出现的每个具名类型已导出，仅豁免明确列出的 core 基础类型。库内部可以继续使用泛型。保留现有单库 `native-app` 的部署方式，多库产品统一选择共享方式。

把几个现成的 `native-app` 直接装进一个进程，哪怕每个初始化入口都能调用，也不能互传托管引用。每份私有 runtime 只了解自己的根、线程和句柄槽，两个相同的句柄数值甚至可能指向不同对象。把 runtime 静态链接到 Scoop 主程序、要求所有库从主程序找符号，又会把这项工作转嫁给非 Scoop 宿主。两类宿主统一依赖一份共享基础库，既能保持类型身份，也能让 C 宿主只负责装载和调用。

## 2. 实验做到了哪一步

在仓库外构建本提交的驱动、编译器、链接器、core 和 runtime，使用项目配套 LLVM / LLD 22.1.8 和 Apple Clang。两个根均用 `--release --export-ir off --enable-gc-stress --enable-startup-stats --keep-symbols` 构建。先构建正常 executable 和 native-app 基线，再对**每个根最终选中的机器对象**重新分组链接。实验修改了 Mach-O 装载范围收集，复用了现有 GC、线程、异常、接口、句柄、启动网关和完整的逻辑 image 表。没有在源码中模拟 `@Export`。

```text
Scoop 可执行文件                  C 宿主
     │                             │ dlopen + scoop_app_init
     │                             ▼
     │                       libFront.dylib
     └──────────┬──────────────────┘     两种入口分别运行
                │
     ┌──────────┴──────────┐
     ▼                     ▼
libProducer.dylib     libConsumer.dylib
 A 创建 Packet、Step    B 消费 Packet、调用 Step
     │                     │
     └──────────┬──────────┘
                ▼
       libContract.dylib     Packet、Step、Stop
                ▼
    libFoundationProbe.dylib   runtime + core
```

两种产品各含 5 个逻辑 Cone image。每个产品从原本的一个 OS 模块拆为五个，外部 C 宿主本身不计入登记。A 与 B 共同依赖基础库和契约库，彼此没有直接链接依赖。实验中 `libFront` 使用已有的 `appInit` 组装函数表，只有它对宿主导出 `scoop_app_init`。

1. A 创建初值为 40 的 `Packet`，存入 A 的静态根。A 还返回 `Step` 接口，实际实现为 A 私有的 `Add`。
2. Scoop 宿主直接把两个值交给 B。C 宿主从 A 的一次性回调取得两个独立的 `GcHandle`，在新建的 pthread 上调用 B 的回调。B 先触发 GC，再消费两个句柄。用 `dladdr` 确认回调地址分别在 A、B。
3. B 经 `Step.apply` 进入 A。A 在 B 的栈帧仍存活时触发 GC，把同一对象的值加到 42，返回给 B。B 在调用前后分别短暂 pin 读取地址数值，随即 unpin，**收集时没有固定这个对象**。移动压力组中两次数值不同，`===` 仍成立，A 的静态根也指向搬迁后的同一对象。
4. B 经接口再次进入 A，A 抛出契约库的 `Stop`，B 按具体类型捕获，收集后继续读取并返回 42。C 宿主还验证重复启动返回 `ALREADY_INITIALIZED`。

| 拆分后的程序 | 实际登记模块 | 类型 / callable / GC 返回 PC | 结果 |
| --- | ---: | ---: | --- |
| Scoop 宿主 | 5 | 27 / 32 / 80 | 直接传参、分派、异常、静态根和身份均通过 |
| C 宿主，先 A 后 B | 5 | 55 / 63 / 138 | 两个句柄跨线程交接，结果 42 |
| C 宿主，先 B 后 A | 5 | 55 / 63 / 138 | 同上 |

三个场景各运行正常、`SCOOP_GC_STRESS_MOVE=1`、`SCOOP_GC_STRESS_MINOR=1` 三组，每组启动五个新进程，**45/45 通过**。移动组的 15 次均观察到 `Packet` 地址变化。每次只有一条启动统计。minor 组验证该配置下的行为，没有逐次断言实际 minor 次数。C 的两个回调先后执行，没有并发修改对象。

**拆库时遇到了两处意外的反向引用。** 按原 Cone 分组时，core 的一张分派表引用了契约 Cone 提供的函数，两者都是弱符号。基础库独立链接报未定义符号。把该函数的整个目标文件连同 GC 表和登记放入基础库后成功。外部宿主版本还出现了 B 的回调代码引用 A 提供的类型描述符弱符号，将其唯一实现放入共同契约库后，B 无需依赖 A。这解释了为什么即使不开放共享泛型，仍须在构建时处理编译器生成的共享实体。

实验按固定样例手工分配对象，按预定模块名收集装载范围，内部符号导出也比产品所需更宽。没有实现独立发布后的拼装、启动后加载、卸载、自动生成导出接口或跨版本兼容性。这里的两个 `dlopen` 顺序都发生在首次启动前。Linux、Windows 和移动设备尚未实测。

## 3. 现有代码能复用什么

| 位置 | 现状与改动重点 |
| --- | --- |
| [语言规范 §12.3～12.5](../specs/SCOOP-SPEC.md#123-静态exact依赖图)、[图读取](../../compiler/slib/src/program_link/graph.rs) | 每个最终根有完整、单版本、无环的精确依赖图。保留一张图，增加每个定义最终放在哪个二进制文件中的决定 |
| [选取物理实现](../../compiler/linker/src/program/selection.rs)、[可达性](../../compiler/linker/src/program/selection/reachable.rs)、[生成 image](../../compiler/linker/src/startup/images.rs) | 已能按 Strong / ODR 选出唯一定义并构造五张登记表。增加导出作为保留根，选择后再分库 |
| [启动](../../runtime/src/startup.c)、[依赖排序](../../runtime/src/image/dependencies.c)、[发布](../../runtime/src/image/active.c) | 只启动一次，逻辑 image 必须从一个根可达，发布一次。首版保留一个入口根，库本身不再各自启动 |
| [Mach-O](../../runtime/src/platform/image/macho.c)、[ELF](../../runtime/src/platform/loader/linux_elf.c)、[PE](../../runtime/src/platform/image/pe.c) | 目前按 runtime 自身地址找到一个模块。改为按链接计划显式给出的模块内锚点收集全部实际装载区间，包括有托管代码的主程序 |
| [GC 表](../../runtime/src/image/stackmaps.c)、[扫栈](../../runtime/src/gc_binding/stack_roots.c)、[静态根](../../runtime/src/gc_binding/roots.c) | 已按实际返回 PC 建索引并扫描登记的静态槽。给定完整地址范围和唯一定义后，收集器不需要区分调用跨过几个库 |
| [类型判断和接口查找](../../runtime/src/rt.c)、[句柄](../../runtime/src/gc/handles.c) | 类型关系依赖实际 TD 指针，句柄是运行时槽位及代际。重复的 TD 或各库各有一张句柄表都会破坏互操作 |
| [编译器使用的运行时符号](../../compiler/lir/src/runtime_abi.rs)、[快速分配](../../compiler/codegen/src/function/gc/allocation.rs)、[线程地址](../../compiler/codegen/src/function/thread_address.rs) | 生成代码会直接访问 TLS、world phase、GC epoch、页表和异常状态。必须统一数据与 TLS 的提供者。只导出分配和收集函数会漏掉这些访问 |

当前代码和[运行时规范 §2.8](../specs/SCOOP-RUNTIME-SPEC.md#28-多-image-登记与启动-abi)采用 runtime contract 38、metadata ABI 12。[实现规范 §2.14](../specs/SCOOP-IMPL-SPEC.md#214-runtime-image-与初始化)的 34/11 和运行时规范 §2.8.1 的 36/12 是旧描述。正式设计时先统一引用，按实际变化更新启动和产物 ABI。实验复用了现有记录布局。

## 4. 用 `@Export` 约束跨库 API

建议在 library Cone 上增加动态输出选择。普通 `public` 仍控制语言可见性，`@Export` 决定哪些公开声明能由另一个二进制文件直接使用。静态链接在同一文件内的 Cone 维持原有可见性。动态消费者依然通过精确 Cone 依赖和 `import` 用名字，在编译时完成重载选择。

### 4.1 三种导出

| 声明 | 建议写法 | 消费者得到什么 |
| --- | --- | --- |
| Scoop 类型或接口 | `@Export` | class、struct、interface、enum、object 的精确类型身份和公开成员，包括公开 companion 的方法和属性。类型声明不指定 `abi`、`name` 或调用约定 |
| Scoop ABI 顶层函数 | `@Export` 或 `@Export(abi = "scoop")` | 可从其他 Scoop 模块导入的托管函数，按原始声明身份决定机器符号 |
| C ABI 函数 | `@Export(abi = "c", name = "pair_swap")`，可配 `@CallingConvention("cdecl")` | 可由 C 链接或按名称查找的入口，以及与之匹配的 C 头文件声明 |

建议函数默认导出 Scoop ABI，显式写 `abi = "c"` 才生成对外的 C 符号。C 名称省略时取声明名，显式名称须非空且不含 NUL。重载要分别指定不冲突的 C 名称。同一个声明只选一种导出，重复标注、未知 ABI、给 Scoop 导出指定 C 名称或调用约定、同时标记 `@Extern` 与 `@Export` 都在声明处报错。同一业务需要两种入口时，用两个函数共用一份实现。C 导出的正文在库内仍可普通调用。

下面演示同一契约库、两个独立的实现库和一个 Scoop 宿主。为突出边界，省略各文件的 package 和 import。第 2 节的实验另含异常、静态根和 C 宿主。

```scoop
// Contract
@Export
public class Packet public constructor(start: Int) {
    public var count: Int = start
        private set(next) { field = next }

    public fun add(delta: Int) {
        count += delta
    }
}

@Export
public interface Step {
    public fun apply(input: Packet): Packet
}

// A
private class Add : Step {
    public override fun apply(input: Packet): Packet {
        input.add(2)
        return input
    }
}

@Export
public fun makeStep(): Step = Add()

// B
@Export(abi = "scoop")
public fun runStep(step: Step, input: Packet): Packet = step.apply(input)

// Host
fun main() {
    val p = Packet(40)
    val result = runStep(makeStep(), p)
    if (result !== p || result.count != 42) throw IllegalStateException()
}
```

在同一个 Contract 中，还可以用 enum 表示收件状态，用 object 保存最近一次投递。`Delivery` 的伴生对象和它的成员都不用重复写 `@Export`。

```scoop
@Export
public enum Delivery {
    Empty,
    Ready(Packet)

    public val isEmpty: Boolean get() = when (this) {
        case Empty -> true
        case Ready(_) -> false
    }

    public companion object Factory {
        public val initial: Delivery = Delivery.Empty
        public fun wrap(input: Packet): Delivery = Delivery.Ready(input)
    }
}

@Export
public object Inbox {
    public var latest: Delivery = Delivery.initial
        private set(next) { field = next }

    public fun publish(input: Packet) {
        latest = Delivery.wrap(input)
    }
}
```

A 调用 `Inbox.publish(p)` 后，B 可读取同一个 `Inbox.latest`，用 `when` 取出 `Ready` 携带的原对象。`Delivery.wrap(p)`、`Delivery.Factory.wrap(p)` 和 `Delivery.Companion.wrap(p)` 调用同一个方法。`Packet` 同时出现在变体载荷和工厂方法中，仍须单独导出。

再看一个按值传递具体类型的 C 导出。下面两处 `@Export` 分别导出 Scoop 类型和 C 函数。`@CLayout` 只规定内存布局。

```scoop
@Export
@CLayout
public struct Pair64(val x: Long, val y: Long) {
    public constructor(n: Long) : this(n, n) {}
    public val isDiagonal: Boolean get() = x == y
    public fun swapped(): Pair64 = Pair64(y, x)
}

@Export(abi = "c", name = "pair_swap")
@CallingConvention("cdecl")
public fun swap(p: Pair64): Pair64 = p.swapped()
```

Scoop 消费者可以调用 `Pair64(1L)`、`Pair64(1L, 2L)` 和 `p.swapped()`，也能读取 `p.isDiagonal`。这些成员不自动生成 C 符号。C 头文件给出记录定义和显式导出的 `Pair64 pair_swap(Pair64 p)` 原型，按目标标注调用约定。删除 `Pair64` 上的 `@Export`，即使 C 布局完全相同，`swap` 的签名也不合法。删除 `@CLayout` 则仍可导出 Scoop 类型，但该类型不再满足 C 按值传递的要求。

**示例验证。** 去掉提案中的 `@Export` 和 C 入口上的 `@CallingConvention`，保留 `@CLayout`，在本机 Scoop 0.1.3 按 Contract、A、B、Host 四个 Cone 普通链接运行。以下结果只验证已有的跨 Cone 语义，未验证动态导出。

- `Packet` 的构造和接口调用、`Pair64` 的两种构造、计算属性与字段交换均通过。A 向 `Inbox` 投递对象，B 调用 `gcCollect()` 后从枚举中取回同一对象。两边取得的 `Delivery.Factory` 和 `Delivery.Companion` 引用相同，三种路径都能调用 `wrap`。
- 另给 class、struct、interface、enum 和 object 各声明一个公开 companion。读取五个 `const val` 并构造枚举变体后，初始化计数为 0。随后逐个由 A 调用方法更新状态，B 读取对应属性，每个 companion 恰好初始化一次。
- 反例中，写入私有 setter、访问 internal 构造函数或 internal companion、调用 `Inbox()` 均被拒绝。

### 4.2 导出边界必须闭合

**class、struct、interface、enum 和 object 整体导出，公开成员的签名逐个检查。** 类型标记 `@Export` 后，全部公开方法、属性和适用的公开构造函数自动以 Scoop ABI 导出。该类型直接声明的公开 `companion object` 及其全部公开方法和属性也随之导出，无需逐个标记。每个公开重载都参与检查，即使没有调用方。任何一个公开签名不合法，编译器在对应类型处报错，整个类型导出失败。顶层函数仍须单独标记。

上例的宿主可以构造 `Packet(40)`、调用 `p.add(2)` 和读取 `p.count`，只有类内可以写入 `count`。B 可以调用 `Step.apply`。导出 `Step` 并不会自动导出签名里的 `Packet`。

除列明的 core 基础类型外，导出签名递归引用的每个具名类型都必须由定义方标注 `@Export`。编译器不把签名提到的类型自动提升为导出。该规则同时适用于 C ABI 和 Scoop ABI 的导出，包含其他 Cone 的类型。仅用 `@Extern` 引入第三方 C 库时维持现有规则。

| 从哪里开始检查 | 沿哪些类型继续检查 |
| --- | --- |
| 导出函数或方法 | 所属类型、接收者、每个参数及结果，包括推导出的结果类型 |
| 公开属性 | 声明或推导出的属性类型，覆盖 getter 结果和公开 setter 的参数。计算属性和构造参数声明的属性同样检查 |
| 公开构造函数 | 每个主、次构造函数的全部参数，包括同时声明私有属性的参数。构造参数和同名属性的可见性分别判断 |
| 导出的具名类型 | 显式基类、实现或继承的全部接口、全部公开成员和完整接口槽签名，包括有默认实现的槽 |
| struct 和 enum | struct 的全部字段类型，普通 enum 每个变体的位置载荷和具名字段类型，整型枚举的底层整数 |
| object 和公开 companion | 基类、实现的接口、公开方法及属性签名。伴生对象的接收者由宿主一并导出，方法返回的其他具名类型仍各自检查 |
| 允许跨界的包装及回调 | 每层类型实参、指针目标、函数指针的各参数和结果。先展开透明别名，再按原声明身份检查 |

- **core 例外列举到类型。** 建议首批为 `Int8`、`Int16`、`Int`、`Long`、`UInt8`、`UInt16`、`UInt`、`ULong`、`Boolean`、`Char`、`Float`、`Double`、`Unit`、`String`。按 core 精确身份匹配，别名 `Int32` 展开为 `Int`，用户的同名类型没有豁免。`Any`、集合以及其他 core 声明不自动放行。基础类型本身免标不代表其成员也自动导出。
- **可见性。** 沿用[语言规范 §9.1.5](../specs/SCOOP-SPEC.md#915-可见性与annotation) 的有效可见性。`@Export` 不提升 `internal`、`protected` 或 `private` 成员的权限。公开 `val` 只读，公开 `var` 仅在 setter 也公开时可跨库写入。类属性通过公开访问器操作，底层存储和委托对象保持原有可见性。
- **构造。** 首批支持非泛型 final class 和非泛型 struct。class 要允许外部直接构造，需显式写 `public constructor`，省略可见性的构造函数和隐式零参构造函数仍为 `internal`。struct 主构造函数和只读字段随公开类型导出，次构造函数按自身可见性导出。没有公开构造函数的类仍可由导出工厂返回。
- **接口。** 非泛型接口上的 `@Export` 覆盖公开的抽象方法、默认方法及属性访问器。父接口也必须导出，继承的成员复用父接口已检查的签名。私有辅助方法保持私有。实现类的 `override` 无需标记即可通过接口调用。
- **枚举。** 首批支持非泛型普通枚举和整型枚举。按[语言规范 §4.2](../specs/SCOOP-SPEC.md#42-enum)，全部变体随枚举导出，保留构造、模式匹配和穷尽性检查所需的信息。变体无需单独标记，公开方法和计算属性遵循同一规则。普通枚举含引用的载荷按实际变体扫描，跨库传返和 GC 回写沿用 Scoop 值类型规则。
- **单例。** `@Export public object Inbox` 同时导出其类型和单例值，调用者通过 `Inbox` 访问同一实例，不新增构造函数。公开属性遵循各自的读写权限。
- **伴生对象。** 五类宿主都适用。按[语言规范 §9.1.3](../specs/SCOOP-SPEC.md#913-objectcompanionnested-declaration与全局初始化) 的名称解析规则，未命名和具名的公开 companion 随宿主自动导出，方法、属性和 `const val` 保持原有访问方式。仅在现有转发规则允许时使用 `Host.member` 简写。`internal` 或 `private` companion 的成员保持原有访问范围，即使成员写了 `public`。其他嵌套类型仍是独立声明，出现在导出签名中时须自行标记。
- **C 指针。** 建议把 [core 的三种内建指针](../../sysroot/src/scoop.core/src/ffi.scoop) `Ptr`、`FunPtr`、`GCLeafFunPtr` 的外层表示列为 C 签名专用的基础类型例外。否则对 `Ptr` 整体标记 `@Export` 会连带导出 `cast<U>` 等泛型方法。指针目标和回调签名仍逐层检查，例如 `Ptr<Header>` 仍要求导出 `Header`。
- **句柄。** `GcHandle` 和 `PinnedPtr` 由 core 在定义处显式导出，限定在已有固定表示和合法的具体实参上。只传递其 ABI 值，不导入泛型正文或在调用方生成共享实例。若开放可空指针，同样要求 core 导出 `Option` 并检查内层类型。
- **函数。** 首批接受公开、具名、非泛型、非挂起函数。显式 C 导出限定有正文的顶层函数。类型整体导出时，公开成员也遵守首批签名限制。遇到泛型方法、一般泛型实例（含 `Box<Int>`）、默认实参、`vararg`、隐式 Context 参数或托管函数值，直接在相应声明处诊断，不跳过该成员。新增签名形式时也要检查其实际边界类型，例如 `vararg T` 的 `Array<T>`。
- **C 表示单独判断。** 即使类型都已导出，还要满足[语言规范 §13.8](../specs/SCOOP-SPEC.md#138-ffi-abi) 的 C-FFI-safe 规则。整型枚举可按底层整数传递。普通枚举、`String`、class、interface、object 和 companion 不能直接传给 C。`Unit` 只作 `void` 结果或 `Ptr<Unit>` 中的 `void *` 目标。按值传递的记录还须满足 [§13.5](../specs/SCOOP-SPEC.md#135-clayout)。自动导出的成员均不生成 C 入口。
- **实现细节。** `makeStep(): Step` 可以返回私有的 `Add`，使用者只能按已导出的 `Step` 调用。对象的 TD、扫描和分派仍要保留。按引用传递的类可以在私有字段中使用 `List<PrivateItem>`。这些实现细节没有出现在公开签名或对外的值布局中。纯 Scoop 异常沿现有语义传播，外部要具名捕获的类型须导出，所用 core 异常基类也由 core 显式导出。无需遍历函数体推导异常清单。

**检查时机。** 提供方在 HIR 解析完类型和接口义务后、C 表示转换或符号裁剪前检查所有导出，包括没有本地调用者的声明。按精确类型和所检查的边界种类记录已访问节点，合法递归如 `Node` 的方法再次返回 `Node` 可终止。跨 Cone 复用依赖提供的导出信息，re-export 和类型别名均不能改变原声明的导出状态。消费者调用未导出成员时定位到使用处。

| 反例 | 首个诊断位置及原因 |
| --- | --- |
| `@Export public fun f(x: T)`，`T` 仅标记了 `public` | 参数 `x` 的 `T`，提示在类型定义上标记 `@Export`，附定义位置 |
| 已导出的 `Step` 声明 `public fun apply(input: Packet): Reply`，`Reply` 未导出 | 定位到返回类型 `Reply`，给出 `Step.apply → result → Reply`，提示导出 `Reply` |
| 导出类声明 `public constructor(private val config: Config)`，`Config` 未导出 | 定位到参数类型 `Config`。即使属性私有，调用方构造对象时仍要传入 `Config` |
| 导出 struct 的公开计算属性 `public val header: Header` 返回未导出的类型 | 定位到 `Header`，给出 `Record.header → Header`。计算属性不占用字段空间也要检查 |
| 已导出枚举的 `Ready(Packet)` 引用了未导出的 `Packet` | 定位到载荷类型 `Packet`，给出 `Delivery.Ready → Packet`，即使消费者只使用 `Empty` 也检查 |
| 已导出 object 的公开属性 `latest` 使用未导出的 `Delivery` | 定位到属性类型，给出 `Inbox.latest → Delivery`，私有 setter 不影响 getter 的签名检查 |
| 公开 companion 的 `wrap` 增加参数 `options: Options`，`Options` 未导出 | 定位到参数类型，给出 `Delivery.Factory.wrap → options → Options`，诊断指向真实声明 |
| 导出的 `@CLayout` 记录中嵌入未导出的 `Header` | 记录字段的类型，指出 `Request.header → Header`，即使 `Header` 本身具有合法 C 布局也检查 |
| C 导出接受 `GcHandle<Hidden>` 或 `FunPtr<(HiddenRecord) -> Int>` | 定位到嵌套类型。句柄投影成 `uint64_t` 或回调投影成代码地址都不能隐藏未导出类型 |
| C 导出直接返回 `String` 或已导出接口 `Step` | 结果位置违反 C 表示要求，提示改用显式句柄或改为 Scoop ABI |

### 4.3 编译器保留哪些东西

1. **Scoop 源码接口**只含可直接使用的导出声明。HIR 按类型的有效可见性选出全部公开成员，保留构造函数重载、属性读写权限和原始 typed identity。跨库普通代码不导入优化正文、不跨界内联，不因本地只见一个实现就把接口调用改成对其直接调用。
2. **实际机器依赖**以全部导出成员所需的入口为保留根，包括没有本地调用者的构造函数和访问器。按值构造或字段读取可直接使用既有布局，无需额外生成函数。沿真实引用保留 TD、扫描程序、分派表、适配入口、release hook、静态根、初始化 cell、失败槽和 GC 表。私有实现能通过表中地址调用，不要求把实现类或每个方法按名字导出给 loader。
3. **宿主 C 接口**为每个 C 导出生成具名入口与头文件声明，保留原生名称、调用约定和完整签名。需要函数表时可以在表中放同一入口的地址。单独导出 Scoop 类型或函数不会额外生成同名 C 入口。

对同一个 object 或 companion，所有库引用提供方的同一份单例根、初始化状态和失败根。`Delivery.wrap` 的转发绑定保留真实接收者，不能复制一份静态状态。首次非常量访问按现有规则初始化一次，失败后共享已记录的异常。仅导出声明、构造 `Delivery.Ready(p)` 或读取 companion 的 `const val` 都不触发 companion 初始化。

## 5. 两条调用路径

### 5.1 Scoop 调用 Scoop

跨库的直接调用按现有 typed Scoop ABI 导入已选实现。调用线程保持 managed，调用点保留普通 safepoint 和 unwind 边。接口仍为 `{object, itab}`，GC 只扫描并回写 object。B 通过 itab 中的槽间接进入 A，返回后照常读取搬迁过的活引用。无需逐次 attach、创建句柄或复制对象。ABI、调用者根与栈图遵守[实现规范 §2.4～2.5](../specs/SCOOP-IMPL-SPEC.md#24-lir)。

不能直接把导入写成 `@Extern(abi = "scoop")`。现有 [Scoop ABI FFI](../specs/SCOOP-SPEC.md#142-调用约定) 进入原生实现，禁止原生被调方把异常展开给托管调用方。这里调用的是另一段带栈图、可分配、可抛异常的托管代码，和普通跨 Cone 调用语义一致。

同一 exact type 的 TD 由一个提供方定义，所有导入、父类关系、`is/as`、catch、装箱和接口目录绑定到它。允许等价的 itab 片段有不同地址。对象身份比较只看对象。类型名相同、布局相同均不足以合并两个类型。[运行时规范 §2.1](../specs/SCOOP-RUNTIME-SPEC.md#21-managed-对象)

宿主反向调用也可以走这条路径。把双向协议放到共同的 Contract Cone，宿主实现 `HostServices`，调用 A 的导出工厂时传入该接口，A 返回 `Plugin` 接口。A 和 B 各依赖 Contract，依赖图仍然无环。实际对象可以互相引用，失去所有外部根后由同一堆追踪回收。

### 5.2 C 导出和调用约定

对 `@Export(abi = "c")` 生成一个按声明签名可直接调用的原生入口。以 `pair_swap` 为例，C 方可以直接链接，也可以按名字解析后用带正确调用约定的函数指针调用。入口负责检查模块已成功启动、进入托管线程状态、调用普通 Scoop 正文、拦截异常并恢复原线程状态。正文可以分配和触发 GC。单独导出一个符号不能替代第 6 节的启动流程。

**保持 C 原型准确。** 编译器不擅自追加错误参数、回调 cookie 或业务状态码。需要返回可恢复错误时，作者在签名中显式声明状态码和输出参数，在 Scoop 内将异常转换成该协议。建议把启动成功前误调入口或未处理异常逃至最外层 C 入口定为 fatal，避免编造合法返回值或让异常展开穿过 C 栈。目标 ABI 自身要求的隐藏返回地址仍由后端处理。

**复用 `@CallingConvention`。** 省略时选目标的默认 C 约定 `cdecl`。显式指定时只影响外部入口，不改变内部托管函数、参数中回调函数的调用约定或 GC 效果。当前[标注检查](../../compiler/hir-lower/src/annotations/functions.rs)只接受 `cdecl`，对非 extern 还要求 `@NoGC`。需要为有托管入口的 C 导出单独解析这个组合，保留原有静态回调的限制。不能把该入口声明为 `@GCLeaf`，从 Scoop 经 `@Extern(abi = "c")` 调用时走 NativeSafe。类型、Scoop ABI 函数和不支持该约定的目标都在标注处报错。

建议用 Linux x86-64 上的 `@CallingConvention("ms_abi")` 验收第一种非默认约定，同步支持 C 导入和导出。[Clang 的 ms_abi](https://clang.llvm.org/docs/AttributeReference.html#ms-abi) 可在这一目标选用 Windows 调用约定。[LLVM 调用约定](https://llvm.org/docs/LangRef.html#calling-conventions)要求调用点与被调入口匹配。此处的名称和目标范围是提案，尚未在 Scoop 落地。

在本机用配套 Clang 22.1.8 对 C 声明 `Pair f(Pair)` 做了交叉编译，`Pair` 有两个 `long long` 字段，参数为 `--target=x86_64-unknown-linux-gnu -ffreestanding -O1 -S -emit-llvm`。默认约定的 IR 接受两个 `i64`，返回 `{ i64, i64 }`。加 `__attribute__((ms_abi))` 后生成 `win64cc void`，首个指针传入 `sret` 结果区，另一个指针传入记录。直接调用和通过对应函数指针间接调用都带 `win64cc`。这次只核对了 C 生成的 IR，未运行 Linux 二进制。

因此需要同时处理以下三处。

1. 让调用约定从[源码合同](../../compiler/identity/src/entity/source_abi.rs)贯穿 HIR、MIR、[LIR](../../compiler/lir/src/externs.rs)、[目标 C 签名](../../compiler/identity/src/entity/c_abi.rs)和 `.slib`。同一目标符号有多个定义，或可见的导入与定义在约定、参数或结果上冲突，链接时指出双方来源。独立的外部 C 调用者依赖匹配的头文件。
2. 按目标和所选约定一起分类完整参数与返回值，复用[实现规范 §2.4](../specs/SCOOP-IMPL-SPEC.md#24-lir) 的调用计划。首个非默认约定可由带相应属性的 generated-C 入口桥接到内部存储签名，交由 C 编译器分类聚合。直接发射 LLVM 时同步处理定义、声明、调用点、窄整数扩展、`byval` 与 `sret`。
3. C 头文件的原型、函数指针 typedef 和函数表槽保留同一约定。若当前 Scoop `FunPtr` 类型无法表达一个非默认约定，拒绝将入口地址赋给默认 `FunPtr`，不做静默转换。对不支持的约定也不回退为 `cdecl`。

### 5.3 C 宿主在两个库间传递对象

可以用多个显式 C 导出组成下面的接口，也可以用第 2 节的 `native-app` 函数表和 `ForeignCallback` 实现。这里的状态码和错误参数是业务 API 的一部分。`StepRef` 与 `PacketRef` 是头文件里区分开的不透明句柄类型。

```c
int32_t producer_create(StepRef *step, PacketRef *packet, Error *error);
int32_t consumer_run(StepRef step, PacketRef packet, int32_t *result, Error *error);
void step_release(StepRef step);
void packet_release(PacketRef packet);
```

- 创建成功后，C 对每个结果各持有一份所有权。建议生成的普通参数默认为借用，调用方在返回前保持句柄存活，最终各释放一次。需要独立长期保存时另取一份句柄。C 侧复制整数不增加保活次数。第 2 节的手写接口约定了显式移交，B 消费句柄后宿主不能再释放。
- 现有 [`GcHandle<T>`](../specs/SCOOP-SPEC.md#141-gc-基础设施) 已有 C 兼容的 64 位表示。`releaseGcHandle` 会消费句柄。借用网关可复用 [`scoop_rt_resolve_handle`](../../runtime/src/gc/handles.c)。进入托管状态、完成入口 poll 后解析，在下一个 safepoint 前把对象交给可回写根。按期望类型检查对象并为接口重建 itab。返回前在对象仍受保护时取得新句柄。不要在 C 里跨调用保存对象地址或 itab。原有 stale handle 属于 fatal ABI 错误，不能描述为可恢复的普通业务失败。
- 外部线程按需 attach，只有本次拥有的 attachment 才 detach。保留浮点环境、外层冻结栈段、Context 及嵌套回调。C 阻塞或调用宿主服务时按现有 NativeSafe 转换。释放句柄的 C 入口也要符合运行时线程协议。共享 GC 不提供业务数据同步。
- 这个例子的 Scoop 业务包装在内部捕获异常，转换为明确状态和有生命周期的错误内容。现有 `ForeignCallback` 异常时返回零并在注册项上记录异常，包装应区分合法的零和失败。C++ 异常也应在 C++ 侧处理。字符串可用句柄或有显式长度与有效期的字节视图。外部引用形成跨语言环时，按业务协议注销回调和释放句柄。

## 6. 构建、装载和初始化

### 6.1 首版通过一次计划生成多个原生产物

**保留 library 的语义，区分类型检查输入和运行时装载文件。** 用现有 `.slib` 携带精确声明、依赖、导出投影和编译所需信息。消费动态依赖时只从该提供方导入约定的机器定义，禁止再把它对应的同一组静态对象放入消费者。交付物包含平台动态库、编译期配套 `.slib`，以及目标需要的 import library、调试文件或外部宿主头文件。`--link-mode dynamic` 继续表示系统链接选择。

1. **编译时确定边界。** 构建配置指定哪些 library 单独出库、哪些并入同一模块。选择要在 HIR 查询和后端发射前可见。HIR 检查标注和签名，MIR 保持真实调用，LIR 传递 typed owner、调用和数据导入计划，codegen 按平台决定可见性和取址。普通 `.slib` 的机器码若已按本地隐藏符号或跨界内联生成，就需按动态配置重建。
2. **全图选定一次。** 在 [ProgramInputs](../../compiler/linker/src/program.rs) 使用现有精确依赖、Strong / ODR 选择、真实引用闭包和 [site 身份检查](../../compiler/linker/src/program/selection/safepoints.rs)。把要求交付的导出、入口和 eager 初始化作为根，包括没有本地调用者的导出。一个 callable 的机器码、EH、GC 表、登记与 Context cells 同选同放。保持 TD、静态存储、初始化状态及失败根的唯一性。
3. **由实际依赖决定放置。** 普通实现随定义方。共享的编译器辅助实体可以放到全部使用者都依赖的提供方，前提是它自己的引用在那里也能闭合。用选定对象的真实重定位核对库间边。若共享项反向引用只有业务库才有的定义，就一并调整相互依赖的实体，或对无法满足的拆分给出具体成员与依赖路径。不能按装载先后任选弱符号。实验中的两条依赖都在此步处理。
4. **按提供方生成导入和导出。** 每个库在内部聚合自己的登记表，向启动方返回描述符和本模块锚点，避免为集中生成一张表而动态导出每个私有登记。区分逻辑 Cone 归属与机器地址所在模块。启动方汇总时保留一份逻辑记录。已有 `scoop_td_String` 绑定依赖 core 的真实 TD，推荐先把 runtime 和 core 一起放入共享基础库，避免二者互相导入。每个模块直接依赖同一个基础库，包括 Scoop executable。
5. **发布和复用。** 区分静态 / 动态发射、实际依赖、导出面、装载名和目标配置。复用现有更新判断，命中时只看输入更新和所需产物是否存在。首版允许整组重链。跨文件部署不允许混入另一组不相容的 core、布局、runtime 或 EH。只有已有的 ABI 与依赖信息足以保证可替换时，才允许单独升级一个库。

### 6.2 启动顺序

```text
正常 OS 装载完成
  → 取得模块描述符、锚点和实际依赖
  → 确认全部模块实际绑定同一个基础库，检查目标、ABI 和提供方
  → 建立类型、静态根、初始化单元、callable、PC 和 Context 索引
  → 发布登记，初始化一个堆、线程与回调设施
  → 依赖优先运行 eager
  → 运行 main 或允许宿主调用 C 导出、取得函数表
```

模块描述符只需提供装载时实际使用的数据。可由编译器生成只读描述符，包含目标和 ABI 标识、所提供及依赖的精确 Cone、模块内锚点、指向本地登记表的引用及入口。跨库函数和数据仍通过目标平台的导入机制解析。对已由最终链接处理的语言规则和布局，启动时不重新计算。

让各模块报告它们从基础库取得的同一个运行时数据地址，比较实际绑定。仅比较文件名、版本或函数跳板地址不够。缺失依赖、重复提供方、ABI 不匹配应在进入用户代码前报告。沿用当前对损坏的 GC 元数据、OOM 和 trap 的 fatal 合同。

每个 eager 单元只执行一次，lazy 单元按原 ensure 协调。并发或重入启动沿用 `IN_PROGRESS`，首次异常保存失败，C 业务入口保持不可用，也不发布函数表。不能重试并重复用户副作用。执行程序的退出仍由主入口协调。外部宿主允许所有临时线程都退出后堆继续存在。单个库不能 shutdown 共享 runtime，更不能在自己的卸载回调里释放堆。

### 6.3 从共同链接过渡到独立库

外部宿主不应永久需要一个预先知道所有库的 Scoop 入口。第二步允许库在同一份共享基础库和 Contract 发行物上独立构建。宿主用平台句柄取得每个模块的描述符，交给基础库的一次启动调用。依赖按原 Cone identity 和确定的提供方绑定。共同基础库只交付一次。A、B 引用同一份契约类型，不能各自内嵌 Contract 的代码和状态。需要直接互调的库在构建时显式依赖对方的导出，运行时才发现的能力通过已知接口工厂传递。

这一步需要把[单 root 可达性](../../runtime/src/image/dependencies.c)和[唯一入口失败槽](../../runtime/src/image/units.c)改为一组明确的模块入口及其依赖并集，按依赖图去重初始化。独立发布还要处理首版靠共同链接解决的共享实体。先由基础库或契约库提供实际需要的共同定义，局部实现细节只在本库内使用。发现同一可观察身份有两个实际定义时，在发布组合或装载时报出冲突。不要指望运行时更改已经写入只读 TD、分派表或机器指令的地址。

首版和独立发布阶段都不需要运行时读取 `.slib`、做版本求解或重新单态化。跨库共享泛型若以后开放，再具体解决谁生成并提供一个新 application 的 TD、companion、静态状态和初始化。

## 7. 程序运行后再加载

后装插件的关键区别是已有栈帧、对象、回调和任务仍然存活。可以复用模块描述符。建议显式加载、只追加、成功后保持装载到进程结束。

1. **装载和预备。** 在普通宿主调用上下文执行 `dlopen` / `LoadLibrary`。来自 Scoop 的请求在可能阻塞的 loader 操作期间走 NativeSafe。只绑定已知契约工厂，禁止在 OS 构造函数里进入 Scoop。核对新增依赖、导入、短类型 ID 碰撞、共享实体归属及 GC 地址范围。相同模块重复请求复用原记录，不改已有符号绑定。
2. **一次发布。** 在运行时协调的安全点更新装载范围、类型、静态根、immortal、初始化、callable、PC 索引和 Context 映射。先在停顿外准备新增记录，提交时与线程 attach 和 GC 协调。首个实现可选择在现有增量收集周期结束后提交，防止[增量标记](../../runtime/src/gc/collector.c)漏掉新根。不能持有 loader 锁等待停稳，也不能在停稳区执行用户代码。
3. **所有读者看到一致的数据。** [当前登记](../../runtime/src/image/active.c)和[扫栈缓存](../../runtime/src/gc_binding/stack_roots.c)各自保留指针。仅替换前者会让 GC 找不到插件返回 PC。需统一索引生命周期，保证原生线程、扫描 worker 和未退出的调用仍能使用已取得的描述符。原地址不变，GC 中不临时做 loader 查询。
4. **保持旧 Context 有效。** [当前分槽](../../runtime/src/image/context_keys.c)会排序并按总数确定树高，[查询](../../runtime/src/task_context.c)使用全局树高。即使只追加槽号，从 4 个 key 增至 5 个也会改变树高，旧快照可能按错误层次被读。首批后装库可限定只引用已登记的 key。若支持新 key，保留旧槽号并让快照可按原高度读取，扩高时在写入路径扩展。
5. **执行新增初始化。** 恢复运行后按依赖顺序只运行新增 eager，成功后才向调用方发布工厂。初始化抛出时保留已登记的代码与根，记住失败，已运行模块继续工作。不承诺撤销用户副作用。旧图不因新插件出现而重排，普通接口的实现集合可增长，sealed 的语言规则保持。

独立插件把 64 位 safepoint ID 带进进程时，也要明确其唯一性范围。目前[链接器](../../compiler/linker/src/program/selection/safepoints.rs)用完整 site identity 对最终选中集合查碰撞，runtime 用实际 PC 扫栈。首选在插件发布或组合时沿用现有链接信息。允许未共同链接过的插件任意拼装前，应明确哪些诊断需要全局短 ID，哪些能使用模块加站点标识。避免为此在 GC 中建立第二套查找。

**关闭服务和卸载库是两件事。** 即使没有活动调用，存活对象头、itab、异常、挂起帧、静态根、回调和 release hook 仍可能指向库。解除业务注册并关闭资源后保留 OS 句柄。若确实需要独立替换任意代码，可先用进程隔离，此时跨进程不共享托管引用。

## 8. 平台与可参考的实现

| 平台 | 首要工程问题 |
| --- | --- |
| macOS | 实验已验证 LLD、跨 Mach-O 重定位、TLS、GC 和 EH 的组合。正式版从显式锚点经 `dladdr` 定位，设置 install name、依赖路径和各库导出表。保留现有不合并不同可调用入口的选项，排除编译器内部边界符号。[Apple 动态库装载规则](https://developer.apple.com/library/archive/documentation/DeveloperTools/Conceptual/DynamicLibraries/100-Articles/DynamicLibraryUsageGuidelines.html) |
| Linux ELF | [现有 ELF 发射](../../compiler/codegen/src/elf_llvm/plans.rs)为选中的全局实体设置 hidden，需要在对象发射时划分本地和外部符号，检查 PIC、TLS 模型、数据重定位、SONAME、DT_NEEDED 和导出列表。优先验证 GNU 动态模式与 `RTLD_NOW \| RTLD_LOCAL`，依赖显式绑定，避免靠全局抢占合并实体或用不同装载命名空间隔开 runtime。[LLVM 符号抢占规则](https://llvm.org/docs/LangRef.html#runtime-preemption-specifiers)及 [Linux dlopen](https://man7.org/linux/man-pages/man3/dlopen.3.html) |
| Windows | 先测 DLL 数据导入、静态 TD 中的跨模块指针、TLS、回调、SEH 和 unwind。普通数据导入经 IAT，静态元数据不能假定所有外部地址都能像本地常量一样写入。必要时由生成的访问函数或启动期填充的导入槽取得地址。复杂初始化在 `DllMain` 外完成。[Microsoft 数据导入](https://learn.microsoft.com/en-us/cpp/build/importing-data-using-declspec-dllimport?view=msvc-170)及 [DLL 初始化限制](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-best-practices) |
| iOS / HarmonyOS | 先做随应用打包的多 framework 或多 so，共用一个入口和基础库。复用现有 [iOS](../specs/SCOOP-IMPL-SPEC.md#282-ios-native-app-与-xcframework) 和 [HarmonyOS](../harmonyos/EXECUTION-PLAN.md) 宿主边界，分别验证包内加载路径和生命周期。Wasm 引擎实例不纳入本次原生设计 |

其他语言提供了各自独立的参考。

- [GHC 的共享库](https://downloads.haskell.org/ghc/latest/docs/users_guide/shared_libs.html)把生成共享库、依赖动态版基础包和链接共享 RTS 分开，允许其他语言的程序通过 FFI 初始化。Scoop 可以把基础库的部署和用户库编译分开演进。
- [Go 插件 API](https://go.dev/src/plugin/plugin.go)限制初始化次数、卸载和工具链一致性。[插件登记](https://go.dev/src/runtime/plugin.go)还要处理模块、类型和 itab，[类型去重](https://go.dev/src/runtime/type.go)另有专门逻辑。Scoop 已有 typed identity 和最终选择，优先在生成文件前决定 TD 地址的唯一提供者。
- [.NET 原生宿主](https://learn.microsoft.com/en-us/dotnet/core/tutorials/netcore-hosting)在重复初始化时判断已装载 runtime 能否复用。这支持宿主显式启动、组件共用实例的设计。[Native AOT 共享库](https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/libraries)是另一种交付模型，也明确不承诺卸载。
- [Kotlin/Native 的 C 接口](https://kotlinlang.org/docs/native-dynamic-libraries.html)展示生成头文件、按类区分引用、函数表和显式释放。Scoop 已具备可移动对象的句柄机制，可以用这些机制生成面向 C 的接口。

## 9. 实施状态

最初的分组链接验证了多库共享 GC、导出边界、接口与调用约定。后续[五阶段设计](MODULES.md)从独立交付开始，涵盖批量启动、运行中加入、业务停止和安全卸载。前三阶段可通过[正式宿主测试](../../tests/fixtures/compiler-correctness/dynamic-library/fixture.toml)验证。停止和卸载仍属于设计。
