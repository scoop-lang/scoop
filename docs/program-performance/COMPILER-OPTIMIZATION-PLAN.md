# 编译器优化实施计划

2026-12-03。工作分支已交付值布局、循环 poll 分块、逃逸分析、调用点优化及协程 frame 槽复用。`@InteriorMutable` 独立删除。新增的四项 MIR 优化依次完成了副本更新与投影消除、字段级机器根、enum 已知变体传播和数组元素按字段写回。下文保留各项实施前的 release 基线、反例和实测结果。[已采纳清单](ENABLED-OPTIMIZATIONS.md)

下一阶段的调用优化和 LLVM 22.1.8 候选项已有独立设计，包含大调用者中残留的接口分派、`inline` 建议、接收者分支权重、数组向量交错与整数 switch。[去虚化、内联与 LLVM 优化设计](DISPATCH-INLINING-LLVM.md)

## 基线与交付顺序

源码基线为 `2cd422d89`。以下观测取自在 macOS ARM64 上用 `0bf29074c` 编译的 release 程序，两次提交之间相关优化实现一致。布局样例沿用了标准库声明。候选字节数按该目标的字段大小和对齐推算，吞吐与停顿收益有待比较。[DurationParts](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/time/duration_parts.scoop) · [JsonNode](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.json/src/json.scoop) · [JsonValueKind](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.json/src/value_kind.scoop)

| 样例 | 调研实测 | 实施后的验收目标 |
| --- | --- | --- |
| `DurationParts(Boolean, ULong, Int)` | 24 B，手动按 `ULong, Int, Boolean` 声明的对照为 16 B | 原源码得到 16 B，并核对 16 B 小聚合的目标 ABI 分类 |
| `Left(String, Int)` 与 `Right(Int, String)` | 整个 enum 为 40 B，扫描偏移为 8、32 | 保留 8 B tag，两个变体复用同一 16 B 槽，预计 24 B、1 个扫描槽 |
| `JsonNode` | 56 B，扫描偏移为 16、24、32、48，数组元素步长为 56 B | 等形变体共享后预计 40 B。进一步共享接口的对象引用字后预计 32 B、1 个扫描槽 |
| 只有六个无字段变体的 `JsonValueKind` | 8 B | 单独缩窄 tag 后预计 1 B |
| 入口直接进入倒序求和循环 | 入口和循环头各有一条 `ldar` 和一个条件慢路径 | 首次进入循环头只执行一次 phase 检查，后续回边仍有握手机会 |
| 局部对象仅在条件成立时写入全局 | MIR 的 `ClassAlloc` 在入口，报告为 3 次读取、2 次可替换 | 普通分支零次对象分配，发布分支物化一次 |
| 含两个 `String` 的值参数，调用 `gcCollect()` 后只返回首字段 | 入口 poll 和内层调用的机器根表各有 2 个根 | 在内层调用处只保留首字段的根，分别核对入口与调用站点 |

| 批次 | 可独立交付的改动 | 依赖 |
| --- | --- | --- |
| 第一批 | 普通 struct 重排、enum 字段重排与等形槽共享、相邻 Full poll 消除 | enum 复用字段身份到物理位置的映射。poll 可与布局并行 |
| 第二批 | enum 共享不同大小的兼容槽、无字段 enum 窄 tag、聚合字段级根、已知直调的安全点消除、单函数部分逃逸 | 变长槽建立在等形共享上。根和直调分别使用现有 LIR 活跃性与调用协议。部分逃逸复用 MIR 局部标量替换 |
| 后续批次 | 跨函数逃逸与对象字段引用关系、循环范围、`when` 多路分派、协程 frame 槽复用 | 跨函数特化复用已验证的物化路径。其余三项按各自工作负载独立推进 |
| 反馈优化 | 用实际接收者频率指导去虚拟化和内联 | 先选定有持续动态分派成本、且有独立训练及评估输入的调用点 |

enum 等形共享与删除 `@InteriorMutable` 已分别交付。四项按字段优化也已按优先级分别提交，先完成副本更新／投影传播与跨 safepoint 活跃根，再完成已知变体传播与数组字段写回。后续各项沿用分支 `codex/compiler-optimization-plan`，每项独立提交、推送，再用 `git fetch origin main` 和 `git merge origin/main` 将主线更新合入工作分支。先在本机完成实现、定向验收和对照测量，再进行其他平台验证。需要先修复的编译器或底层库缺口沿独立分支、PR 合入、更新 main 和配套工具链的流程处理。

## 删除 `@InteriorMutable`

现有系统库的生产源码没有使用这个注解。`AtomicInt`、`AtomicLong`、`AtomicBoolean`、`AtomicRef<T>` 和 `Atomic<T: value>` 都是 class，复制其引用仍指向同一个原子对象。[标量与引用原子类](../../sysroot/src/scoop.core/src/atomics.scoop) · [值类型原子类](../../sysroot/src/scoop.core/platform/native/atomic_values.scoop)

1. 先修订语言规范 §3、§11 的按值语义及 §13.7。分别对两个副本取址时，各自有独立、可写的存储。传给 FFI 后，从可能被写入的副本重新读取。struct 的 `val` 字段保存原子类引用时可以复用该引用，每次 `load(order)` 仍执行并遵守调用指定的内存序。
2. 移除内置注解识别、只针对该标记的 unsafe 检查及诊断，清理 HIR、MIR、LIR、跨 Cone 模板、布局和 `.slib` 编解码中的专用字段。按现有格式机制更新受影响的版本和固定向量，重建系统库。同步诊断索引、bindgen 或编程材料中受影响的说明。[注解入口](../../compiler/hir-lower/src/annotations.rs) · [编程材料更新流程](../scoop-programming/UPDATE-WORKFLOW.md)
3. 删除只验证旧注解的用例。以真实取址和 FFI 写入覆盖副本独立性，以含 `AtomicInt` 字段的值覆盖共享对象和两次原子读取。保留这些语义在内联、预编译泛型和混合 profile 下的必要覆盖。

### 注解移除的实施结果

语言规范 §13.7 直接规定了值副本、取址和原子引用的行为。HIR 接口、MIR 类型桥和 LIR 布局 section 升至 95、22、21，已在 macOS ARM64 重建 release core 和 std。C 函数分别经两个副本的指针修改嵌套的 packed record，各自读回独立的值。debug 和 release 用例还验证了含 `AtomicInt` 的 struct 副本共享对象。先 acquire load，经副本 release store，再 seq-cst load，两次读数分别为 3 和 8。系统库的五种原子类型均为 class。[C 写入用例](../../tests/fixtures/compiler-correctness/nominals/c-layout/program.scoop) · [原子字段用例](../../tests/fixtures/compiler-correctness/inlining/semantics/program.scoop)

## MIR 按字段传播值

传播对象是一次已经求值的 struct、enum 或 tuple 快照。字段来源沿现有 MIR 定义与控制流传递。普通属性读取、间接调用、getter、原子操作和可能抛出的表达式按源码顺序执行。对取址、装箱、整值 ABI 实参／返回或需要落地的存储，在使用处根据各字段构造完整值。`@CLayout` 临时值可拆分，实际取址或穿越 ABI 时使用其约定偏移和对齐。

