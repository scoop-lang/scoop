# PGO 下一阶段规划

2026-12-08 合入主线 `2bacd89354` 时，两个标量负载都未显示加速，留出的 Boolean hash 回退了 18.13%。这份调研记录了当时选定四项改进的原因。实现分支已完成四项改动，下面的原型数据保留作对照。[原型基线](VALIDATION.md#2026-12-08-主线同步与标量复测) · [四项设计与验收条件](DESIGN.md#115-下一阶段验收) · [改动后的实测](VALIDATION.md#2026-12-08-反馈构建的循环分块与调用上下文)

与成熟 PGO 对照后选定的后续五项工作，按依赖另列在主设计中。[后续实施顺序与验收标准](DESIGN.md#116-五项缺口的实施顺序与验收)

## 调研时的原型

`scoop pgo instrument` 用 release 优化和默认行表生成训练程序。Scoop 在 MIR 标记正文入口、基本块、调用点和条件分支两条边。内联后的物理计数器通过映射关联到逻辑位置。compiler-rt 写出 `.profraw`，`llvm-profdata merge` 生成 indexed profile。`scoop pgo optimize` 用配套 Release/full 系统库构建无探针程序。默认内联先完成，反馈只在追加阶段竞争剩余的代码增长空间。调用点热度和字符串优化可消费反馈。`--profile-use-required` 检查源码构建是否有优化实际消费反馈，速度需要另行测量。[编译器合同](../specs/SCOOP-IMPL-SPEC.md) · [原型设计](DESIGN.md)

主线已有两项可复用的能力。MIR 和 LIR 的条件分支均可携带两个权重，LLVM 后端会按真、假后继的顺序发射 `!prof branch_weights`。接口及虚调用也已有精确类型采集、带检查的直接调用和原分派回退。调研时，权重来自类型检查，接收者反馈由 Cone 配置驱动。这两条路径后来分别接入了普通条件边计数与 `scoop pgo` 的接收者训练数据。[LLVM 发射](../../compiler/codegen/src/function.rs) · [接收者优化](../../compiler/mir-lower/src/optimization/receivers.rs) · [接收者 CLI 用例](../../tests/fixtures/compiler-correctness/profiling/receivers/fixture.toml)

## 1. 恢复循环分块，区分内联副本的热度

本轮仅用 Long hash 训练。相同 Release/full 条件下，Long hash 的内核墙钟中位数增加 0.90%，留出的 Boolean hash 增加 18.13%。普通构建的标量程序有四个 `poll.chunk` 块，反馈构建为零。反馈模式也会为位置插入 MIR 标记和独立边块，标量循环识别对区域结构和语句种类有约束。先在同一组参数下分别比较普通 release、现有反馈构建、仅清理反馈标记与冗余边块的构建，量化结构差异对耗时的贡献。[位置插入](../../compiler/mir-lower/src/profiling/insert.rs) · [循环分块](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks.rs) · [标量负载](../../tests/benchmarks/scalars/operations.scoop)

设计选定在 Use 模式将逻辑来源附在原 MIR 块、调用和分支上，保留程序原有控制流。隔离标记和多余边块的对照用于量化这项改动的影响。训练模式仍须在真正经过的边上准确计数。用已训练及留出输入检查结果、LIR 分块和墙钟，并验证既有的最长轮询间隔、异常出口及 GC 行为。[控制流与内联上下文](DESIGN.md#73-反馈构建的控制流与内联上下文) · [循环专测](../../compiler/mir-lower/src/tests/optimization/poll_chunks.rs)

主线同步时，训练映射已有 `inlined_at`。当时 reader 先按正文和展开栈配对分子、分母，再把结果累加到逻辑正文位置。当时内联评分只按 `marker.site` 查询。同一 helper 在热、冷两个 caller 中各有一份展开时，两份数据会被合并。现已让评分以逻辑位置和展开栈查询，明确区分实测零、缺测与部分覆盖。反馈阶段才产生的新副本沿用静态热度，直至有对应的观测。验收用同一 helper 两份热度相反的副本，检查追加决策、已消耗的增长额度和留出输入。[反馈读取](../../compiler/profile/src/feedback.rs) · [内联评分](../../compiler/mir-lower/src/optimization/inline/policy/heat.rs) · [Clang 的内联后上下文采集](https://releases.llvm.org/22.1.0/tools/clang/docs/UsersManual.html#profiling-with-instrumentation)

## 2. 让普通条件分支使用已经采到的边计数

先接通 `if` 和循环条件的 `ThenEdge`、`ElseEdge`。在逻辑分支仍可辨认时，将同一上下文中成对、有效的两条边计数投影到现有 `Branch.weights`。按比例把 64 位计数缩放到 32 位，保持后继顺序。条件取反时交换权重，拆边时跟随原选择点。二者皆零、缺测、或 CFG 改写后无法证明对应关系时，使用普通静态策略。零次路径仍须正确执行。Scoop 计数位置在 MIR 定义，直接给后端传通用的 LLVM profile-use 开关不能建立这层对应。[逻辑边插入](../../compiler/mir-lower/src/profiling/insert.rs) · [LLVM 22.1.8 分支权重格式](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/docs/BranchWeightMetadata.rst)

验收先用一个明显偏向单侧的条件，核对训练计数、最终 LLVM 权重顺序及反向输入的结果，再覆盖零计数、超大计数和条件取反。用实际热循环或解析负载测量代码布局和耗时。`switch` 需要包含 default 在内的逐后继映射与对应训练位置，另在有实际负载时补齐。[LLVM IR 权重发射专测](../../compiler/codegen/src/tests/smoke.rs)

## 3. 将已有接收者类型反馈接入训练命令

现有 `[optimization].collect-receivers` 采集优化后仍保留的动态调用。runtime 将站点、稳定运行时类型 ID 和次数写到 `SCOOP_RECEIVER_PROFILE`，`[optimization].receivers` 可消费这些记录。候选至少命中 32 次并占本站点的四分之一，优势类型或有可内联小正文的候选能进入带检查的直接调用，其余类型继续走普通接口或虚分派。[编译器选择与改写](../../compiler/mir-lower/src/optimization/receivers.rs) · [runtime 写出](../../runtime/src/receiver_profile.c)

集成时让每个训练进程写独立文件，再按 Cone、站点和类型累加，将结果交给同一个 MIR 消费者。现有 runtime 以覆盖模式写单一路径，多个进程共用路径会丢记录。现有站点键含 Cone、callable、源码字节范围以及优化后剩余动态调用的序号。追加内联可能改变序号或制造另一份同源调用。应先让训练和反馈使用可对应的位置及展开上下文，遇到不匹配就走普通分派。已有手工配置入口可以继续使用同一组选择与改写逻辑。[采集及消费用例](../../tests/fixtures/compiler-correctness/optimization/calls/receiver-feedback/fixture.toml)

主线已有手工接收者反馈的 JSON 对照。在默认 release 链接下，三百万次查找全部命中时从 125.87 降至 119.91 ms，全部走回退时从 136.70 增至 138.29 ms。两组完整解码耗时变化均不足 0.1%。因此集成后的验收应同时保留查找内核与完整解码，并分别记录所选站点及代码体积。[主线原始对照](../program-performance/COMPILER-OPTIMIZATION-PLAN.md#按-cone-消费接收者反馈的实施结果)

用两个训练进程验证次数相加。再做 99∶1 训练、1∶99 留出并引入第三种类型，验证命中、回退、异常和移动 GC 下的返回值。从 MIR 确认同一站点只生成一次类型检查。性能用仓库的 JSON 分派负载同时测训练分布与留出分布，再决定为哪些场景启用。[JSON 接收者基准](../../tests/benchmarks/dispatch/json-receivers)

## 4. 用训练成本和真实负载决定后续投入

本轮在相同输入的六对交错比较中，插桩训练的内核墙钟为普通 release 的 27.91 倍（Long hash）和 85.20 倍（Boolean hash）。训练产物的机器代码段从 130,248 增至 175,880 字节。应先定位热循环实际执行了哪些计数更新。若原子计数占主导，优先试验在普通控制流上省去可由相邻边推导的重复计数；对异常边、提前退出和并发更新分别验证总数。LLVM 的生成与读取在相同 IR 阶段选边，可作为减少计数器的参照。[本轮开销与测量条件](VALIDATION.md#2026-12-08-主线同步与标量复测) · [LLVM 22.1.8 插桩与流量推导](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Instrumentation/PGOInstrumentation.cpp)

每项优化都用相同目标、工具链、优化级别、模板导出范围和系统库比较 Release/full 与 PGO/full。训练输入按实际使用频率组合，另留一组不同分布的输入。默认合并会累加执行次数，只有样本代表的流量比例确实不同时才需要显式加权。分别报告输出一致性、内核墙钟／CPU、编译时间、代码大小、训练开销和反馈消费。至少保留标量回归、双调用点以及一个真实的 JSON 分派负载。出现可重复的留出回退时，先定位触发它的转换，再讨论默认启用。函数布局、闭包目标提升和常量值特化待上述负载显示具体瓶颈后再排期。[配对测量入口](../../tests/benchmarks/profiling/README.md) · [llvm-profdata 合并与权重](https://releases.llvm.org/22.1.0/docs/CommandGuide/llvm-profdata.html#merge)

11 月提出的其它候选优化及先前排序保存在[原型规划的历史版本](https://github.com/scoop-lang/scoop/blob/2b34a70a743eb0df28d7ec6785457d776ac5be02/docs/profiling/NEXT-STEPS.md)。
