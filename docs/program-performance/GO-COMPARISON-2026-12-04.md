# 从 Scoop / Go 稳态基准选择下一轮编译优化

2026-12-04 在 Apple M4 Pro 上，用主线 `f90f9a8e5` 与 Go 1.27.4 重跑 20 项负载。编译器最值得先改的是连续循环的归纳变量识别。系统库中收益最大的是整数解析改用 UTF-8 字节扫描。接口分派仍有最大的相对差距，已有接收者反馈机制可以用来验证更便宜的调用路径。[上一轮正式数据](../../benchmark/results/2026-11-21/TABLES.md) · [基准源码与测量约定](../../benchmark/README.md)

## 差距集中在哪些负载

时间为每次完整 kernel 的毫秒数，倍数为 Scoop 耗时除以 Go 耗时。下表是两轮中差距最大的同六项。按 20 个工作负载各计一次，两轮都各有 8 项 Scoop 较快，耗时比的中位数分别为 1.048 和 1.076。应用的整体收益取决于这些路径在应用中占多少时间。

| 工作负载 | 11 月 21 日倍数 | 本轮 Scoop ms | 本轮 Go ms | 本轮倍数 |
| --- | ---: | ---: | ---: | ---: |
| interface-dispatch | 3.05 | 1.424 | 0.378 | 3.77 |
| integer-parse | 2.95 | 3.325 | 1.305 | 2.55 |
| unicode-scan | 3.54 | 0.593 | 0.317 | 1.87 |
| list-grow | 1.69 | 0.590 | 0.328 | 1.80 |
| value-records | 1.75 | 0.392 | 0.223 | 1.75 |
| array-transform | 1.66 | 0.761 | 0.465 | 1.64 |

## 先改 MIR 对连续循环的识别

`array-transform` 分配三个等长的 Double 数组。两个相邻的 `while` 循环共用 `i`，其间执行 `i = 0L`。当前 MIR 在整个函数内收集对该 local 的写入，只有恰好两处写入才继续证明归纳关系。第二个循环的初始化和递增足以让第一个循环也失去资格。生成的乘加循环每个元素执行一次 poll 快速检查、三次数组上界比较和一组标量浮点乘加。数组初始化已有向量路径。[计数循环识别](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks/recognize.rs) · [实际内核](../../benchmark/scoop/src/numeric.scoop)

