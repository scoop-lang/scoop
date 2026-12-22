# 不可变值快照的编译优化方案

2026-12-05。语言规范 4.4.4 和运行时规范 2.3 已允许对同一精确类型的同一值快照复用装箱对象，复制已装箱的引用必须保留对象身份。以下是基于 `055b9be84` 的实施方案。现有编译器已支持局部字段拆分、部分装箱消除、按字段传入参数和大值返回槽转发。优先做值版本与重复装箱，再分别用真实调用、数组循环和协程验证后续优化。[语言规范](../specs/SCOOP-SPEC.md) · [运行时规范](../specs/SCOOP-RUNTIME-SPEC.md) · [已实现的值类型优化](VALUE-TYPE-OPTIMIZATIONS.md) · [原生耗时与正确性验证](#实施与实测)

## 函数内按值版本处理别名

在 MIR 的复制传播中，用产生快照的定义和逻辑字段路径表示未取址的 struct、enum 和 tuple 值。这些值版本仅用于当前函数的优化。例如 `val e = packet.entry` 后，`e.count` 可直接使用这次求值的 `packet.entry.count`。源 `var` 重新绑定时产生新版本，`e` 继续使用旧版本。当前实现会在重赋值时遍历已有别名并清除指向该局部变量的关系，栈槽合并还要求定义位于循环外。先扩展这两处已有分析。[MIR 复制传播](../../compiler/mir-lower/src/optimization/flow.rs) · [稳定来源判定](../../compiler/mir-lower/src/optimization/flow/stability.rs) · [栈槽合并](../../compiler/lir-lower/src/function/value_slots.rs)

分支汇合时复用各前驱一致的版本，有差异的活跃字段按前驱合流。循环体内的定义每次执行都可能产生新快照，只有经回边确认相同的字段才可跨迭代复用。允许多个局部值共用寄存器或同一栈槽，在首次需要独立可观察地址时物化。测试保留旧版本与新版本同时存活、交换字段、更新右值抛出后由 `catch` 读取旧值、通过 `addressOf` 写入一个副本的行为。[字段更新用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-fields/program.scoop) · [取址用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-address/)

别名分析集中在可写存储上。`e.node` 的引用指向同一对象，但读取 `e.node.count` 须考虑对象写入。重新读取数组元素、可写地址或调用计算 getter 时，按原求值点处理。可触发 GC 的调用、分配或 poll 按该站点的活跃引用叶提供根，后继仍使用的引用取得重定位结果。整数、tag 等非引用字段可以继续沿用原值。

例如 `val saved = packet` 之后对 `packet` 重新赋值，若随后只读 `saved.entry.count`，可直接保留旧版本的这个字段，省去整值栈拷贝。若读的是引用字段 `saved.entry.node`，两次可能搬迁的安全点之间可重复使用同一引用。跨过安全点则从更新后的根取得它。取出引用后访问 `node` 的可变字段仍是一次对象读取。

`MaybeUninit<T>` 整体作为不透明值编号。一次已求值的 wrapper 及其副本可共用版本，重读可写槽或数组元素时取得新快照。零化须覆盖 padding，按 T 的布局扫描托管引用，只有符合 `assumeInit()` 前提的结果才使用 T 的字段和有效值规则。若 `addressOf` 暴露了一个 `@CLayout` 局部，指针存活期间须使用完整且对齐的同一位置；指针写入或传给可能写它的函数后需重读受影响的内容。只在冷分支取址时，可在该分支物化，但必须能恢复快照的全部可观察字节。验收用例只改内部和尾部 padding，检查两次装箱的内容、旧副本和重读结果，同时覆盖含引用 wrapper 的清零与 GC。

## 复用同一快照的装箱

先在 MIR 处理重复出现的装箱。若已有装箱支配本次转换，且来源版本与被装箱的精确类型一致，直接使用已有 object。转成不同接口时分别选取目标接口的 itab。这个判定也适用于箱子被存入数组或传给未知函数的情形。只需类型测试、精确拆箱或已知方法调用的局部用例，优先沿用现有分配消除。[装箱消除](../../compiler/mir-lower/src/optimization/allocation/uses.rs) · [接口视图用例](../../tests/fixtures/compiler-correctness/interfaces/artifacts/consumer/src/projections.scoop)

若同一快照在互斥前驱各自已有箱子，汇合后可选取实际前驱传来的引用。循环不变量在首次实际需要箱子的路径上装箱，后续迭代复用。零次迭代、绕过装箱的分支及操作数抛出时，保留原求值行为。复用的箱子跨安全点按普通托管引用保活，后续使用重定位结果。`Unit` 和同一精确类型的其他 ZST 可按类型复用箱子，各次产生 ZST 的表达式照常执行。一般值以快照来源判断，用户定义的 `==` 不参与。特别检查整型 enum 与底层整数的不同 TD、可区分的浮点位型、含引用的嵌套值，以及跨 moving GC 后的解箱。

装箱结果用作 `AtomicRef.compareAndSet` 的参数时也适用同一规则。从原子槽读出的引用继续标识原对象。把同一值独立装箱用作 expected 时，CAS 对实现选定的实际引用执行。优化只复用装箱结果，CAS 本身的成功标志和同步效果仍按原子契约产生。[语言规范 §11.14](../specs/SCOOP-SPEC.md#1114-原子类型与内存序)

实施时更新现有测试中“独立装箱一定不同”的断言。语言行为测试检查两个结果各自的精确类型、内容、引用副本和接口视图的身份，并允许独立装箱得到两种身份关系。优化专测在确定命中的 release 调用点检查实际分配次数，覆盖同一 payload 两次写入 `Any` 数组，以及循环中变化的 payload。[大值与 ZST](../../tests/fixtures/compiler-correctness/optimization/lowering/boxing-roots/program.scoop) · [引用别名与副作用](../../tests/fixtures/compiler-correctness/optimization/lowering/boxing/program.scoop) · [跨 Cone 装箱](../../tests/fixtures/compiler-correctness/codegen/unbox/program.scoop) · [装箱基准](../../tests/benchmarks/scalars/boxing.scoop)

## 在入口安全点按字段保活

`fieldAfterGc(p: RootPair)` 在 `gcCollect()` 后只返回 `p.first`。已有 ARM64 机器根记录中，入口 poll 保活两个字段，函数内的收集调用只保活一个。第一项实验是在已激活的普通 managed 入口先取得无副作用的存储字段，再让入口 poll 只保护 `first`。从实际机器根表验证入口由 2 个根降至 1 个，返回值使用搬迁后的引用。正常路径读 `first`、异常路径读 `second` 的对照须覆盖两条路径，后续整值传参须覆盖整个实参。启动 Gateway 的入口握手按原协议执行。[现有测量](COMPILER-OPTIMIZATION-PLAN.md) · [根与异常用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots/program.scoop)

## 按调用者需要的字段返回

已有 M4 产物中，`HashMap.locate` 将标记、下标、混合哈希写进调用者的 24 字节返回槽。`hash-map` 热循环每轮查找三次，其中两个 `get` 只读取标记及命中下标。`containsKey` 只需要标记，插入路径还需要混合哈希。先对保留了直接调用的两个 `get` 特化返回值，使两个分量可走寄存器。复用现有私有特化入口的做法，完整结果仍由通用入口提供。裁去结果字段时保留原求值的副作用、比较器调用和异常顺序。[HashMap](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/collections/hash_map.scoop) · [热循环](../../benchmark/scoop/src/libraries.scoop) · [现有按字段传参](../../compiler/mir-lower/src/optimization/field_readers.rs)

`TreeMap.containsKey` 只读 `TreeLocation.found`，可作为第二个候选。先检查 release 是否已通过内联消除整值返回，再决定是否生成只返回 Boolean 的入口。两种架构分别记录返回槽读写、耗时和函数体复制增加的 text。[TreeMap 调用点](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/collections/tree_map.scoop)

## 大值跨只读直接调用共用栈槽

先选仍需完整值的 GC-free 大聚合。调用者已有稳定且对齐的栈槽，被调函数正文可见，只读取参数，参数地址不被观察或留存，且整个调用期间没有其他路径可以覆盖来源时，私有直接调用可借用原槽。这样同一值即使还要用于第二次调用，也能省去第一次调用前的整值复制。对 SysV 的 `byval` 要区分省下的中间槽和 ABI 要求的出参栈复制，私有入口用明确的借用传法。C、未知间接入口和可写形参使用各自的按值 ABI。[实参槽现状](VALUE-TYPE-OPTIMIZATIONS.md) · [调用 lowering](../../compiler/lir-lower/src/function/call/protocol.rs) · [跨调用基准](../../tests/benchmarks/value-snapshots/)

含引用的聚合分开验证。若被调函数会在 GC 后重新读取借来的槽，该槽内的引用必须在读取前就已更新，或被调函数直接使用已重定位的字段。仅在调用返回后回写其他根的结果不足以覆盖这次读取。现有 `keepEnvelope` 传入并返回一个内嵌 `Entry<String>` 的 `Envelope`，适合检查两帧的根和搬迁后的字段读取。另测抛异常时调用者继续读取原值。[嵌套值跨调用用例](../../tests/fixtures/compiler-correctness/small-values/artifacts/provider/src/main.scoop) · [运行时规范 3.2](../specs/SCOOP-RUNTIME-SPEC.md)

## 融合值数组的更新与归约

`value-records` 顺序初始化、更新、求和，最后才把数组发布到 `escaped`。先融合后两遍，将刚计算的三个字段写回数组，并用同一组字段累加。第二步再尝试融合纯初始化，按下标直接算出最终值，保留最后可被外界读取的完整数组。按 131,072 个元素、每个 24 B 计算，三种方案的元素有效载荷逻辑读写量依次为 12、9、3 MiB。实际内存流量与耗时由实机测量。[基准源码](../../benchmark/scoop/src/objects.scoop) · [规模](../../benchmark/cases.py) · [已有计时](GO-COMPARISON-2026-12-04.md)

在 MIR 展开分块 poll 之前，证明两个循环范围及下标对应相同，数组在待融合区间内未发布，没有跨迭代依赖或可观察的副作用、异常重排。移动 GC 后重新取得数组基址，保留安全点、必须的初始化和写屏障。用长度 0、63、64、65 和完整规模核对归约与最终数组，另用 `array-transform` 验证多个数组及严格浮点累加顺序。[现有数组分析](../../compiler/mir-lower/src/optimization/array_fields/analysis.rs) · [poll 分块](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks.rs) · [浮点数组基准](../../benchmark/scoop/src/numeric.scoop)

## 协程挂起时按字段保存快照

现有协程帧按局部变量的完整类型分配可复用槽。对挂起时仍以整值存在的局部变量，按恢复后的字段使用决定帧内容。例如消息含 `id: Long` 和 `payload: String`，所有恢复路径只读 `id` 时，帧只保存整数，让挂起的协程释放对 payload 的引用。`catch`、取消清理和 `finally` 读取的字段同样计入。验证帧布局、扫描的引用槽、并发挂起多个实例时保留的堆内存及恢复结果。[挂起点活跃性](../../compiler/mir-lower/src/coroutine/liveness.rs) · [帧槽复用](../../compiler/mir-lower/src/coroutine/frame.rs)

## 验证与采纳

每项先核对当前 release 机器码中剩余的复制、结果槽或分配，再用同一输入交错运行改动前后的原生 ARM64 与 x86-64 程序，报告中位数、离散程度和 text 大小。按目标检查整值 load/store、寄存器溢出、GC 根数、分配次数与字节。moving／minor stress 单独用于含引用的正确性用例。编译时间也在值版本分析的前后对照中记录。已有的 Scoop／Go 计时用于选热点，各项新优化的收益以各自的前后对照为准。[基准工具](../../benchmark/README.md)

## 实施与实测

MIR 现在能在局部变量重绑后保留旧值版本，在支配的路径上复用嵌套字段和枚举 tag 的读取。同一值版本的重复装箱只在精确类型也一致时复用。循环在第一次真正需要箱子时分配。LIR 可在同次迭代内共用聚合槽，也能把 48 B 返回值直接写入随后的私有只读实参槽。这个入口要求参数 GC-free 且地址不会被观察或留存。入口安全点和协程帧按后续实际读取的引用字段保活，包括异常和清理路径。相邻的数值数组循环在满足前述条件时可以融合。直接调用也可特化返回字段。[值字段与取址用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-address/) · [装箱用例](../../tests/fixtures/compiler-correctness/optimization/lowering/boxing-reuse/)

### 原生耗时

基线为 `055b9be84`，最终编译器为 `57942b975`。各目标均为 release，在同一台机器上交替运行两版并核对返回值。三项应用基准使用相同规模和 8 个 seed，在进程内预热 200 ms、采样至少 300 ms。跨调用小程序核对完整进程的结果，装箱耗时只计循环所在的阶段，分配统计独立采集。每格给出 9 次的中位数，单位为 ms。括号内是耗时变化及新版的离散程度。应用基准与装箱用中位绝对偏差（MAD），其余用四分位距（IQR）。[应用基准及校验](../../benchmark/) · [跨调用基准](../../tests/benchmarks/value-snapshots/) · [装箱基准](../../tests/benchmarks/scalars/boxing.scoop)

| 用例 | macOS ARM64 · M4 Pro | Linux x86-64 · i7-12700H | Windows x86-64 · Xeon W-2133 |
| --- | ---: | ---: | ---: |
| 值记录数组 · value-records | 0.364 → 0.257（−29.4%，0.003） | 1.17 → 0.990（−15.6%，0.008） | 2.40 → 1.65（−31.2%，0.169） |
| 严格浮点数组 · array-transform | 0.654 → 0.648（−0.8%，0.003） | 2.24 → 2.25（+0.4%，0.021） | 4.92 → 5.09（+3.3%，0.206） |
| 哈希表 · hash-map | 4.27 → 4.35（+2.0%，0.032） | 8.04 → 8.20（+1.9%，0.009） | 20.35 → 20.76（+2.0%，2.36） |
| 48 B 只读调用，递归热路径 | 58.33 → 43.80（−24.9%，0.606） | 352.39 → 214.19（−39.2%，0.603） | 308.09 → 313.75（+1.8%，42.74） |
| 48 B 只读调用，不进入递归 | 34.79 → 34.79（≈0.0%，0.647） | 192.44 → 185.68（−3.5%，11.74） | 269.88 → 286.04（+6.0%，58.46） |
| 六个 Double 经 C 往返 | 673.36 → 674.42（+0.2%，3.79） | 1,154.00 → 1,155.40（+0.1%，9.45） | 1,161.43 → 1,120.53（−3.5%，63.62） |
| 递归读取字段 | 366.31 → 368.36（+0.6%，3.36） | 221.40 → 220.44（−0.4%，3.01） | 667.70 → 670.86（+0.5%，26.34） |
| 每 4096 次取一次真实地址 | 57.04 → 62.73（+10.0%，1.47） | 69.42 → 69.42（≈0.0%，3.94） | 170.06 → 175.80（+3.4%，41.16） |
| 零大小值装箱 1,000 万次 | 20.93 → 7.91（−62.2%，0.247） | 27.82 → 15.97（−42.6%，1.68） | 87.36 → 42.72（−51.1%，7.51） |

Windows 的 48 B 只读热路径在首轮中位数增加 1.8%。对同一对可执行文件另做 17 组交错测量得到 294.24 → 293.14 ms（−0.4%，两版 IQR 分别为 38.99 和 23.77 ms），收益在这台机器上未稳定复现。ARM64 的冷分支取址用例耗时增加 10.0%。两版独立提取的 `addresses` 函数目标对象逐字节相同，整程序的差异尚未归因。

### 复制、分配与 GC

- **值数组。** 对 131,072 个 24 B 记录，初始化、更新与求和由三遍合成一遍，每次完整运行的元素逻辑读写量由 12 MiB 降到 3 MiB。最终数组与归约校验均相同。函数体在三台机器上都变小。Windows 的栈帧从 152 B 增至 216 B，ARM64 与 Linux x86-64 分别维持 144 B 和 72 B。严格浮点的 `array-transform` 单列为对照。[循环源码](../../benchmark/scoop/src/objects.scoop) · [边界与条件更新](../../tests/fixtures/compiler-correctness/optimization/lowering/conditional-arrays/)
- **装箱。** 一个 16 B 的值在循环中被发布 0、1、64 次时，实际箱子分配从 0、1、64 次变为 0、1、1 次。取得箱子的引用后，复制该引用和从它派生接口视图都保留身份。[循环装箱](../../tests/fixtures/compiler-correctness/optimization/lowering/boxing-reuse/) · [跨 Cone 的箱子与接口视图](../../tests/fixtures/compiler-correctness/interfaces/artifacts/)
- **入口和挂起点。** `fieldAfterGc` 只在收集后读取第一个字段，机器根表中入口 poll 和显式收集两个站点的根数从 `[2, 1]` 变为 `[1, 1]`。ARM64 的栈帧从 48 B 降到 32 B，Linux x86-64 从 40 B 降到 24 B，Windows x86-64 从 72 B 降到 56 B。挂起后只需序号的协程帧从 104 B、5 个引用槽降到 96 B、4 个引用槽。并发挂起 256 个各持有一个 64 KiB 字节数组的协程后，收集再恢复，三次校验和均为 32,896。[入口根用例](../../tests/fixtures/compiler-correctness/optimization/lowering/value-field-roots/) · [协程测试](../../tests/fixtures/compiler-correctness/coroutines/field-snapshots/)
- **部分返回。** 热循环中两处 `HashMap.get` 只取标记与下标，插入路径保留 24 B 完整结果。ARM64 的两个字段改走寄存器，Windows x64 的返回槽从 24 B 缩至 16 B。ARM64 新专用入口额外占 1,484 B，原入口仍为 1,476 B。单独启用部分返回的 11 组交错测量中，`hash-map` 从 4.257 ms 到 4.322 ms（+1.5%）。`TreeMap.containsKey` 在专用入口只返回 Boolean。本次保留这两个有明确调用者的特化。完整分支在三台机器上的哈希表耗时中位数均增加约 2%。[HashMap 调用点](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/collections/hash_map.scoop) · [TreeMap 调用点](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/collections/tree_map.scoop)
- **只读借用。** 递归热路径和从不进入递归的对照共用同一个六字段 reader，只改变递归条件。ARM64 的早期实现把返回的 48 B 再复制进借用槽，后一个对照从 34.90 ms 退化到 42.56 ms。让生产者直接写入借用槽后，两版都约 34.79 ms。源程序真正取址、间接写入和异常路径仍按各自的存储语义处理。[LIR 栈槽选择](../../compiler/lir-lower/src/function/value_slots.rs) · [跨基本块回归](../../tests/fixtures/compiler-correctness/optimization/lowering/value-address/)
- **编译开销。** 仅比较值版本分析改动 `055b9be84` → `d56593bc4`，在 M4 Pro 上使用相同的预编译系统库交替新建 7 次应用缓存，`value-fields` 的编译中位数为 4,696 → 4,680 ms（−0.3%，MAD 分别为 11、13 ms）。该测量只覆盖这一个输入。[测试输入](../../tests/fixtures/compiler-correctness/optimization/lowering/value-fields/program.scoop)

| 实测量 | macOS ARM64 · M4 Pro | Linux x86-64 · i7-12700H | Windows x86-64 · Xeon W-2133 |
| --- | ---: | ---: | ---: |
| 零大小值装箱进程累计分配（B） | 160,006,288 → 2,224 | 160,006,288 → 2,224 | 160,006,288 → 2,224 |
| 256 个协程挂起并收集后的 large mapping 数量 | 256 → 0 | 256 → 0 | 256 → 0 |
| 同一时刻 GC 堆已提交字节（B） | 33,914,880 → 327,680 | 33,914,880 → 327,680 | 33,914,880 → 327,680 |
| fieldAfterGc 函数体（B） | 92 → 68 | 84 → 57 | 82 → 55 |
| valueRecords 函数体（B） | 1,712 → 1,024 | 2,018 → 1,039 | 2,004 → 1,149 |
| 应用基准可执行代码段（B） | 278,412 → 279,164 | 362,913 → 363,457 | 286,208 → 287,232 |

### 表示边界与正确性验证

旧编译器有一个可复现的问题。程序通过 `Ptr<Byte>` 只改 `@CLayout` 的内部与尾部 padding，所有命名字段都保持原值。字段拆分曾让先前的副本丢失写过的 padding。现在对地址可观察的值保留完整表示，分别验证旧副本、旧箱子和重读后的新箱子。`MaybeUninit<T>` 用例覆盖 GC-free wrapper 的原始字节，以及含托管引用的数组槽清零、重新写入、旧箱子在搬迁后解箱。两类用例均在 macOS ARM64、Linux x86-64 和 Windows x86-64 的普通、moving、minor 模式下核对了实际输出。[语言规范 §11.15](../specs/SCOOP-SPEC.md#1115-maybeuninitt) · [语言规范 §13.10](../specs/SCOOP-SPEC.md#1310-ptr-与原生函数指针) · [GC 用例](../../tests/fixtures/gc-correctness/maybe-uninit/gc/src/roots.scoop)

macOS 正式 fixture 全量发现 4,384 项，首轮通过 4,344 项，32 项平台不适用。首轮失败的 8 项在修正实现、断言或环境后逐项复验通过。Rust workspace 通过 6,555 项，另有 3 项 ignored，`scoop.std` 通过 114 项。最后一次返回槽优化另跑了 198 项 LIR 单测及 7 个受影响的 fixture，新增跨基本块断言在旧编译器上能复现多余复制。Linux 对最终编译器运行 16 个定向 fixture，24 个变体全部通过。Windows 的同一集合有 10 个适用 fixture，13 个变体全部通过，其余 6 个由 fixture 声明为不适用。macOS 与 Windows 另对同一引用和两个不同引用分别跑了 debug、release 的普通、moving 与 minor 模式，检查 `catch` 和 `finally` 后的对象内容。[异常路径用例](../../tests/fixtures/compiler-correctness/optimization/calls/ssa-roots/)