每项实施前固定同一 release 输入，保存 MIR、LIR、优化后机器码及相应 GC 表。先定位 LLVM 的 SROA、复制传播、`memcpyopt`、DSE 已经消掉的复制或投影，再选择仍有实际成本的路径。同一基准在变更后重测，记录适用条件、反例、冷构建、程序 text 和运行代价。[现有 LLVM 优化管线](../../compiler/codegen/src/statepoint/policy.rs) · [MIR 数据流](../../compiler/mir-lower/src/optimization/flow.rs) · [LLVM 22.1 优化 pass](https://releases.llvm.org/22.1.0/docs/Passes.html) · [LLVM 22.1 statepoint 与重定位](https://releases.llvm.org/22.1.0/docs/Statepoints.html)

| 交付顺序 | 允许的变换与必要条件 | release 验收 |
| --- | --- | --- |
| 1. 副本更新与投影 | `val q = p.{x: nextX()}` 后只取 `q.y` 时沿原快照读取 `y`。把 `nextX()` 的调用、副作用和异常保留在更新处。连续更新按各自求值顺序覆盖字段。循环合流只给真正变化的字段传迭代值。 | 统计热循环中整值复制、载入与存储。验证 RHS 抛出、两次更新及 `@CLayout` 物化。实测问卷 `skip()` 中只改 `skipped` 的路径，检查 `State.value` 的订阅读取、setter 发布和实际观察到的通知。[问卷实现](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/src/questionnaire/state.scoop) |
| 2. 跨 safepoint 活跃根 | 按投影与各后继的用途计算活跃字段，在调用前提取所需引用，复用现有根定稿、搬迁与恢复机制。整值作为实参时覆盖它在被调方执行期间需要的全部根。 | 比较 `RootPair` 的入口与内层 `gcCollect()` 的两张机器根表，内层只读 `first` 时从 2 个根减为 1 个。另验异常后继读取 `second`、整值传参及移动 GC 后的字段值。与下文“按字段保留跨点活跃根”合并交付。 |
| 3. 已知 enum 变体 | 已构造的变体或已通过 tag 判断的同一快照提供 tag 和 payload 事实。支配路径上复用投影，构造后立即匹配可省去中间值。重新读取可变属性取得新的快照。 | 检查重复 tag 比较、payload 载入和整值物化。反例用两次 getter 读取返回不同变体。验证 `when` 首匹配、guard 副作用顺序及移动 GC 后的引用恢复。 |
| 4. 数组元素字段写回 | 对 `a[i] = a[i].{x: newX}`，先证实数组与索引相同、元素已初始化、读取至存储期间别名和其他线程均不能改写该槽。仅在这些条件成立时写入变化字段。 | 整数字段变化时检查最终机器码中的字段 store，以及未变引用的载入、存储和卡标记。RHS 经别名改写同一元素时从原快照执行完整赋值。RHS 抛出时保留已经发生的副作用并跳过最终写回。旧代数组写入新引用仍须经屏障，在 minor GC 后可读。 |

### 副本更新与投影的实施结果

release MIR 沿逻辑字段拆分未取址的 struct 与 tuple 局部。多字段更新先按原顺序求出右值，再提交新快照。交换两个字段、第二个更新抛出后在 catch 读取旧值、tuple 求值顺序及 `@CLayout` 按值返回均已覆盖。问卷 Cone 的测试让真实 `ApplicationComponent.render()` 读取可选题答案，随后调用 `skip()`。首轮观察到未跳过，setter 发布后触发第二次渲染，观察到已跳过。[字段用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-fields/program.scoop) · [问卷订阅用例](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/tests/questionnaire_observation.scoop)

macOS ARM64 上，对两个 Long 的 `@CLayout` 值更新 `x` 后只返回 `y`，原 release 机器码已经消除了整值复制。两边都执行 `nextX()`，函数 text 同为 64 B。对于含两个 String 的循环状态，原机器码也没有整值 store，但循环 poll 保活两个引用。字段传播后只有整数 `count` 参与迭代，循环 poll 留下一个引用，内层每 64 轮回到外层检查一次。函数 text 为 148 → 236 B。约 6400 万次更新，预热后 11 组交错运行的中位数为 27.61 → 23.23 ms，两边校验和均为 2048000032000007。该基准的一次冷编译为 6.06 → 6.05 s，程序 `__text` 为 191220 → 191308 B。[循环基准](../../tests/benchmarks/small-values/field-updates.scoop)

### 调用点字段根的实施结果

macOS ARM64 release 的 `fieldAfterGc(RootPair)` 只使用 `first`。对照两份真实对象中的 compact GC map，入口 poll 的返回 PC 为函数内偏移 48，两边各有 2 个根；`scoop_rt_gc_collect` 的返回 PC 为偏移 72，从 2 个根降至 1 个。调用后返回重定位过的标量，函数 text 为 100 → 92 B。LLVM 原先能消掉部分普通复制，但仍须按编译器交给 statepoint 的整值保活两个引用。[根选择实现](../../compiler/mir-lower/src/optimization/value_fields.rs) · [调用点专测](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots/inspect.py)

首次实现处理未取址、未重赋值、全函数只投影部分字段的 struct 或 tuple 形参。正常路径读 `first`、catch 读 `second` 的样例在 invoke 保留覆盖偏移 0、8 的根描述。整值传给接口方法的 `passWhole` 在入口、收集调用和间接调用各有 3 个机器根，分别覆盖两个字段和 receiver。运行用例用动态构造的两个不同字符串，分别通过 moving 与 minor stress。一次独立冷编译为 8.39 → 8.96 s。[运行及异常用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots/program.scoop)

### 已知 enum 变体的实施结果

成功匹配边和已知构造为同一未取址、未重定义的快照提供变体事实。合流取交集；可能抛出调用后的独立快照、重新执行的 getter 和动态 guard 各自求值。多个 guard 的用例记录了首个成功即停止、失败才执行下一个 guard 的实际顺序。两次 getter 依次返回 `Some`、`None`，仍分别匹配。动态字符串在正常返回和 catch 中均通过 moving／minor stress。[实现](../../compiler/mir-lower/src/optimization/enum_values.rs) · [匹配与反例](../../tests/fixtures/compiler-correctness/optimization/lowering/enum-snapshots/program.scoop)

macOS ARM64 上，嵌套 `Some` 加 guard 的 MIR tag 测试为 4 → 1，payload 投影为 3 → 1，LLVM 原先已经只发射一次指针判空，两边函数均为 124 B。带异常分支的普通 tagged enum 在机器码中原有入口、正常后继、异常后继三处判别，现仅入口一处，函数 text 为 276 → 212 B。已知 `Some(x)` 随即匹配的函数在 MIR 消除了构造、判别和投影，函数 text 为 52 → 16 B。首次对照的冷编译为 6.04 → 8.82 s。[release 检查](../../tests/fixtures/compiler-correctness/optimization/lowering/enum-snapshots/inspect.py)

### 数组元素字段写回的实施结果

release MIR 从刚分配且所有引用都仅用于元素访问或长度读取的数组开始。成功读取的已初始化元素和副本构造都须在相应写回前执行；沿所有前驱检查相同数组、索引及两次求值间的写入。一旦数组外传、索引不同、出现干扰写入或无法确定异常前驱，就执行原整值赋值。可拆分时，各右值先求完，再按实际字段的偏移和对齐存储；写入含托管引用的字段继续发出写屏障。[MIR 实现](../../compiler/mir-lower/src/optimization/array_fields.rs) · [字段存储与屏障](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/codegen/src/function/instruction/arrays/access.rs)

macOS ARM64 的 `Element(Long, String)` 只更新 Long 时，原 release 机器码已省去未变 String 的载入与存储，仍为该槽执行了卡标记。现在写回路径只有一条整数字段 store，卡标记 1 → 0；数组初始化仍有自己的标记。该函数 text 为 920 → 632 B。只改 String 时，写回仍有一次卡标记，函数为 936 → 968 B。数组作为参数、RHS 经别名改写、索引不同三项对照均保持整值语义。RHS 正常完成时恢复旧快照的未变字段，抛出时保留别名写入。旧数组接收动态新字符串后经分配触发 minor 并读回该字段。定向运行实测 19 次 minor、1 张脏卡、2 个老代引用槽。一次冷编译为 8.99 → 9.15 s。[运行反例](../../tests/fixtures/compiler-correctness/optimization/lowering/array-field-writes/program.scoop) · [minor 与脏卡断言](../../tests/fixtures/compiler-correctness/optimization/lowering/array-field-writes/minor.py)

## 普通 struct 的字段重排

先在语言规范 §4.1 和实现规范 §2.4～2.6 区分字段声明顺序与目标存储顺序。对每个具体普通 struct 比较原布局和按自然对齐降序的稳定排列，泛型在单态化后计算，仅在总尺寸缩小时采用新排列。对齐相同的字段按声明序放置，ZST 遵守 §4.7 的对齐与偏移规则。`@CLayout` 按 §13.5 使用声明序及其 pack／align 合同，intrinsic 类型使用各自规定的表示。[语言规范](../specs/SCOOP-SPEC.md) · [实现规范](../specs/SCOOP-IMPL-SPEC.md)

在 LIR 的现有布局计算中保留“声明字段 → 字节偏移、物理字段序号”的对应关系。构造实参、解构、派生比较和编码按语言顺序求值，LLVM 构造、投影、常量、调试字段、ABI scalar leaves 和 GC scan 消费物理位置。provider 和 consumer 对同一 exact type 使用相同布局，debug 与 release 可以互调。[LIR 布局计算](../../compiler/lir-lower/src/metadata/layouts/shapes.rs) · [已有字段身份与位置](../../compiler/lir/src/value_layout/fields/aggregate.rs) · [LLVM 构造与投影](../../compiler/codegen/src/function/instruction/aggregates.rs)

验收用 `DurationParts` 检查 `sizeOf`、数组步长和按值调用。用带副作用的构造实参及可短路的字段比较检查求值次序。以嵌套含引用泛型值覆盖跨 Cone 传参、返回与搬迁后的字段读取，再以已有 `@CLayout` C 调用检验稳定偏移。

### 普通 struct 的实施结果

macOS ARM64 实测 `DurationParts` 的字段按声明分别位于 12、0、8 字节，值大小和数组步长均由 24 B 降至 16 B。按值参数和结果使用两个 64 位寄存器。泛型 `Entry<String>` 嵌在 `Envelope` 中时同为 16 B，唯一扫描槽在偏移 0。跨 Cone 专测在 debug／release 互调下覆盖求值次序、解构、常量、短路比较和 GC 后的实际读取。release 消费者另启用了 moving／minor stress。`@CLayout` 的 C 调用通过原有偏移与返回值专测。[跨产物用例](../../tests/fixtures/compiler-correctness/small-values/artifacts/fixture.toml) · [C 布局用例](../../tests/fixtures/compiler-correctness/nominals/c-layout/fixture.toml)

以 `48752be1e` 为对照，各自重建 core、std 和同一 release 程序。约 160 万个元素的数组少占约 12.8 MB。遍历 40 轮的端到端耗时有波动，预热后七组交错运行的中位数为 34.65 → 39.18 ms，独立的 31 组为 39.47 → 38.62 ms。两组校验和相同，当前可复现的收益是布局和调用 ABI。三个独立冷构建的墙钟中位数为 8.93 → 8.92 s，两边都使用同设置的 debug 宿主编译器。程序 `__text` 为 176964 → 176948 B，可执行文件均为 425776 B。[遍历基准](../../tests/benchmarks/small-values/duration-parts.scoop)

## tagged enum 的变体共享与窄 tag

语言规范 §7.4、runtime 规范 §2.2 及实现规范 §2.4、§2.5 规定可共用 payload 的变体和 GC 可无条件扫描的固定偏移。继续按变体身份判断 tag，按变体字段身份取得 payload。构造时先清零完整值，再写 tag 和活动字段。任何可见的扫描字都须为合法 managed ref 或零，itab、整数和原生指针只能占用非扫描字。[语言规范](../specs/SCOOP-SPEC.md) · [运行时规范](../specs/SCOOP-RUNTIME-SPEC.md) · [enum 布局计算](../../compiler/lir/src/value_layout/enum_geometry.rs)

1. **等形共享。** 对每个变体计算字段的物理排列以及相对 payload 起点的引用偏移集合。大小、对齐与引用偏移集合相同的变体可共用一个槽，现有纯值共享区继续按最大 payload 容纳变体。以整个 enum 的大小判断重排收益，即使某个变体自身仍是 16 B，调整其字段也可能让两个槽合为一个。`JsonNode.Number`、`Text` 和 `Sequence` 均只含一个对象引用，先用这三个变体验收。
2. **兼容但大小不同的槽。** 从 `JsonNode.Record(Map)` 开始。16 B 的接口值由对象引用和 itab 组成，前三个单字变体可以共用首字，次字仅由 `Record` 作为 metadata 使用。按最大大小和对齐预留槽。逐个比较共享范围内的扫描位置，只有所有活动变体都能满足固定扫描、未写入位置保持零时才采用。用数组和 `MaybeUninit<JsonNode>` 测更新、复制、清槽及移动 GC 回写，检查机器根和描述符只枚举一次共享位置。
3. **窄 tag 单独交付。** 先处理全部变体均无字段的普通代数 enum。按能容纳最大变体序号的目标无符号整数宽度存储，读取时转换为原逻辑 tag。同步调整 §2.5 的固定 `i64` 条款、LLVM 类型、静态初值、ABI 分类及调试表示。用六变体、256／257 变体的边界和跨 Cone 返回验收。显式整型 enum 和 §7.4 规定的 Option niche 各自沿用其表示。[LLVM tagged 表示](../../compiler/codegen/src/llvm_types.rs)

字段映射、tag 宽度或调用 ABI 的变化进入现有目标与产物兼容规则，按新规则重建受影响的系统库及消费者。加入大小相同但扫描位置与标量重叠的反例，检查这类变体在冲突仍存在时各用独立槽。验收非活动槽、旧对象接收新引用后的 minor GC，以及调试／发布产物互调。对 `JsonNode` 另测解析和遍历同一批 JSON 的吞吐、数组占用和 GC 扫描成本。

### 等形槽共享的实施结果

macOS ARM64 release 中，`Left(String, Int)` 和 `Right(Int, String)` 的 payload 都从偏移 8 开始，整值 40 → 24 B，固定扫描位置由两个减到一个。`JsonNode.Number`、`Text`、`Sequence` 共用偏移 16，`Record` 单用偏移 24，整值及数组元素步长由 56 降到 40 B，扫描位置由四个减到两个。固定字段中同一字存放引用与整数的两个嵌套结构使用不同槽。跨 Cone 双向 profile 互调及数组更新后的 moving／minor GC 用例通过。[几何反例](../../compiler/lir/src/value_layout/enum_geometry/tests.rs) · [跨产物运行用例](../../tests/fixtures/compiler-correctness/small-values/artifacts/consumer/src/main.scoop)

以字段重排后的 `523f5cd7c` 为基线，各自重建 core、std 和 `scoop.json`。解析并遍历同一文档 5000 次，七组预热后交错运行的中位数为 18.02 → 17.11 ms，校验和均为 215000。三轮单独开启 `SCOOP_GC_STATS` 的中位分配量为 51880096 → 47480096 B，标记扫描的引用槽为 9563 → 6515，minor 收集为 49 → 45 次。程序 `__text` 为 252384 → 249828 B。一次冷构建的根 Cone 编译时间为 10.65 → 10.59 s，两端均用 debug 宿主生成 release 产物。[JSON 工作负载](../../tests/benchmarks/small-values/json-tree/src/main.scoop)

### 不同大小的兼容槽实施结果

共享区内各变体在重叠字节上的扫描偏移必须相同。较短变体末尾之外的字保持构造时的零值，较长变体可以在那里放置引用或标量。每个变体在产物中记录自身有效尺寸、对齐和共享的起点。两个长变体若在尾部将同一个字分别用作指针与标量，纵使两者都与某个短变体兼容，它们仍占不同的槽。[几何与反例](../../compiler/lir/src/value_layout/enum_geometry/tests.rs) · [跨 Cone 数组与 MaybeUninit](../../tests/fixtures/compiler-correctness/small-values/artifacts/consumer/src/main.scoop)

与 `d881e1282` 对照，各自重建 release core、std 和 JSON。macOS ARM64 的 `JsonNode.Record` 的对象引用与三个单字变体共用偏移 16，itab 位于 24。整值与元素步长 40 → 32 B，扫描偏移从 16、24 变为仅 16。5000 次解析与遍历的七组交错运行中位数 17.37 → 16.57 ms，校验和 215000。三次统计运行的中位分配量 47480096 → 45280096 B，扫描引用槽 6515 → 4576，minor 45 → 43 次。整程序 text 249828 → 250456 B，单次冷编译 11.02 → 10.38 s。跨 Cone debug／release 互调及独立 moving、minor 运行均通过。[JSON 基准](../../tests/benchmarks/small-values/json-tree/src/main.scoop)

### 无字段 enum 窄 tag 的实施结果

非空且没有任何变体携带字段的普通代数 enum 使用能容纳最大序号的无符号整数。macOS ARM64 的六变体 `JsonValueKind` 和 256 变体样例均为 1 B，257 变体样例为 2 B。跨 Cone 双向 debug／release 测试覆盖末项 255、256 的静态初值、按值传回、嵌套数组和模式判断。DWARF 的 `ByteTag::Tag`、`WideTag::Tag` 也分别为 1、2 B。含字段的普通代数 enum、整型 enum、niche enum 各用原有表示。native callback 的状态码按目标 tag 宽度转换。[边界用例](../../tests/fixtures/compiler-correctness/small-values/narrow-tags/consumer/src/main.scoop) · [布局和 LLVM 类型](../../compiler/codegen/src/llvm_types.rs)

与 `83238e2a4` 对照，同一数组程序创建 1000001 个 JSON 种类值并遍历 32 轮。数组步长 8 → 1 B，GC 统计总分配 8000216 → 1000216 B。预热后七组交错运行的中位数 40.73 → 43.27 ms；独立 31 组为 41.50 → 43.59 ms，两组的校验和均为 6400032。这个负载以约 5%～6% 的端到端耗时增长换取内存缩减。程序 text 为 175248 → 175540 B，一次冷编译为 11.01 → 8.87 s。[JSON 种类数组](../../tests/benchmarks/small-values/json-kinds/src/main.scoop)

## GC poll、调用点与机器根

普通 Full poll 的快路径读取 world phase，慢路径才进入 runtime 并产生 statepoint。真正可能停顿的调用由各自返回 PC 定位机器根，同一函数内根位置序列相同的站点已经共享布局。先更新实现规范 §2.4、§2.19，并在改变握手机会或根活跃规则时同步 runtime 规范 §3.2、§3.3、§3.5。[现有 poll 实现与条件](ACTIVE-POLLS.md) · [LIR 放置与根定稿顺序](../../compiler/lir-lower/src/safepoints/mod.rs)

1. **相邻 Full poll 合并。** 从“入口只初始化标量局部，所有路径随即进入带 Full poll 的循环头”开始。在 LIR 建立根计划和分配最终站点身份前，让循环头承担首次检查。提前返回、绕过后一个 poll、可能抛出或调用、再次进入循环的边分别按实际控制流处理。Gateway 的首次激活、native 返回握手和无界循环的回边仍有各自职责。以倒序循环的两次 phase 读取降为一次首次检查验收，并测零次、短循环、长循环和其他线程请求 GC 时的停稳 p99。历史上普遍放宽分支叶函数曾在 ARM64、GNU x86-64 出现回退，此改动独立对照。[poll 放置](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/lir-lower/src/safepoints/cfg.rs) · [历史实验](LEAF-CALL-EVALUATION.md) · [握手响应基准](../../tests/benchmarks/poll-response/README.md)
2. **已知直接调用省 statepoint。** 先处理本 Cone 内确定最终正文的直调叶函数，再沿可确定的调用链向上传播“执行期间不会到达 safepoint”。按完整正文处理入口与回边 poll、分配慢路径、被调函数、异常和 native 转换。无法确定最终目标、跨 profile 可能选到另一 ODR 正文，或存在未分析递归时使用原 Managed 调用协议。源码 `@NoGC` 继续按语言规则检查，内部事实可以适用于只读 managed 字段的有界函数。用实际保留的非内联直调验证 caller 中少一个机器站点及其 spill/reload，并以同签名的可分配目标和动态调用作对照。[调用协议选择](../../compiler/lir-lower/src/function/call/protocol.rs) · [statepoint 下降](../../compiler/codegen/src/statepoint/policy.rs)
3. **按字段保留跨点活跃根。** 从不可变、未取址的按值参数开始。如果函数在 `gcCollect()` 后只读 `RootPair` 两个 `String` 字段中的 `first`，可在调用前投影该字段，让既有根分析只跟踪它。检查机器根表及恢复后的真实读取，目标是该内层调用的根数从 2 降到 1。整值被传给 callee 时须覆盖调用期间的实参，整值返回或复制、别名取址、invoke 的正常与异常后继分别按真实用途保活。[现有活跃根展开](../../compiler/lir-lower/src/safepoints/roots.rs) · [接口与重定位 SSA](INTERFACE-SSA.md)

### 循环 poll 分块的实施结果

基线已能把部分从非负常量开始、步长为 1 的正序循环分块。现在 release MIR 对符合条件的 `Int`／`Long` 计数循环，也支持倒序、运行期起点和方向一致的非零常量步长。外层循环头执行 Full poll，完整内层块执行 64 次，内层回边跳过 poll。尾段按剩余次数执行，提前退出、数组越界前的写入及整数步进回绕仍按源码发生。无法识别唯一归纳更新、循环体含不透明调用或不能证明内层有界时，保留原有握手。[分块实现](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks.rs) · [边界、回绕和提前退出用例](../../tests/fixtures/gc-correctness/poll/codegen/counting/program.scoop)

在 macOS ARM64 的五亿次倒序求和中，每次迭代从 0.396 降至 0.305 ns。独立 GC 观测中，单 worker 请求至停稳的 p99 为 13 → 12 µs，四 worker 为 43 → 41 µs。入口直接进入已有循环头时另可合并首次检查，该变换在 LIR 根与站点定稿前完成。[分块对照与适用条件](ARRAY-BOUNDS.md#倒序动态起点与常量步长) · [入口与循环头合并实测](ACTIVE-POLLS.md#入口直达循环头)

### 已知直调的实施结果

release LIR 在根定稿前识别同一 Cone 的强定义直调。沿完整无环返回路径累计原叶函数允许的操作，每出现一次调用就计入一次被调正文，整条路径上限为 64 条，每个值至多 64 B。合格的直调和 invoke 保留实际 ABI 与异常后继，省去自己对应的 statepoint。可收集的调用、动态分派、递归、ODR 目标和激活 gateway 继续承担原握手。三个合格直调累积超限的调用方仍有入口 poll。一个本 Cone 中恰好没有 poll 的泛型 ODR 实例也按 Managed 协议调用。[LIR 选择](../../compiler/lir-lower/src/safepoints/direct_calls.rs) · [强定义、ODR、递归和异常专测](../../tests/fixtures/compiler-correctness/optimization/calls/direct-leaf/inspect.py)

以 `d8c4c49ac` 为基线，macOS ARM64 中持有 `Cell`、跨非内联叶调用再读取其 String 的函数，原紧凑 GC 表有偏移 44 的入口和偏移 60 的调用，各有一个根。现在仅有偏移 48 的入口慢路径，一个根。机器码仍有 `bl`，引用在该调用两边从一次栈写和一次栈读改为跨调用留在寄存器。函数 text 均为 92 B，对象 1848 → 1832 B。稍长且含入口 poll 的同签名对照仍有两个机器站点。正常、异常、移动 GC 和 minor 专测通过。

模式 8 的回调循环通过接口进入 `Polynomial.read`，再直接调用 `evaluate`。两边均从实际热循环和链接符号核实这两层调用。每轮 3000 万次，每组预热一轮后交错七对，生产 runtime 的单 worker 内核中位数为 52.50 → 45.61 ms。单独启用并发 GC 观测，请求至停稳的 p99 中位数在一个 worker 上为 10 → 11 µs，四个 worker 上为 39 → 37 µs。七轮的实际收集数分别为 2928 → 2529 和 3053 → 2621。程序 text 为 166520 → 166476 B，单次冷编译均为 5.70 s。[工作负载与运行方法](../../tests/benchmarks/poll-response/README.md)

## 部分逃逸与跨函数逃逸

现有 MIR 可在构造与字段操作可见时消除 box、闭包环境和无 release hook 的普通 class，也能处理部分异常区域。当前每个分配点使用一项整体的可消除判定。先在实现规范 §2.3、§2.19 明确物化时机，按语言规范 §9.1 和 runtime 规范 §3.1 约束构造副作用、对象身份及发布。[逐用途判定](../../compiler/mir-lower/src/optimization/allocation/uses.rs) · [已有 class 标量替换](CLASS-SCALARS.md) · [异常区域覆盖](EXCEPTION-SCALARS.md)

```kotlin
class Point(val x: Long)
var saved: Point? = None

fun readOrPublish(x: Long, publish: Boolean): Long {
    val point = Point(x)
    if (publish) { saved = Some(point) }
    return point.x
}
```

1. **只在逃逸的分支物化。** 沿 MIR 控制流传递候选对象的字段值，在第一次发布对象的边上分配并填充当时的字段。参数求值、构造中的可观察操作和异常仍发生在原位置。未物化对象的引用字段按普通局部值保活，物化分配若触发 GC，填充使用搬迁后的值。首次实现选择来源唯一、无 release hook、构造期间未发布 `this` 的普通 class。遇到身份观察、无法统一的别名或循环实例时保守使用已有分配。验收上例两条路径的分配次数，并检查同一对象沿多个别名发布时身份一致，抛出前已经发生的副作用仍可见。
2. **跨函数与字段间传播。** 对实际保留下来的直接 helper，区分仅读取字段、保存参数、经返回值传出别名，以及把内层候选存入外层对象字段。已知 helper 仅读字段时可生成传字段的内部特化体。仍须传真实对象的调用在调用前物化。先在同一 Cone 上验证只读、返回别名、保存到全局三种情况，再用预编译 provider／consumer 验证确有使用者的跨 Cone 信息。复用现有调用点内联与成本选择，测真实分配字节、热路径耗时和特化带来的代码增长。[内联与分配决策报告](OPTIMIZATION-REPORT.md) · [局部分配基准](../../tests/benchmarks/allocation/README.md)

### 单函数部分逃逸的实施结果

普通 class 的构造没有泄漏 `this`，字段在同一条构造路径上完成初始化，其中一条后继只投影字段并返回时，release MIR 在另一条后继上分配对象。按字段暂存右值，构造中的调用、异常与其他副作用仍在原位置。发布分支及与之共用的原后继继续经真实对象读写，别名修改可见。内联进循环时，若一条后继只把字段投影写入结果局部，并且下次构造前已无其他对象用途，该轮也可省去分配。构造已外传、带 release hook、取址、别名来源不明或需要穿越未处理的异常边时保留原分配。优化报告在实际移入分支时记录 `materialized-on-escape`。[MIR 实现](../../compiler/mir-lower/src/optimization/allocation/partial.rs) · [正常、异常和两个发布别名](../../tests/fixtures/compiler-correctness/optimization/lowering/partial-escape/program.scoop)

以 `d2f1167d0` 为基线，macOS ARM64 的 `readOrPublish` 及其内联进热循环的副本都只在发布分支保留一个 `ClassAlloc`。两百万次循环从不发布时，整程序分配 48000208 → 208 B，minor 从 45 → 0 次。每次发布时两边均分配 48000248 B，均有 45 次 minor。两种输入的校验和都为 1999999000000。预热后十一组交错运行的端到端中位数分别为 7.31 → 3.91 ms 和 7.33 → 7.36 ms。程序 text 191648 → 191652 B，一次独立冷编译为 5.92 → 8.60 s。带 String 字段的用例在物化分配点保留这个引用根，之后填充的是恢复后的引用。定向 moving／minor、异常前的计数器更新和发布后的别名写入均通过。[条件发布基准](../../tests/benchmarks/allocation/conditional.scoop) · [根与物化分支检查](../../tests/fixtures/compiler-correctness/optimization/lowering/partial-escape/inspect.py)

### 跨函数按字段传参的实施结果

release 在常规内联之后检查仍保留的 Strong 直调。普通 class 在调用方来源唯一、没有 release hook，字段已写入，且对象的最后一种整值用途是该实参时，为只读这些字段的普通函数生成内部入口。传入的字段按声明顺序排列。递归向自身转交同一对象时，只传这些值。原函数仍供持有真实对象的调用者使用。预编译正文能看见简单 getter 时可还原字段投影；不透明的外部构造器仍执行。[调用点与读者判定](../../compiler/mir-lower/src/optimization/field_readers.rs) · [内部入口](../../compiler/mir-lower/src/optimization/field_readers/materialize.rs)

以 `6b6433591` 为基线，普通的只读 helper 已被原内联器展开，一百万轮几乎没有分配。另一组以运行期深度递归读取两个 Long，原 release 仍逐轮分配 `Pair`。macOS ARM64 上固定 argv[0]，新旧程序校验和均为 32767435616。整程序分配 32000160 → 160 B，minor 次数 30 → 0。预热后 21 组交错运行的中位数 8.01 → 7.48 ms，程序 text 为 191752 → 191560 B。独立冷编译各一次为 8.97 → 9.02 s。普通入口签名和公开 ABI 保留；MIR／LIR identity-foundation 分别升至 11／16。[递归工作负载](../../tests/benchmarks/allocation/field-reader.scoop)

预编译 provider 分别以 debug、release 产出，release consumer 使用相同的已发布普通正文。调用方能看见 `Pair<String>` 构造时，本 Cone 与外部只读 helper 的入口分别只收 String，以及 Long 和 String；字段在递归和 moving／minor GC 后读回正确。局部 Holder 的字段可继续传播。返回原对象、保存到全局、把内层对象放入已发布 Holder 的三条路径保留真实分配，发布后经别名修改可见。普通外部 class 的构造正文不可见时，仍分配对象并且执行一次构造副作用。[预编译与身份专测](../../tests/fixtures/compiler-correctness/optimization/calls/field-readers/consumer/src/main.scoop)

## 循环、模式匹配、协程与反馈优化

| 优化 | 第一步与实现位置 | 验收 |
| --- | --- | --- |
| 循环范围与分块 | 在 MIR 先识别倒序单位步长，再覆盖常量步长和运行期已证非负的起点。复用现有有界内层、边界 guard 与原循环后备。对可能溢出的步进使用原整数语义。先对照实现 §2.19 和 runtime §3.2 的分块条件。[循环识别](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks/recognize.rs) | 正序／倒序都验证零次、短尾和长循环。比较每块 poll、逐元素边界检查和吞吐，保留首次越界前的写入以及提前退出结果。[数组边界基准](ARRAY-BOUNDS.md) |
| `when` 多路分派 | 在 MIR 把同一已求值 subject 的互斥 enum tag 或内建整数常量分组，模式失败和 guard 失败共享后续决策块。将全部后继纳入 CFG 和活跃性分析，经 MIR／LIR 多路分支交由 LLVM 选择比较树或跳转表。以语言 §5 规定的首个匹配和 guard 求值顺序为准。[当前分支 lowering](../../compiler/mir-lower/src/body/when.rs) | 用 `JsonValue.kind` 的六个变体和一个稀疏整数分支比较代码大小、热分派耗时。另验 subject 只求值一次，以及重叠模式与有副作用 guard 的顺序。[JSON 分派实例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.json/src/value.scoop) |
| 协程 frame 槽复用 | 利用各挂起点已有的活跃集合，为从不同时存活且物理类型与 scan 相同的 local 分配同一字段。保留各自的逻辑 saved value 身份，按状态保存、恢复和清除引用。按实现 §2.3、§2.13 及 runtime §8 确定跨 profile 共享 frame 的布局。[frame 构造](../../compiler/mir-lower/src/coroutine/frame.rs) | 两次真实挂起的程序覆盖互斥与同时存活两组 local，检查恢复值、异常／取消和挂起期间搬迁。比较 frame 字节、分配量及旧引用清除，并验证混合 profile 的共享实例。[协程基准](../../tests/benchmarks/coroutines/README.md) |
| 反馈指导的去虚拟化与内联（PGO） | 先用现有符号采样定位仍热的间接调用，再在训练构建记录该调用点的接收者频率。编译时为高频目标生成类型检查与直接调用，未命中执行完整动态分派。以实现 §2.9、§2.19 为起点，将实际消费的 profile 作为构建输入。已有 exact receiver 的静态去虚拟化继续优先。[分派实现](../../compiler/mir-lower/src/optimization/dispatch.rs) · [现有 CPU 归因](CPU-PROFILING.md) | 用集合遍历或 UI 分派训练，在独立输入上比较普通 release 与反馈构建，记录命中率、耗时和 text 增量。增加接收者分布变化及缺少匹配记录的对照，检验后备路径。[跨 Cone 成员基准](../../tests/benchmarks/inlining/members/README.md) |

### when 的 guard 后继共享

一个 arm 里的模式测试、绑定、guard setup 与 guard 判定按源码顺序下降。模式或 guard 失败时跳到同一个后继，成功时只执行当前正文。后续 arm 在 MIR 中出现一次。六个 `Some` 分支分别调用有副作用、可抛异常的 guard，macOS ARM64 release 的 `guarded` 在 `fd68598a7` 上有 385 个 MIR 块、21 处静态 guard 调用、7 份最终的零结果。共享后为 31 块、6 处调用、1 份零结果。LLVM 已合并大部分重复机器路径，函数 text 为 256 → 252 B，机器 GC 站点均为 9 个。单次冷编译 5.64 → 5.60 s。定向用例核对 subject 求值次数、None 跳过全部 guard、第四个成功，以及第三个抛出时停止。[源码与静态调用断言](../../tests/fixtures/compiler-correctness/optimization/lowering/when-guard-sharing/inspect.py) · [两条失败边的 MIR](../../tests/fixtures/compiler-correctness/mir/unit-snapshots/a_failed_guard_falls_through_to_the_next_arm.mir.snap)

### 循环外的 when 多路分派

release MIR 将同一未取址 local 上至少三个不同的整数常量或普通代数 enum tag 合为一条 switch。中间块须只有一条入边、没有语句、握手和异常区域变化。guard、多重入口、重复 key 或重新求值会截断链。MIR、LIR 及 LLVM 均保留完整后继。三个独立 String 跨过 `gcCollect()`，随后在整数 switch 各分支读取时，ARM64 入口 PC 48 和收集调用 PC 68 的机器根均为 3 个。带 payload 的六变体匹配在抛出及移动 GC 后返回正确的 String。另测负 Int、ULong 最高位与最大值。[分派识别](../../compiler/mir-lower/src/optimization/switches.rs) · [MIR、LIR 和运行专测](../../tests/fixtures/compiler-correctness/optimization/lowering/multiway-dispatch/program.scoop)

以 `84eca2166` 为基线分别编译 JSON provider 和使用方。`JsonValue.kind`、六路权重与六路稀疏整数函数在 MIR 各从 6 个判定变为 1 条 switch，独立机器函数的指令序列分别保持 76、64、156 B。LLVM 22.1 已为它们分别选择位提取、查表和比较树。1200 万轮的组合程序在循环内也改写时，31 组交错运行的中位数在 JSON 路径为 13.07 → 12.06 ms，稀疏路径为 14.82 → 17.80 ms。后者单独编译运行 2400 万轮时为 22.40 → 22.49 ms；仅对整数稀疏循环关闭变换仍复现组合程序的回退。首版保留循环内原判定，仅折叠无环分派。采用这一范围后，热调用方的反汇编也与基线一致，31 组的中位数分别为 13.07 → 13.01 ms、15.00 → 14.91 ms。校验和为 216000000、22734375，两版整程序 text 都是 263992 B。单次冷构建中 JSON Cone 为 15.66 → 15.93 s，使用方为 9.10 → 9.20 s。[两条热路径](../../tests/benchmarks/dispatch/multiway/src/main.scoop)

### 协程 frame 槽复用的实施结果

所有 profile 都在状态机生成时分配物理字段。入口实参同时占用各自的槽，每个挂起点同时容纳跨正常／异常路径存活的值、清理状态和恢复结果。精确槽类型相同且没有共同挂起状态的 local，按持久身份顺序复用第一个可用槽。Context mark 保留独立清理，异步驱动恢复后或同步注册领取状态后清空已消费的共享引用字段。不同 Cone 中选入的泛型 driver 与 adapter 使用同一映射，按新目标合同重建系统库。[frame 构造](../../compiler/mir-lower/src/coroutine/frame.rs) · [互调与取消测试](../../tests/fixtures/compiler-correctness/coroutines/mixed-profiles/program/src/main.scoop)

以 `97676f062` 为基线，两次真实挂起之间读取不同的 String，另一个 String 跨两次挂起都存活。macOS ARM64 上 `staged` 的 frame 为 136 → 112 B，扫描位置 7 → 6。实际热路径中，编译器将函数合入 suspend lambda，后者的 frame 也从 144 → 120 B。同一基准启动 50000 次，分配 34400160 → 33200160 B，单 worker 的 minor 为 32 → 31 次，校验和均为 1250825000。预热后十一组交错运行的端到端中位数为 12.71 → 12.70 ms。程序 text 186152 → 187000 B，一次独立冷编译为 6.10 → 6.12 s。混合 debug／release 测试实测正常恢复、取消时运行 finally、挂起期间搬迁和 minor GC，并检查共享字段在恢复后写入 Empty。[基准](../../tests/benchmarks/coroutines/frame-slots.scoop) · [恢复与清槽断言](../../tests/fixtures/compiler-correctness/coroutines/mixed-profiles/inspect.py)

### PGO 接收者选择实测

在 macOS ARM64 上用 `6b6433591` 的 release 产物采样。先运行真实的 `ArrayList<String>` 建表与遍历，训练和独立输入每轮分别插入 128、61 个元素。1695、372 个主线程样本中，可定位的间接调用来自启动或 runtime；热循环的十进制转换已有直接调用。另一组使用实际 `Json.decodeFromString`，训练输入含两个对象，独立输入改为三个对象，并改变键值和嵌套数组长度。两次采样各有 343、1069 个主线程样本。可归因到 `JsonParser.take` 的间接调用分别有 15、39 个样本落在 `StringIterator.next`，三处对象查找也落在 `LinkedHashMap.get`。样本数用于选点，实际命中率另行计数。[集合负载](../../tests/benchmarks/collections.scoop) · [JSON 双输入](../../tests/benchmarks/dispatch/json-receivers/src/main.scoop)

在训练构建的这两个源码位置记录接收者，1000 轮得到迭代器 80000 次命中、Map 6000 次命中。独立输入为 95000 和 9000 次，两组均无 miss。另以 `HashMap` 构造记录，原查找和后备分派分别读回 19、42，实际各走一次。单独编译未消费命中记录的普通 release 作为基线。计时程序关闭计数，每个输入解码 360000 轮，输出为 15480000、44640000。

按训练结果分别原型化迭代器、Map 和两处同时特化。快边直调，未命中时沿原接口分派。核对 MIR 和最终热路径后，每个输入和版本预热一次，再交错运行 11 组。下表是使用现有 `is` 类型判断的端到端中位数。真实热路径进入直调后，两组输入均未获得加速。

| 普通类型判断的候选 | 两对象输入（ms） | 独立三对象输入（ms） | 程序 text（B） |
| --- | ---: | ---: | ---: |
| 普通 release | 903.27 | 1247.47 | 300672 |
| 迭代器 | 947.51 | 1312.70 | 300556 |
| Map | 906.61 | 1258.94 | 301344 |
| 两处同时启用 | 937.05 | 1295.05 | 301228 |

将候选守卫换成对象头 TD 与 exact class TD 的指针比较，再做十一组交错测试。普通、迭代器、Map、两处同时的两对象／独立三对象中位数分别为 899.98／1246.79、902.68／1261.46、890.46／1240.05、900.57／1256.49 ms。只保留 Map 后另做 23 组配对复测，两对象 904.04 → 898.08 ms，三对象 1259.47 → 1253.92 ms。三百万次公开 JsonValue 查找中，解析所得 LinkedHashMap 的三百万次命中为 129.42 → 121.92 ms，混入一半构建器 MapSnapshot 时为 154.97 → 148.03 ms，全为快照时为 140.21 → 137.46 ms。采纳按 Cone 显式选择热点的模式，保留普通 release 默认。训练构建计数，消费构建复用 MIR 的直接目标解析并以精确 TD 指针比较保护快边；独立输入、全 miss 与实际机器码一起验收。

### 按 Cone 消费接收者反馈的实施结果

正式编译器在普通 MIR 去虚拟化与内联轮次结束后观察剩余的虚方法和接口方法。每个位置保存正文身份、源码字节范围和调用序号派生的站点编号；源 Cone 在训练模式下记录实际 TD 的 runtime type ID。首版消费构建从选中站点的完整计数里选择至少命中 32 次、占比至少 90% 的类型。后续也允许占比达到 25% 的短直线叶子目标，详见[混合接收者复测](GO-COMPARISON-2026-12-04.md#实现与复测)。当前 class、slot 与签名必须可解析。接收者只求值一次，两个分支保留原异常后继，命中后直调并沿用现有内联策略。缺少匹配记录照常分派。训练和消费通过 `Cone.toml` 显式启用，修改记录会更新对应 release 节点的编译缓存。[使用步骤](https://github.com/scoop-lang/scoop-programming-skill/blob/main/skills/scoop-programming/references/projects-and-tools.md#测试和诊断) · [MIR 实现](../../compiler/mir-lower/src/optimization/receivers.rs)

在同一 macOS ARM64 工具链、同一份预编译 `scoop.json` 和同一份应用源码上，通过正式 CLI 分别生成普通、训练和消费产物。两对象解码中的三个 Map 调用各观察到 720000 次，单独查找循环观察到 3000000 次，训练接收者均为 LinkedHashMap。只选这四处后，MIR 生成四个精确类型守卫。最终机器码在命中时执行特化正文，未命中保留接口槽的间接调用。为对照机器码，这组构建使用 `--keep-symbols`，程序 text 从 309004 增至 311868 B。一次含阶段导出的应用构建分别耗时 15.89、15.67、15.83 s。[真实负载](../../tests/benchmarks/dispatch/json-receivers/src/main.scoop)

| 普通／反馈 release，15 组交错运行的中位数 | 普通（ms） | 反馈（ms） |
| --- | ---: | ---: |
| 解码两对象，训练分布 | 911.04 | 902.31 |
| 解码三对象，独立输入 | 1245.74 | 1234.11 |
| 查找三百万次，全为解析所得 LinkedHashMap | 128.18 | 121.41 |
| 查找三百万次，一半为构建器 MapSnapshot | 156.13 | 145.95 |
| 查找三百万次，全部走 MapSnapshot 后备路径 | 138.86 | 138.33 |

采用默认 release 链接再做九组交错对照。普通／反馈的 text 为 296848／299712 B，两种程序都已裁掉训练计数函数。两种解码输入分别为 893.47 → 894.26、1235.46 → 1235.97 ms，差异不足 0.1%。全部命中查找为 125.87 → 119.91 ms，一半命中为 153.82 → 142.48 ms，全部未命中为 136.70 → 138.29 ms。默认链接下的收益集中在重复查找，全 miss 约慢 1.2%，因此只按实际应用的接收者分布选择站点。

独立 CLI 专测从训练文件重新构建同一 Cone。64 轮里一次实参求值先抛出，实际计数为 63；另一次由被调方法抛出。moving GC 下命中、minor GC 下换用另一实现，以及反馈文件只有未知站点时，都返回预期引用、保留接收者与参数的求值次数和先后顺序。该收益及 text 代价只用于选中的调用点。[训练与消费测试](../../tests/fixtures/compiler-correctness/optimization/calls/receiver-feedback/fixture.toml)

## 验证与采纳

- 每项实现先修订实际受影响的规范，再提交编译器、runtime 或产物变更。普通语言与库行为放在所属 Cone 测试。布局、调用 ABI、IR 变换和机器根使用小型编译器正确性专测。跨 Cone 用真实预编译库链接运行，移动／minor GC 仅用于对应的引用与握手用例。对用户可见的写法或工具行为有变化时，同步编程材料。[仓库约定](../../AGENTS.md) · [编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)
- 用 `scoop build --release --emit all --dump-dir DIR` 保留样例的优化报告、MIR 和 LIR。分配看实际热路径，poll 看最终机器码，根数看调用点所属机器对象的紧凑 GC 表。窄 tag 和共享槽同时检查独立数组元素的步长、构造、跨产物传参与返回。[优化报告用法](OPTIMIZATION-REPORT.md)
- 每个候选与仅相差该项的基线在同机交错运行。布局变更配套重建两组各自的系统库与消费者。GC 诊断与正常吞吐分开测量，poll 改动另测停稳尾延迟。优先在 macOS ARM64 和 Linux x86-64 复测热路径，有关目标 ABI 的用例覆盖实际受影响的分类。报告结构收益、运行收益、编译耗时和产物大小，以及复现的回退。[A/B 基准入口](../../tests/benchmarks/README.md)
- 每项采纳后，在实施记录中列出适用范围、测量结果及已知代价，再更新已采纳清单。若候选只改善局部指标，记录真实工作负载的对照后再决定适用范围。原始报告、汇编和逐次测量留在仓库外。[实施记录](PROGRESS.md) · [已采纳清单](ENABLED-OPTIMIZATIONS.md)

## 跨平台验收

先在 macOS ARM64 验证各项实现，再在 Linux GNU x86-64、Windows MSVC UCRT x86-64 分别用补丁版 LLVM 22.1.8 编译工作分支 `b03b13b13` 的宿主工具、runtime 和目标库。定向验收覆盖本计划实际改动的路径。

- **macOS ARM64**。20 项正式 fixture、29 个配置、120 个子进程和 4 份产物快照通过。另运行真实问卷组件，首次渲染读到 `skipped == false`，调用 `skip()` 后恰好再次渲染并读到 `true`。每项优化的单变更 A/B 记录见上文。[问卷订阅测试](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/tests/questionnaire_observation.scoop)
- **Linux GNU x86-64**。同样的 20 项、29 个配置全部通过。用 ELF 对象里的调用重定位核对 compact GC 表，`fieldAfterGc` 的入口 poll 在返回 PC 46 保留 2 个根。`gcCollect()` 在基线 PC 81 有 2 个根，当前 PC 73 有 1 个根。整值传出的 `passWhole` 在入口、收集和间接调用处仍各有 3 个根。移动和 minor GC 下，正常和异常分支均返回预期字段。[字段根样例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots/program.scoop)
- **Windows MSVC UCRT x86-64**。相同的字段、enum、数组写屏障和异常用例在原生进程中通过 moving 与 minor GC。四项字段优化已纳入正式 Windows fixture 选择。COFF 的 `fieldAfterGc` 入口 PC 44 保留 2 个根，收集调用由基线 PC 79 的 2 个根变为当前 PC 71 的 1 个根，`passWhole` 的三个站点各有 3 个根。另外验证了按值复制原子引用、三种分块循环配置，以及实际接收者反馈的命中、未命中和缺失记录路径。[四项字段优化](#mir-按字段传播值) · [循环分块](#循环-poll-分块的实施结果)

Windows 复验还发现一个既有 FFI 问题。对齐 8 的内层 record 放进 `packed = 2` 的外层时，原 C 桥把字段放在偏移 8，尾字段移到 16，外层尺寸变为 48 B。Scoop 合同分别要求 2、10 和 32 B。已安装工具链复现了三个静态断言失败。独立修复已合入主线。原生 Windows 的正式 fixture 和 release 程序均通过按值 C 调用、回调和分别经两个副本地址写入的检查，写入前后读回 18、24、25、32。Linux 上用 GCC 编译同一 C companion，配套已安装工具链也读回这些值。主线合回优化分支后，macOS 又通过了包含该 FFI 用例、四项字段优化和接收者反馈的 6 项正式 fixture，共 32 个子进程。[主线修复 #305](https://github.com/scoop-lang/scoop/pull/305) · [C companion](../../tests/fixtures/compiler-correctness/nominals/c-layout/native.c)

Linux 另以已安装的 2026-12-02 开发工具链及其配套系统库对照本分支，两端均构建带符号的 release 程序。预热后 11 组交错运行的中位数如下。这组数据反映整条工具链的累计差异。分配和 minor 次数使用独立进程测量。

| Linux 工作负载 | 已安装 → 本分支（ms） | 已安装 → 本分支分配量（B） | minor 次数 |
| --- | ---: | ---: | ---: |
| 6400 万次 struct 副本更新 | 29.80 → 11.16 | 288 → 288 | 0 → 0 |
| 100 万次跨函数读取新对象字段 | 10.58 → 9.98 | 32000160 → 160 | 30 → 0 |
| 200 万次条件逃逸，走无发布路径 | 6.05 → 2.82 | 48000160 → 160 | 45 → 0 |

Windows 对照已安装的 2026-12-03 开发工具链，在相同输入和计时方法下，以上三项中位数依次为 83.78 → 29.36、30.98 → 25.21、25.22 → 18.48 ms。跨函数读字段和条件逃逸两项的分配量及 minor 次数与 Linux 表中对应行相同。

Linux 接收者反馈复测使用同一套新工具链、同一份 JSON 库和默认 release 链接，只有选定调用点的反馈配置不同。七组交错运行中，三百万次查找全部命中为 177.45 → 155.39 ms，半数命中为 187.39 → 177.00 ms，全走后备路径为 194.02 → 194.42 ms。两种完整解码输入分别为 1165.90 → 1159.77、1625.57 → 1623.00 ms。两对象训练的三个调用点各记录 720000 次，独立查找点记录 3000000 次。[程序与复现输入](../../tests/benchmarks/dispatch/json-receivers/src/main.scoop)