保持数组、元素运算和归约顺序相同，只让第二个循环使用新 local。现有优化就能生成每 64 次迭代一个完整块，ARM64 乘加正文出现 `fmul.2d` 和 `fadd.2d`，求和按原顺序执行。首组五对运行从 0.790 降至 0.635 ms，实际计时产物中找到了对应的标量或向量指令序列。再做仅改 `arrayTransform` 的独立复测，七对从 **0.806 降至 0.652 ms（−19.0%）**，每对降低 18.1%～19.9%，完整程序的 `__text` 增加 436 B。首组两版单独执行八次的分配量均为 50,332,320 B，均有三次 full GC。[现有数组范围证明](ARRAY-BOUNDS.md) · [LLVM 22 的循环向量化与归约](https://releases.llvm.org/22.1.0/docs/Vectorizers.html)

建议按当前自然循环的入口定义、到达该入口的赋值和唯一循环更新判定，允许同一 local 在退出后重新赋值，复用现有的支配关系、长度 guard、64 次分块和尾部。验收用原样复用 `i` 的源码，再覆盖循环出口读取 `i`、条件重置、取址、循环内额外更新、63/64/65 个元素以及严格浮点求和。core 的 UTF-8 编码、math 的多轮整数运算也有循环间重置索引的真实写法，可作为扩大覆盖时的样本。[UTF-8 编码](../../sysroot/src/scoop.core/src/utf8_encoding.scoop) · [Montgomery 乘法](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.math/src/internal/integer/montgomery.scoop)

## 整数解析先消除逐数字的迭代器工作

`String.toLong()` 的默认十进制路径进入通用的 `parseIntegerMagnitude`。实际机器码创建 `StringIterator`，数字循环调用 `textDigit` 和 UTF-8 标量解码 helper。语法只接收 ASCII 的数字和大小写字母，UTF-8 首个高位字节已经足以拒绝该输入。Go 的解析实现也按字节识别数字，并为常用进制准备溢出阈值。[Scoop 解析正文](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/text/integer_parse.scoop) · [Scoop 数字语法](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/text/number_format.scoop) · [Go 整数解析实现](https://go.dev/src/internal/strconv/atoi.go)

在隔离的 core/std 中做了两步对照。第一步把 `StringIterator.next` 的标量解码和游标推进放到一起。第二步让整数解析直接从 String 读字节，保留进制 2～36、符号处理、正负上下限和原有错误行为。原型用一个很小的 core 转发函数访问已有的有界字节读取，整个解析过程无需复制字节数组或 pin String。基准应用源码相同，重建原版库的对照可执行文件与发布工具链构建的基线逐字节相同。

| 七个独立进程的中位数 | 原版 ms | 合并 UTF-8 解码与推进 ms | 再将整数解析改为字节扫描 ms |
| --- | ---: | ---: | ---: |
| 10 万次整数解析，含 256 个输入字符串的构造 | 3.307 | 3.330 | **1.406** |
| 混合 Unicode 遍历 | 0.594 | 0.584 | 0.587 |

整数解析的总耗时下降 **57.5%**。独立执行八次完整内核，分配从 **25,693,344 B 降至 93,344 B**，差额恰好每次解析 32 B，minor GC 从 24 次降至 0 次。机器码在数字循环内直接 `ldrb`。这些数据包括输入构造，暂停时间没有被当作全部提速的解释。建议先交付库的字节扫描，沿用原来的受检和返回 None 两组 API。整数边界、错误及字符串的四项定向 Cone 测试已通过，覆盖全角数字、阿拉伯数字、嵌入 NUL、非法进制和整数溢出。[整数边界测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/tests/text/integers/main.scoop) · [错误路径测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/tests/text/parse-errors/main.scoop)

这里还有一项可以单独计量的**编译器优化**。调用方传入常量进制 10 和 Long 上下限，跨 Cone 的实际调用仍进入通用实现，每串先执行一次 `udiv`。在库副本中复制同一解析正文，代入这三个常量，其他进制和类型沿用通用入口，模拟编译器按实参特化。特化后的字节版正文消除了运行时除法。七对独立对照从 **1.355 降至 1.225 ms（−9.6%）**，每对都更快，程序 `__text` 比通用字节版增加 424 B。保留标量迭代器时，相同做法的五对中位数从 3.425 降到 3.277 ms（−4.3%）。两组百分比各自使用同期对照。原版和最终原型另通过 35 种进制的有符号和无符号边界、溢出、无效后缀以及 UTF-8 各宽度边界校验。可先在已有正文的热调用点尝试按实参特化，结合代码增长和独立消费者收益决定是否采用。[Scoop 的正文导入](BODY-EXPORT.md) · [LLVM 22.1.8 的函数特化实现](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/IPO/FunctionSpecialization.cpp)

Unicode 的独立收益仅约 **1.6%**，两版进程范围重叠，分配均为 208,352 B。基线的 `String.iterator` 和 `next` 在此循环已经内联，优化报告对 `StringIterator.<init>` 给出 `no-mir-body`，循环仍从真实对象读写游标并逐标量检查 poll。下一项编译器实验应让调用方取得这个小构造器所需的正文，检查现有标量替换能否把游标放进局部值。以 ASCII、混合文本、短串、提前退出和迭代器外逃分别验证。Go 的字符串 range 在 ASCII 上直接前进，遇到多字节才调用解码器。[Scoop 游标](../../sysroot/src/scoop.core/src/string_iterator.scoop) · [以往单独展开 ASCII 的跨平台结果](STRING-READS.md) · [Go 字符串 range lowering](https://go.dev/src/cmd/compile/internal/walk/range.go)

## 动态分派按调用点决定

四个实现轮流接收调用，各占 25%。Scoop 和 Go 的机器码都保留间接调用。Scoop 的计时循环还会读 64 槽数组的长度、检查 `i & 63`、执行 poll 快速检查，并在 Managed 调用前后保存和恢复根。Go 的对应循环可从栈上的 64 槽表按掩码直接取接口值。Scoop 八次内核合计分配 20,768 B，minor/full GC 都为零。保留普通 GC 合同时，可先尝试传播新建数组的不可变长度，证明本例中掩码索引始终合法。这一步的单独收益仍待测量。[Scoop 分派内核](../../benchmark/scoop/src/objects.scoop) · [Go 分派内核](../../benchmark/go/objects.go)

| 同一 50 万次调用负载 | 同组对照 ms | 候选 ms | 耗时变化 |
| --- | ---: | ---: | ---: |
| 源码对 Add 做一次 `is` 判断，其余走原分派 | 1.462 | 1.329 | −9.1% |
| 源码依次判断四类，保留后备 | 1.462 | 2.601 | +77.9% |
| 现有 PGO 生成一次 Add 精确类型描述符比较 | 1.447 | 1.091 | **−24.6%** |

前两行是五组独立进程，源码版四个分支最多调用通用 `scoop_rt_is_instance` 四次。第三行是七对独立进程。先以只执行第一个 Add 的短输入训练，再在原始四类均匀负载上评估，七对均降低 24.2%～25.3%，`__text` 增加 44 B。精确守卫命中后执行内联加法，其他三类继续间接调用。用真正的均匀负载训练时，计时调用点四类各占 25%，现有“至少 32 次且占比至少 90%”的策略没有选择目标，生成的可执行文件与普通 release 相同。[反馈选择与后备](../../compiler/mir-lower/src/optimization/receivers.rs) · [精确比较与通用类型测试的 lowering](../../compiler/lir-lower/src/function/expression.rs)

另外构建一份能在填表时切换接收者分布的程序，热循环相同。使用同一份 PGO 可执行文件，每种分布与其基线交错测五对，按各自的独立 Python 结果校验。

| 64 个槽的接收者分布 | Add 命中率 | 普通 ms | 一次精确守卫 ms | 耗时变化 |
| --- | ---: | ---: | ---: | ---: |
| 四类轮转 | 25% | 1.408 | 1.075 | −23.6% |
| 四类各 16 槽，固定种子打乱槽位 | 25% | 1.418 | 1.078 | −24.0% |
| 仅其余三类 | 0% | 1.456 | 1.463 | +0.5% |

这使低于 90% 但命中后能内联极短方法的调用点值得继续做。下一步可将守卫成本、命中频率、能省掉的调用和机器码增长纳入现有调用点选择。打乱组仍反复遍历同一张表，最终策略还应在真实消费者的独立输入上验证。现有 JSON 对照就显示，查找循环的收益进入完整解码后会明显缩小。[已有 JSON 双输入与 miss 对照](COMPILER-OPTIMIZATION-PLAN.md#按-cone-消费接收者反馈的实施结果)

## 两项后续定位

- `value-records` 的 Particle 是连续存储的三个 Long。当前分块器的类型选择没有接收普通 struct，改用独立循环变量后，初始化、更新、求和仍逐元素检查 poll。可先扩展到无托管引用、字段操作不抛出的简单聚合，观察真实的 24 字节步长访存、块边界和端到端时间。这项与值类型传参、返回槽优化有不同的命中条件。[分块器操作选择](https://github.com/scoop-lang/scoop/blob/6f371d0589eb69da4702cfc6d38d148c297c3dd3/compiler/mir-lower/src/optimization/poll_chunks/operations.rs) · [已交付的值类型优化](VALUE-TYPE-OPTIMIZATIONS.md)
- `list-grow` 应先分开量追加、扩容复制和求和。最终追加快路已内联，求和循环仍检查逻辑元素数和后备数组长度。仅拆开索引变量的五对试验中，两组进程范围为 0.351～0.529 和 0.342～0.583 ms，配对方向不一致。保留增长策略和逃逸语义，待分段数据出来再选择编译器或库改动。[ArrayList 实现](../../sysroot/src/scoop.core/src/array_list.scoop)

## 测量范围

macOS 27.2.1、Apple M4 Pro、Darwin ARM64，Scoop 使用与提交对应的发布组件、LLVM 22.1.8、release 和普通 runtime，Go 使用默认优化。20 项各跑 3 对独立进程，交替顺序，每进程预热 500 ms、采 5 批，每批至少 200 ms。正式计时和原型对照使用原输入规模，逐进程核对 42～49 八个 seed 的独立 Python 参考值和每批校验和。改变接收者分布的实验按其新序列计算参考值。GC 计数另跑，具名反汇编来自单独的 `--keep-symbols` 构建。桌面未绑核，跨日期数据用于识别热点，本轮的原型收益均来自同期对照。[完整规模的参考值](../../benchmark/results/2026-11-07/full-verification.json) · [计时与校验实现](../../benchmark/run.py)

研究原型、重建的库、MIR、汇编和原始样本保存在本机仓库外的 `~/repos/scoop-work/runtime-opt-20261204.2AfnSL/`。其中 `measure.py` 调用仓库的计时和校验函数，`make-variants.py`、`text-build.py` 和 `constants.py` 生成循环及解析对照，`pgo.py` 和 `distributions.py` 生成反馈及分布对照。以上原型在 Darwin ARM64 上测量，基线为当时的主线。

## 实现与复测

同一台 M4 Pro 同期交错运行基线 `f90f9a8e5`、实现分支 `820143e6f` 和 Go 1.27.4。20 项各取 3 个独立进程的中位数，每进程预热 500 ms、测 5 批，每批至少 200 ms。普通 release 的 Scoop/Go 耗时比中位数从 **1.087 降至 1.014**，快于 Go 的项目从 8 项增至 10 项。下表列出本轮直接针对的负载，时间单位为 ms。Unicode 的新版和 Go 进程耗时范围重叠。PGO 使用单独对照。[工作分支](https://github.com/scoop-lang/scoop/tree/codex/steady-state-optimizations)

| 工作负载 | 基线 Scoop | 新版 Scoop | Go | Scoop 耗时变化 |
| --- | ---: | ---: | ---: | ---: |
| integer-parse | 3.403 | 1.107 | 1.165 | −67.5% |
| unicode-scan | 0.594 | 0.314 | 0.318 | −47.1% |
| array-transform | 0.848 | 0.683 | 0.493 | −19.4% |
| value-records | 0.425 | 0.382 | 0.228 | −10.1% |
| interface-dispatch | 1.496 | 1.482 | 0.383 | −0.9% |

- **整数解析。** core 提供有界 UTF-8 字节读取，std 按字节识别数字。普通跨库包装函数可引用已解析的泛型调用，热调用点的实参消除整数除法时纳入现有内联收益估算，常量进制 10 在真实消费方生效。8 次完整内核的分配从 25,693,344 B 降至 93,344 B，minor GC 从 24 次降至 0 次。[字节读取](https://github.com/scoop-lang/scoop/pull/324) · [跨库泛型调用](https://github.com/scoop-lang/scoop/pull/325)
- **Unicode 遍历。** 小型逐字段构造器可以跨 Cone 内联，标量替换消除了 `StringIterator` 分配。8 次完整内核少分配 25,600 B，单独做这一步的计时有波动。再让首字节同时决定标量解码与游标步长，七组独立对照中原版、仅标量替换、两项同时生效分别为 0.595、0.641、0.400 ms。短串、四种宽度、提前退出、耗尽和外逃后经历 GC 的路径均有覆盖。[构造器与逃逸测试](https://github.com/scoop-lang/scoop/pull/326)
- **数组循环。** 归纳变量按每个自然循环识别，两轮循环可以复用同一个源码变量。无托管引用的普通记录进入已有 poll 分块，异常前缀、尾部和严格浮点归约保持。已知分配或字面量的不可变长度可随局部引用传播。原始分派负载的 MIR 消除了一次循环内长度读取，单项五对中位数从 1.507 降至 1.499 ms。
- **接口分派。** 在至少命中 32 次的前提下，短直线叶子方法可在接收者占比达到 25% 时取得唯一的精确类型守卫。用四种各占 25% 的实际调用训练，当期普通与 PGO release 的七对中位数为 **1.466 和 1.083 ms（−26.1%）**。同一反馈产物在额外的轮转、打乱、全部未命中输入中，五对分别为 1.478 → 1.089、1.471 → 1.090、1.494 → 1.469 ms。真正的 JSON Map 查找两种实现各出现 150 万次，候选方法超出短叶子范围，消费反馈后程序与普通版逐字节相同。完整基准程序的 Mach-O `__text` 从 278,632 B 变为 278,476 B，启用上述 PGO 后为 278,540 B。[反馈配置](https://github.com/scoop-lang/scoop-programming-skill/blob/main/skills/scoop-programming/references/projects-and-tools.md#测试和诊断)

**其余负载。** `list-grow` 的分段实验中，自然增长追加约 0.40 ms，预留容量追加约 0.30 ms，两者求和都约 0.04 ms。这轮保留现有增长策略。完整基准中该项从 0.538 变为 0.587 ms，另做七对复测的单对变化跨 −35% 至 +64%，八次运行的分配量相同。七对独立复测中，`hash-map` 从 4.291 变为 4.363 ms（+1.7%），`decimal-format` 从 0.351 变为 0.368 ms（+4.8%）。单步对照中最后一次迭代器正文变更前后，这两项及 `list-grow` 的消费方 MIR 相同，时间差的原因尚未确定。

### x86-64 原生复测

Linux GNU 和 Windows MSVC/UCRT 均使用同日发布的基线工具链 `f90f9a8e5`，以相同的基准源码和原始输入规模构建。下表为 3 对交错进程的中位数，每个进程预热 350 ms、测 4 批，每批至少 140 ms。接口分派一行在新版普通 release 与新版 PGO 之间比较，训练时四个类型均匀出现。

| 工作负载 | Linux 基线 → 新版 ms | Windows 基线 → 新版 ms |
| --- | ---: | ---: |
| array-transform | 2.096 → 2.026（-3.4%） | 5.456 → 4.401（-19.3%） |
| value-records | 1.066 → 1.122（+5.3%） | 2.582 → 2.264（-12.3%） |
| unicode-scan | 0.731 → 0.234（-68.0%） | 1.058 → 0.632（-40.2%） |
| integer-parse | 4.730 → 1.232（-73.9%） | 8.492 → 2.971（-65.0%） |
| interface-dispatch，普通 → PGO | 0.913 → 0.921（+0.8%） | 1.378 → 1.368（-0.7%） |

Linux 的记录数组首轮出现回退。固定 nuc12 的同一颗性能核再测七对，记录数组从 0.983 变为 0.986 ms，浮点数组从 1.917 降至 1.866 ms，普通与 PGO 分派分别为 0.910 和 0.917 ms。混合接收者的守卫收益随目标机器而变。

三台机器各核对了 20 项负载、每项 8 个 seed 的完整规模独立参考值，验证了 2 至 36 进制和 UTF-8 标量边界。五组编译器 fixture 在每台机器上共运行 9 个变体、40 个进程，覆盖数组边界与尾部、整数特化、PGO 命中与后备及跨 Cone 构造器。macOS 另通过 MIR、MIR lowering 和相关 HIR 的 474 项 Rust 测试，以及 core/std 的定向 Cone 测试。原始计时和验证记录保存在本机仓库外的 `~/repos/scoop-work/steady-state-impl-20261204/results/`。

### 普通接口分派的调用期间根

以 `8cfd81320835` 为基线，在两台机器上用 LLVM 22.1.8 原生编译并运行普通 release 的 `interface-dispatch`。同一平台两次构建使用相同的预编译系统库。分别从基线源码重建后，两台机器均得到与计时基线逐字节相同的程序。64 个数组元素轮流提供四个实现，每种占 25%。每次内核执行 50 万次间接调用。新旧程序交错运行 9 对独立进程，每个进程预热 500 ms，再测 5 批，每批至少 200 ms。每个进程均核对 8 个种子的独立参考结果和每批校验值。表中时间为各进程中位数的中位数，变化单独按配对求中位数。

| 目标与默认策略 | 基线（ms） | 新版（ms） | 配对耗时变化 | 9 对范围 |
| --- | ---: | ---: | ---: | ---: |
| macOS ARM64，Apple M4 Pro，显式根槽 | 1.449 | 0.888 | −38.77% | −38.91% 至 −38.62% |
| Linux x86-64，Intel i7-12700H，固定同一性能核，LLVM 重定位槽 | 0.7568 | 0.7571 | +0.06% | −0.38% 至 +0.92% |

ARM64 的计时循环仍执行条件 poll 和间接调用。旧版用 `stp` 保存数组与接收者，返回后用 `ldp` 读回两者。新版将仅在调用期间保活的接收者登记在显式栈槽中，返回后只用 `ldr` 读回下一轮需要的数组。GC 能在调用期间更新两个槽。同一对象兼作实参和后继输入时，共用原有的搬迁结果。[LLVM 显式栈槽语义](https://releases.llvm.org/22.1.0/docs/Statepoints.html#recording-on-stack-regions)

Intel 上也试过同样的显式根槽。9 对进程中位数从 0.7555 增至 0.9759 ms，配对耗时增加 29.09%。在原布局上单独去掉接收者重读，五次短测的中位数从 0.7554 变为 0.7570 ms。x86-64 因此沿用 LLVM 的根槽。最终基准可执行文件与基线逐字节相同。

移动 GC 回归在真正的接口方法内连续收集两次，检查接收者持有的对象和两个仅在调用期间保活的实参。返回后，调用者从仍存活的数组读取结果，后续收集触发三个对象的释放。两台机器的 debug、release 均通过。完整 GC 套件在 macOS 通过全部 71 个适用用例（150 个变体、510 个进程），Linux GNU 通过全部 72 个适用用例（152 个变体、514 个进程）。为在 Linux 跑到运行阶段，深栈用例改用匿名 catch，文件 GC 探针将原子读取移出 C assert。两机通过 workspace Clippy、codegen 和 slib 单元测试，后两项在 macOS 合计 675 项、Linux 合计 692 项。[移动 GC 用例](../../tests/fixtures/gc-correctness/moving-references/program.scoop)

逐对计时、机器码片段和两机验证报告保存在仓库外的 `~/repos/scoop-work/call-duration-roots.QgME92/results/`。
