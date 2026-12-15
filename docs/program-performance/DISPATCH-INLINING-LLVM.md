# 已知目标去虚化、`inline` 与 LLVM 优化设计

2026-12-03，已实现。调研基线为 Scoop `ed7416b93` 和仓库配套的 LLVM 22.1.8。release 对能证明唯一合法目标的调用应消除间接分派，即使保留了产生接收者的工厂调用。`inline` 给库作者一个独立的选择，在正文可用时建议编译器更积极地展开。LLVM 层已接入接收者守卫权重，并按目标采用有界浮点循环交错和穷尽 switch 转换。[语言规范 §8.4](../specs/SCOOP-SPEC.md#84-inline--crossinline--noinline--reified--tailrec) · [编译器规范 §2.19](../specs/SCOOP-IMPL-SPEC.md#219-优化与物理定义选择)

## 为什么需要两条调用规则

在 macOS ARM64 release 上，保持遍历和输入类型相同，仅在循环前增加依赖前一步结果的移位、加法与异或。范围对照增加 128 组，自定义游标对照增加 224 组。通过 `--emit optimizations` 取得调用点评分，并在最终可执行文件中定位迭代协议对应的指令。下面的 `bl` 直接调用已知入口，`blr` 通过接口槽里的地址调用。

| 遍历对象 | 小调用者 | 大调用者 |
| --- | --- | --- |
| `0L..<n` | `iterator()` 已展开，每轮 `bl LongRangeIterator.next` | 循环前 `bl LongRange.iterator`，每轮一次 `blr` |
| 用户自定义的 `Iterable<Long>`，工厂始终返回同一游标类 | 工厂和游标的 `next()` 均已展开 | 同样保留工厂直接调用和循环内的间接调用 |

大调用者中的 `LongRange.iterator()` 预计增长 33，所在区域尚余 384，内联收益为 96，计入调用者大小后的惩罚为 134，报告为 `not-profitable`。自定义工厂的对应分数为 96 和 132。仓库的 `showLongRange` 则已展开工厂，`next()` 去虚化后因评分保留直接调用。这些是改动前的调用点决策和机器码观测。[范围工厂与游标](../../sysroot/src/scoop.core/src/ranges.scoop) · [范围用例](../../tests/fixtures/language/ranges/semantics.scoop) · [调用点评分](../../compiler/mir-lower/src/optimization/inline/policy/score.rs)

### 已知目标的去虚化

现有 MIR 可以把某次调用的实参事实代入稳定正文，检查所有可达正常返回是否具有同一实际类型。基线只用这项检查给产生循环接收者的工厂估算内联收益，普通调用结果只从声明返回类型取得类型事实。因此工厂退回直接调用时，后继往往只看到 `Iterator<Long>`。[返回类型数据流](../../compiler/mir-lower/src/optimization/flow.rs) · [循环接收者的估价](../../compiler/mir-lower/src/optimization/inline/receiver_uses.rs)

1. 对已解析目标、结果用于后续动态调用的工厂或普通方法，按需查询本 Cone、已单态化或已导入的稳定 MIR 正文。复用现有实参常量与实际类型分析。所有可达正常返回都给出同一具体类型时，将它赋予调用结果的正常后继。先处理这个事实，再决定是否复制工厂正文。
2. 局部复制与类型转换传递已经证明的事实。分支和循环合流只保留一致的类型。不同实现合流、未知返回或取址后可能被写入的局部，沿用声明类型能支持的推断。工厂抛出时仍进入原 handler，handler 看到抛出时的局部状态。分析传递类型身份，GC 搬迁后的对象引用仍从原来的根恢复。
3. 使用点复用已有的 dispatch 解析，按具体类、虚表槽或精确接口应用、原槽位和完整签名选择合法入口，并保留 receiver 转换及必要的 unbox。入口确定后直接调用，即使该入口只有外部符号。调用目标、接收者适配或 ABI 仍不确定时，继续按原方式分派。静态 open 类型、当前可见实现的数量、训练中 100% 命中都不足以证明唯一性。[分派解析](../../compiler/mir-lower/src/optimization/dispatch.rs)
4. 保留工厂的实际执行、接收者和实参的求值次序、异常出口与副作用。工厂能否消除、游标能否按字段替换，由普通内联与逃逸分析另行决定。去虚化已经省掉的间接调用不再计入工厂的内联收益。首版复用当前可见正文和已有分析轮次，不要求全程序扫描或新的跨 Cone 返回类型摘要。

例如，`makeReader` 即使返回接口并保留调用，`readBack` 也能直接调用 `FixedReader.read`。去掉工厂的 `inline`，同一份类型证明仍应成立。

```scoop
interface Reader { fun read(): Long }
class FixedReader(val value: Long) : Reader {
    public override fun read(): Long = value
}
inline fun makeReader(value: Long): Reader = FixedReader(value)
fun readBack(value: Long): Long = makeReader(value).read()
```

保留工厂后，原始大调用者 `rangeLarge` 和 `customParamLarge` 的迭代调用均已消除 `blr`。另将两段原始循环的输入增至一千万，使用同一工具链，只改变返回类型传播。M4 Pro 上两版输出一致，范围循环每个调用点的间接调用由 1 变为 0，整个函数由 422 条指令减为 420 条。用户定义游标从 708 条减为 704 条，也由 1 次间接调用变为 0。各 11 对交替运行的耗时中位变化为 +0.79%、−0.07%，此负载未显示稳定提速。独立 provider／consumer 同时覆盖工厂副作用、同类型多返回、异常清理和多个运行期实现。[返回事实实现](../../compiler/mir-lower/src/optimization/flow/returns.rs) · [跨 Cone 消费方](../../tests/fixtures/compiler-correctness/devirtualization/artifacts/consumer/src/main.scoop)

### `inline` 如何影响选择

`inline` 表示“尽量内联”。函数标记作用于该实现，property 标记作用于其实际 getter 和 setter，accessor 标记只作用于自身。接口的 default body 在被选中时可使用自己的建议。抽象声明或外部声明缺少正文时没有展开机会，override 按自己的实现取标记。重复写法只计一次。泛型采用原有单态化规则，lambda 的返回边界与捕获规则仍由语言决定。`crossinline`、`noinline`、`reified`、`tailrec` 继续作为兼容语法处理。

parser 将标记保存在相应 AST 声明上，HIR 归一到函数或访问器实现。实际参与优化的本地正文、泛型模板和可移植普通正文携带同一个建议。预编译库随现有 `.slib` 优化正文或模板编码它，消费方按原实体身份导入。标记变化通过已有产物更新机制到达调用者。标记自身不扩大正文导出范围，也不参与符号身份、重载选择、类型检查或 ABI。读不到正文的调用点可以照常链接。[跨 Cone 成员正文](MEMBER-INLINING.md) · [可移植正文选择](../../compiler/hir/src/inline_body.rs)

release 在 LIR 的 GC roots 定稿前，由 MIR 内联器消费建议。首版只调整普通同步调用的收益判断，保留递归与深度限制、异常处理与 GC 合法性，以及区域和整个 caller 的累计增长上限。保留调用属于正常编译结果。debug 可保留普通调用，suspend 的 frame 合并仍使用其自身的合法性和成本规则。

普通评分拒绝带标记的非冷调用点、且净增长仍可容纳时，MIR 内联器再比较一次。设 `B热` 为已按该调用点热度加权的收益，`B原` 为同一组收益在普通热度下的分数。当 `B热 + B原 ≥ 正文尺寸惩罚 + 2 × 控制流复杂度` 时接受展开。这样可以在大调用者中展开小实现，循环热度仅加权一次。冷路径按普通评分选择，增长空间耗尽时保留调用。`--emit optimizations` 记录普通评分、源码建议改变的决定和最终拒绝理由。[普通内联评分与对照负载](CALL-SITE-INLINING.md) · [自然循环与整体增长](HOT-REGION-INLINING.md)

在相同的预编译 provider 和 release 调用者中，`ordinaryMix` 与 `hintedMix` 的普通收益均为 24，惩罚均为 42。有标记者报告 `inlined-by-hint`，无标记者保留直调。含十二轮乘法、移位和异或的热点是相反的例子。首版评分把循环热度重复计入，调用者由 24 条指令增长到 190 条，M4 Pro 的 11 对计时中位数增加 87.38%。最终评分保留该调用，复测相差 −0.18%，两版输出相同。首版两次单独冷构建为 4.73 s 和 4.72 s，尚无稳定的编译耗时差值。[跨 Cone 内联检查](../../tests/fixtures/compiler-correctness/inlining/artifacts) · [调用点评分](../../compiler/mir-lower/src/optimization/inline/policy)

## LLVM 的三个候选项

三项均在已有 release 管线上做了独立验证。普通 LLVM 优化按 callable 的 NoGc／Managed 条件选择，随后定稿逻辑根并运行 `rewrite-statepoints-for-gc`。后端机器优化等级为 O2。各项采用范围由对应目标的测量决定。[管线实现](../../compiler/codegen/src/statepoint/policy.rs) · [运行时规范 §3.2](../specs/SCOOP-RUNTIME-SPEC.md#32-safepoint-与机器根)

### 接收者守卫的分支权重

静态去虚化后仍有多种可能实现的调用点，可以消费现有接收者反馈。当前选择条件是同一类型至少命中 32 次，且占站点已提供观测的至少 90%。选择时同时保留该类型的命中数和其余观测数。将其附在 MIR／LIR 守卫的具体后继上，codegen 为条件跳转生成 LLVM `!prof branch_weights`，顺序对应命中边与后备边。宽计数按同一比例缩放到 LLVM 的 32 位权重，未观测到的后备边取最小正权重。交换后继时同步交换权重，删除守卫时丢弃权重。两条边都保留正常语义。[现有反馈选择与守卫生成](../../compiler/mir-lower/src/optimization/receivers.rs) · [LLVM 分支权重](https://releases.llvm.org/22.1.0/docs/BranchWeightMetadata.html)

性能对照使用相同训练记录、相同守卫与快慢路径，只改变权重。用独立输入分别测全命中、半命中、全未命中，检查热路布局和耗时。此前守卫特化的收益不能归到权重。普通分支继续使用 LLVM 的静态估计。一个独立的 ARM64 GC poll 探针中，仅给慢路径调用加现有的 `cold` 就已让快路径顺序执行，显式给慢边 1% 权重得到相同布局。源码级 `likely`／`unlikely` 留到有静态估计或现有反馈覆盖不到的真实负载时再评估。[实际反馈负载](../../tests/benchmarks/dispatch/json-receivers/src/main.scoop) · [GC poll 慢路径](../../compiler/codegen/src/function/gc/poll.rs)

在 M4 Pro 的三百万次 JSON 查找中，基线和候选使用相同训练与守卫，候选仅多一处 `weights=[3000000,1]`。最终 `repeatedLookups` 都是 764 条指令，带权重的版本在类型匹配时顺序执行；未匹配时才跳往动态分派。全命中、半命中、全未命中各 11 对，耗时中位变化为 +0.75%、−0.10%、−1.03%，结果分别为 21,000,000、30,000,000、39,000,000。保留该元数据以表达实际计数。[反馈专测](../../tests/fixtures/compiler-correctness/optimization/calls/receiver-feedback)

### ARM64 的有界 Managed 数组循环

基线为符合条件的内层设置 `llvm.loop.interleave.count = 1`。先在 ARM64 上对已经通过有界循环筛选、各元素独立的数组变换试值 2。向量宽度与每轮的向量组数分别控制。以 `transformDouble` 为例，两个方案的每组都是两个 Double，值 2 使每轮处理两组。目标调优复用现有内层标记，保留外层 poll、尾块、引用读写屏障和严格浮点求值顺序。顺序归约和已有引用读取展开路径沿用各自的策略。[有界循环实现](../../compiler/codegen/src/statepoint/bounded_loops.rs) · [LLVM 向量交错说明](https://releases.llvm.org/22.1.0/docs/Vectorizers.html#partial-unrolling-during-vectorization)

在 M4 Pro 上，65,536 元素、每进程遍历 1,024 次的两批各 15 对交替运行中，值 2 的配对耗时中位数分别下降 6.9% 和 7.0%，共 29/30 对更快。17 元素的 15 对中只有 6 对更快，中位耗时增加 0.7%。实施时对照完整调用方的机器码，覆盖短输入、尾块及长数组。只将有代表性收益的循环类别纳入对应目标的默认策略。[浮点数组内核](../../tests/benchmarks/arrays/floating/src/kernels.scoop) · [边界与特殊浮点值](../../tests/fixtures/compiler-correctness/optimization/lowering/float-arrays)

实际编译的 macOS ARM64 release 程序通过运行期选择的函数引用调用原版 `transformDouble`，两版输出逐项相同。M4 Pro 上交替运行 15 对，65,536 个元素用时中位数下降 6.36%，65,539 个（含尾块）下降 7.34%，各 15/15 对更快。17 个元素上升 1.39%，7/15 对更快。最终函数从 188 条增至 191 条指令，向量体每轮从一次变为两次 `fmul.2d`。综合负载内联进 `runArrays` 后，两版的 1,316 条指令相同，长 Double 变换耗时相差 +0.20%。默认启用范围为 macOS ARM64 上已通过有界循环检查、以元素步长读写浮点数且跨轮仅传递归纳变量的内层。LLVM 继续检查别名和向量化合法性。

### x86-64 的整数 switch

在现有 `simplifycfg` 位置分别试 `switch-to-arithmetic` 和 `switch-to-lookup`，观察整数或无 payload enum 到常量的映射。由 LLVM 根据实际 switch、默认边及目标成本选择算式、常量表或原控制流。两项开关作用在函数管线上。Managed 继续关闭块推测及公共指令提升／下沉，并验证同一函数中其他 switch 的常量和 relocation。只在通过原生对照的目标与管线上启用。[LLVM 22.1.8 SimplifyCFG](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Utils/SimplifyCFG.cpp) · [引用常量表回归用例](../../tests/fixtures/regressions/switch-reference-table/program/src/main.scoop)

| macOS x86-64 交叉生成的 release 函数 | 试验选项 | 整个函数的机器指令数 |
| --- | --- | --- |
| 窗口库 `menuRoleCode` | 算术映射 | 38 → 16 |
| 正则库 `RegexOption.mask` | 查表 | 30 → 17 |
| JSON 样本 `weight` | 查表 | 30 → 17 |
| 稀疏整数样本 `sparse` | 两项分别测试 | 41 → 41 |

`weight` 的 text 从 116 B 变为 47 B，另增加 48 B 常量表。同一样本组在 ARM64 上的机器指令数均未变化。下列原生对照决定最终启用范围。[窗口库映射](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/src/menu/description.scoop) · [正则选项](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.regex/src/options.scoop) · [密集与稀疏分派基准](../../tests/benchmarks/dispatch/multiway/src/main.scoop)

在 nuc12 的 Linux x86-64 GNU（Core i7-12700H）上，用同一工具链、系统库和输入分别编译原管线、仅算术化、仅查表、组合四个完整程序。测量进程固定在同一性能核，2,400 万次调用，11 轮轮换执行顺序并检查结果。对带可达默认臂的 Managed 映射，组合选项在密集非线性输入上用时下降 7.97%，在约 95% 进入默认臂的输入上却增加 20.78%，后者 11/11 对更慢。稀疏映射指令数保持 41。仅查表与两项组合的 ELF 逐字节相同，LLVM 在查表选项下也识别线性映射。

最终仅在 Linux x86-64 GNU release 对已有 switch 且每个 switch 的默认块以 `unreachable` 开头的函数启用 `switch-to-lookup`。每进程调用 2,400 万次，15 对原生对照通过函数引用执行穷尽的六路 JSON 枚举映射。构建基准 Cone 后，用 `weight`、`affine`、`weightNoGc`、`affineNoGc` 分别选择四个负载。[可复测的基准源码](../../tests/benchmarks/dispatch/enum-switches/src/main.scoop)

| 负载 | 基线耗时中位数 | 启用后 | 配对变化中位数 |
| --- | ---: | ---: | ---: |
| `weight` 非线性映射 | 90.44 ms | 77.64 ms | −17.02% |
| 线性枚举映射 | 67.54 ms | 46.63 ms | −28.11% |
| `@NoGC weight` | 67.87 ms | 46.27 ms | −31.29% |
| `@NoGC` 线性枚举映射 | 67.12 ms | 46.17 ms | −28.91% |

四组分别 15/15 对更快。映射均内联进真实执行的函数引用入口，四个入口从各 92 B 缩至 47 或 48 B。整个可执行文件的 `.text` 从 283,550 B 降至 283,358 B，`.rodata` 均为 90,916 B。带可达默认臂的整数对照、直接调用的仓库完整 JSON 分派程序各自生成与基线逐字节相同的 ELF。额外的 JSON 稠密、稀疏、整数默认臂耗时变化分别为 +0.20%、−0.28%、−0.27%。这里只把可执行文件有变化的四组计为收益。标准库真实查表在 GNU ELF 的关联常量归属由独立修复保证。[ELF 常量修复](https://github.com/scoop-lang/scoop/pull/311) · [目标策略](../../compiler/codegen/src/target/tuning.rs) · [SimplifyCFG 选择](../../compiler/codegen/src/statepoint/policy.rs)

### 其余 pass 的测量结果

| 候选 | 本轮取舍 |
| --- | --- |
| Managed 的一般 LICM | `mandelbrot` 能提走行内不变的除法。M4 Pro 上 15 对中仅 8 对更快，配对耗时中位数下降 0.4%。保留现有适用范围。 |
| NoGc 的 GVN PRE／load PRE、`mldst-motion`、晚期 SROA、`loop-deletion`、`vector-combine`、`aggressive-instcombine` | 八个现有函数逐项重放后，ARM64 指令与操作数相同。等出现具体漏优化样本再评估。 |
| `div-rem-pairs` | 标准库整数解析在 ARM64 已生成一次 `udiv` 和一次 `msub`。额外运行该 pass 在 x86-64 也未减少除法。 |
| `loop-idiom`、`jump-threading` | 清零样本在 ARM64 从 24 条指令变为 8 条并调用 `bzero`，既有清零计时未见改善。跳转线程化在历史分支负载出现过约 8% 回退。维持逐负载验证。 |

复测可直接使用仓库的 Mandelbrot、整数与值复制内核，以及标准库对同一输入求商和余数的解析循环。[数值内核](../../benchmark/scoop/src/numeric.scoop) · [循环样本](../../tests/benchmarks/codegen/loops.scoop) · [值复制样本](../../tests/benchmarks/codegen/pipeline.scoop) · [整数解析](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/text/integer_parse.scoop) · [清零和跳转线程化的历史计时](https://github.com/scoop-lang/scoop/blob/aa937c52e02120837e78c9a0c8b9572fd318e3a1/docs/milestone58/PERFORMANCE.md#L108-L115)

## 规范变更

| 文档 | 本次修订 |
| --- | --- |
| 语言规范 §2.1、§8.4 | 将 `inline` 从解析后忽略的修饰符改为逐调用点的尽量内联建议，定义函数、property、accessor、override 的作用范围，其余四个兼容修饰符仍然忽略。 |
| 编译器规范 §2.1、§2.2、§2.3 | AST 保留标记，HIR 将其归到实际实现，跨 Cone 模板和优化正文传递建议。release 消费方对能确定的合法入口直接调用。 |
| 编译器规范 §2.19 | 定义未展开工厂的返回类型传播、带建议的 MIR 评分、守卫边权重，以及已有 LLVM 管线选择目标相关交错因子和 switch 转换的边界。 |

运行时沿用 §3.2 的 safepoint 和 §3.3 的精确根合同。这些调优不增加运行时入口或调用 ABI。[语言规范](../specs/SCOOP-SPEC.md) · [编译器与产物规范](../specs/SCOOP-IMPL-SPEC.md) · [运行时规范](../specs/SCOOP-RUNTIME-SPEC.md)

## 交付顺序与验收

1. **先交付与内联无关的去虚化。** 用无标记的用户工厂覆盖大调用者、同类型的多个正常返回、不同类型合流及抛出路径。让一个工厂实际保留调用，检查其副作用只发生一次，循环体调用已解析为具体实现。再用单独构建的 provider／consumer 复测，保留一个确有多个运行期实现的对照。机器码按对应调用点核验，避免把分配用的 TLS 间接调用误算为 `next()`。[已有去虚化专测](../../tests/fixtures/compiler-correctness/devirtualization)
2. **单独交付 `inline` 建议。** 在已启用上述静态去虚化的同一工具链和调用点，对比有无标记的 release 决策。验证小的热点实现可因建议而展开，递归、缺少正文及增长过大的例子仍能正常编译并保留调用。覆盖普通成员、property／单个 accessor、override 与继承的默认实现、本 Cone 泛型及独立预编译库。以循环吞吐、调用者 text 和编译时间判断评分参数。用现有异常和 moving GC 专测检查展开后的求值次序、异常边和实际活跃根。声明语法与 debug 行为在编译器正确性专测中核对。[内联决策与跨 Cone 用例](../../tests/fixtures/compiler-correctness/inlining) · [编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)
3. **三个 LLVM 候选各自做 A/B。** 每次只改变对应权重、交错因子或 SimplifyCFG 选项。先核对输出、目标汇编及受影响的 roots／stackmap，再比较代表性输入和反例。权重以相同守卫为基线，向量交错以现有因子 1 为基线，两个 switch 选项分别以原管线为基线。实施记录分别写明目标、输入、耗时、代码尺寸与采用范围。[性能实施记录](PROGRESS.md)

## 验证结果

| 环境 | 已验证内容 |
| --- | --- |
| macOS ARM64，M4 Pro | 相关六个 Rust crate 的 4,368 项单测通过。去虚化、内联、反馈、严格浮点及引用表的 16 个 CLI fixture 共 29 个变体、108 个子进程通过。本机性能数据均来自 ARM64 原生程序。 |
| Linux x86-64 GNU，nuc12 | 用当前编译器重建 core、std、json 和常规／stress runtime。跨 Cone 去虚化与内联、反馈、严格浮点和引用表 5 个 CLI fixture 共 8 个变体、41 个子进程通过。16 个对象分区测试及 3 个 ELF 元数据测试通过。x86-64 表格中的性能均在该机原生测得。 |
| Windows x86-64，MSVC UCRT | release 的两组独立 provider／consumer 通过 MIR 检查、链接及运行。反馈训练、搬迁 GC 下的命中及未命中路径和引用常量表也通过。另通过 16 项对象分区测试及 LLVM 守卫权重顺序专测。该平台只验证正确性。 |

Linux 验证期间独立修复了 LLVM 新生成的常量与 Scoop 元数据的 ELF 归属，以及 Linux 原生测试的旧 struct 构造参数和目标筛选。两项修复均已先合入 main。[ELF 常量修复 #311](https://github.com/scoop-lang/scoop/pull/311) · [Linux 测试修复 #313](https://github.com/scoop-lang/scoop/pull/313)
