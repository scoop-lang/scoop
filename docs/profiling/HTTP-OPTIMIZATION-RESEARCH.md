# 从 HTTP 请求热点看基础优化

研究对象是正文快照修复后的普通 Release/full 和同版热库 PGO。验收优先看服务端 CPU/成功请求、平均延迟、P75 和 P80。CPU 栈、系统调用次数和分配量用来定位工作发生在哪里，优化收益由关闭观测工具后的同负载对照决定。[修复与同负载结果](HTTP-ATTRIBUTION.md)

## macOS 运行态热点

Apple M3 Ultra，HTTP/1.1，4 个 worker、64 条长连接、28,500 请求/s。分别给两个构建的 `/small` 和 1 KiB `POST /echo` 施加 26 秒负载，用 Time Profiler 采其中 6 秒。仅统计目标进程状态为 Running 且有用户态调用栈的样本，每样本 1 ms，四条 trace 合计 27,291 个样本。按链接产物符号和 Scoop 正文映射还原函数名。系统调用入口是用户栈顶可见的位置，内核内部的 TCP、锁和调度工作无法据此细分。[Apple Time Profiler](https://developer.apple.com/videos/play/wwdc2025/308/)

| 指标 | 普通 `/small` | 热库 `/small` | 普通 `/echo` | 热库 `/echo` |
| --- | ---: | ---: | ---: | ---: |
| 有调用栈的运行态样本 | 6,301 | 4,189 | 5,028 | 11,773 |
| 系统调用入口，自身 | 53.94% | 53.47% | 48.15% | 50.30% |
| 其中 `recv` 与 `send` 入口，自身 | 26.15% | 27.96% | 29.24% | 34.24% |
| `write` 入口，自身，主要来自唤醒通知 | 3.38% | 3.01% | 3.26% | 3.37% |
| `receiveLine`，含子调用 | 3.32% | 3.75% | 3.60% | 3.68% |
| `aggregateRequestBody`，含子调用 | — | — | 6.34% | 6.23% |
| `fesetenv`，自身 | 1.35% | 0.98% | 1.37% | 1.40% |
| 同场负载的分配字节/成功请求 | 6,066 | 6,002 | 12,484 | 12,408 |

两组运行态栈的主要部分都经过收发与唤醒。调用树的包含时间会与子调用重叠，各行不能相加。回显比发出同尺寸静态响应多分配约 6.3 KiB/请求。正文字节、解码事件、聚合缓冲和协程帧各自占多少，需要分配点观测才能拆开。

### 一次请求里有几次读取

单独给服务端的 libc 调用加计数，按线程所在 dispatch 队列区分读取位置。每组 3 个新进程、每次 4 秒，以下均为每成功请求的中位数。四组的 `send` 都约为 1 次。每次 1 字节的通知写入和读出各约 1.02–1.10 次，`poll` 为 0.29 次。带计数器的运行仅用于观察调用次数。

| 构建与路由 | 总 `recv` | 返回 `EAGAIN` | owner 上的 `EAGAIN` | dispatch 上的 `EAGAIN` |
| --- | ---: | ---: | ---: | ---: |
| 普通 `/small` | 2.996 | 1.995 | 0.998 | 0.997 |
| 热库 `/small` | 2.997 | 1.996 | 0.999 | 0.997 |
| 普通 `/echo` | 2.993 | 1.993 | 0.997 | 0.996 |
| 热库 `/echo` | 2.996 | 1.995 | 0.998 | 0.997 |

owner 在 `scoop_io_tcp_flush` 尝试非阻塞读。返回 would-block 后，它向 dispatch 提交读请求。队列的 `transfer_start` 又立即调用 `transfer_ready` 尝试读取，第二次遇到 would-block 才启用已有的读就绪源。事件到达时 `tcp_source_ready` 再读。这个顺序解释了为什么额外的一次失败读取集中出现在 dispatch 队列，也说明为什么给 HTTP 业务函数追加内联无法消除它。[批量提交](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/common/tcp_batch.c) · [Darwin 读取与就绪处理](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/socket_io.c) · [Apple 对描述符事件的说明](https://developer.apple.com/library/archive/documentation/General/Conceptual/ConcurrencyProgrammingGuide/GCDWorkQueues/GCDWorkQueues.html)

### 直接登记读就绪的单因素实验

从同一普通 Release/full 构建出实验版。owner 首次读空后，dispatch 直接启用已有读就绪源。写入、取消、错误和就绪回调沿用原有路径。40 项 TCP 测试通过，包括双向传输、输入 EOF、取消和关闭。另在 owner 的首次读已返回 would-block、请求尚未交给 dispatch 时暂停该线程，客户端此时送出完整的 1 KiB 回显请求。普通和实验版在 1/4 worker、客户端继续写或半关闭写端共八种组合下均收到 200 和逐字节相同的正文。独立计数中，实验版 `/small` 和 `/echo` 的每请求读取分别降到 2.000 和 1.999 次，dispatch 上的读空均降到零，两条路由仍各发送一次。

关掉计数器，在相同的 4-worker HTTP/1.1 负载下将普通版、该普通二进制的第二个标签和实验版交错七轮。下表每格依次为三个标签的中位数。所有延迟均为 µs，CPU 为 µs/请求。

| 路由 | 服务端 CPU | 平均延迟 | P75 | P80 |
| --- | ---: | ---: | ---: | ---: |
| `/small` | 43.47 / 44.04 / 42.77 | 700 / 684 / 690 | 776 / 767 / 777 | 807 / 800 / 811 |
| `/echo` | 48.16 / 48.46 / 43.01 | 684 / 681 / 686 | 773 / 769 / 771 | 810 / 806 / 808 |

按同轮配对，`/echo` 的 CPU 七轮中六轮下降，中位数 −2.58 µs/请求（−5.26%），范围 −5.55 至 +2.14。同一普通二进制的两标签差值为 +0.43，范围 −3.52 至 +4.12。实验版的 `/echo` 系统 CPU 中位数从 25.84 降至 21.97 µs/请求，用户 CPU 从 22.24 变为 21.04。每组分别取中位数，因此不能用表中两组中位数的差代替配对差。`/echo` 平均延迟的配对中位数为 −2.95 µs，P80 为 +0.63 µs，均落在双标签的重复波动内。

随后完成另一批独立进程，调换两个二进制在随机顺序中的位置。HTTP/1.1 再测七轮并加入单 worker，HTTP/2 用原固定速率 3,600 请求/s 测三轮。下表给出实验版相对普通版的**同轮差值中位数**。括号是 CPU 下降的轮数；平均延迟和 P80 的差值单位为 µs。

| 协议 | Worker | 路由 | CPU，µs/请求 | 平均延迟变化 | P80 变化 |
| --- | ---: | --- | ---: | ---: | ---: |
| HTTP/1.1 | 1 | `/small` | -1.70（6/7） | -11.22 | -22.08 |
| HTTP/1.1 | 1 | `/echo` | -0.46（5/7） | +3.01 | +2.12 |
| HTTP/1.1 | 4 | `/small` | -0.85（5/7） | +25.03 | +21.75 |
| HTTP/1.1 | 4 | `/echo` | -0.84（6/7） | -0.15 | +8.46 |
| HTTP/2 | 1 | `/small` | -1.40（3/3） | -2.79 | -10.42 |
| HTTP/2 | 1 | `/echo` | -0.15（2/3） | +2.20 | +8.38 |
| HTTP/2 | 4 | `/small` | -26.17（3/3） | -64.38 | -94.29 |
| HTTP/2 | 4 | `/echo` | +1.42（1/3） | +15.50 | +24.13 |

两批 HTTP/1.1 四 worker 回显中，CPU 均有六轮下降，但第二批的配对中位数缩小至 −1.74%。两批的 P80 配对中位数分别为 +0.63 和 +8.46 µs。直接登记就绪确定消除了一次失败读取，常态延迟的收益尚未成立。该改动保留为隔离实验。部署策略还需考察更多同时可读连接、突发流量和多机客户端下的表现。

## Linux 用户态交叉采样

在 i7-12700H 的 P 核（CPU 0–11）上，以原 HTTP/1.1 固定速率 29,650 请求/s 对普通版和热库版各采 `/small`、`/echo`。每次用 `perf record -F 199 -e cycles:u --call-graph fp -p PID` 采 8 秒，只记录目标服务端的用户态周期。各函数按采样的 period 加权，四次共 9,088 个样本。内核工作另看无采样测量的服务端系统 CPU。这个口径与 macOS 运行态样本上的系统调用入口占比不同。

| 指标 | 普通 `/small` | 热库 `/small` | 普通 `/echo` | 热库 `/echo` |
| --- | ---: | ---: | ---: | ---: |
| 样本数 | 2,171 | 2,368 | 1,913 | 2,636 |
| `fesetenv` 自身，用户态周期 | 2.80% | 2.15% | 1.64% | 2.13% |
| `scoop_gc_mark_run_task` 自身，用户态周期 | 1.36% | 1.25% | 2.08% | 1.71% |
| 分配字节/成功请求 | 6,015 | 5,965 | 12,454 | 12,399 |

关闭 perf 后的三轮 HTTP/1.1 中，普通和热库 `/small` 的用户 CPU 分别为 29.17 和 28.18 µs/请求，系统 CPU 为 10.29 和 10.63。`/echo` 的用户 CPU 为 31.89 和 30.88，系统 CPU 为 9.62 和 11.64。Linux 上回显同样比静态响应多分配约 6.3 KiB/请求，浮点环境恢复也出现在四组 CPU 栈中。Darwin 的重复读取来自 dispatch 后端，Linux 使用自己的 io_uring 路径。[Linux 事件循环](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/linux/loop.c)

## 候选优化与实验顺序

| 顺序 | 针对的现有工作 | 可检验的改动 | 决定是否保留的证据 |
| ---: | --- | --- | --- |
| 1 | owner 与 dispatch 各做一次失败读 | owner 读空后，dispatch 直接启用已有读就绪源，保留 owner 首次快读和事件到达后的读 | 每请求少一次失败读。再看同负载 CPU、平均值、P80 与同一二进制双标签波动。覆盖数据在注册前抵达、分片、EOF、取消与关闭。 |
| 2 | 请求路径上的管道唤醒 | 区分本 worker 提交、跨 worker 提交、I/O 完成，以及通知后实际取到的工作。如果运行中的 worker 收到可省的自唤醒，先只改这条路径 | 每请求实际通知写入与上下文切换下降，CPU 和常态延迟可重复改善。1/4 worker、跨线程提交和停机都能唤醒等待者。 |
| 3 | 回显正文聚合的分配和搬运 | 对已独占、已完整到达的单个 Data 块，研究直接交付快照的路径。先对事件、数组、缓冲、协程帧分别统计分配字节和次数，再决定是否延后物化帧 | 在 1 KiB 原负载量出每请求少分配多少字节、少复制几次，并核对 CPU、平均值和 P80。分片、chunked、trailer、限长及取消仍通过原行为测试。 |
| 4 | HTTP/1 行解析重复遍历普通 ASCII 字节 | 测试按块寻找特殊字节并复用已确定的字段边界。分片末尾、异常字节、预算边界继续走精确的逐字节处理 | 分开测短头、长头和跨输入块的头，记录字节/秒与指令/头。错误位置、已消费字节和限长与现版一致，再看完整服务端。 |
| 5 | 原生连续字节构造仍可生成标量循环 | 先在已有调用方用 core 的批量字节复制。只有确认多处相同代码形状时，研究把纯粹的连续指针读取降到同一原语 | 普通 Release 最终机器码出现批量复制。覆盖 0、1、1 KiB、大块和带副作用的初始化器，验证求值次数、借用期、数组独立性和实际暂停边界。 |

**调度。** 调度器已有本地队列、批量窃取和每轮最多 32 次原地恢复。worker 把“正在观察队列”和“已停驻”存成同一状态，本地提交成功也会从首选 worker 开始查找可通知者。热库 `/echo` 的 397 个 `write` 顶栈中，132 个经过 `CoroutineWorkers.notifyOne`，221 个经过 `scoop_io_complete`。这给出了分开计数的两个具体入口。调用栈本身看不出被唤醒者是否与发送者相同。Tokio 对本地交接、正在找工作的 worker 与睡眠者的区分可作为实验参照。[Scoop 通知选择](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.concurrent/src/coroutine_workers.scoop) · [worker 状态](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.concurrent/src/coroutine_worker.scoop) · [Tokio 调度器](https://tokio.rs/blog/2019-10-scheduler)

**正文和协程。** `aggregateRequestBody` 已知内容长度时会预留容量，依然要从 source 读入 `NativeByteBuffer`、确认结束，再用 `readBytes` 创建返回数组。调用树约占回显样本的 6%，其中包含读取和挂起恢复。单块交付必须已经确认正文结束并处理 trailer，持有的数据要能独立于下一次网络读取。若分配点采样确认帧是大头，再考虑在能证明生命周期的分支仅在实际挂起时物化。Scoop 已有尾挂起委托和局部对象的部分逃逸优化。LLVM 的协程分配消除给出了生命周期方面的参照，Scoop 自己降低协程，需要在自己的 IR 上验证条件。[正文聚合](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/body/aggregate.scoop) · [尾挂起](../../compiler/mir-lower/src/coroutine/tail.rs) · [条件分配下沉](../../compiler/mir-lower/src/optimization/allocation/partial.rs) · [LLVM 协程分配消除](https://llvm.org/docs/Coroutines.html#coroelide)

**解析和基础代码生成。** `receiveLine` 已经整段追加数据，扫描时仍逐字节检查 CR、LF、NUL、冒号及分阶段限长，`parseField` 还会重新定位冒号并验证名字和值。可借鉴 httparse 的 NEON 字节分类，先选合法长字段中的普通区段，再检查真实请求中的短头是否也获益。连续字节复制则已有验证过的原语。文件系统原生字符串和加密结果同样用数组初始化器逐字节读取指针，是验证通用优化是否值得的两个独立消费者。仅在输入连续稳定、目的区间新建、无其他可观测副作用时才适用。[Scoop HTTP/1 输入](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/src/backend/http1_input.scoop) · [httparse 的 ARM64 扫描](https://github.com/seanmonstar/httparse/blob/master/src/simd/neon.rs) · [原生字符串](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/src/fs/native_strings.scoop) · [加密结果](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.crypto/src/native/results.scoop) · [LLVM 22.1.8 循环惯用法识别](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Scalar/LoopIdiomRecognize.cpp)

**较低优先级的 FFI 成本。** `fesetenv` 自身约占 1%–1.4%。离开 NativeSafe 后，AArch64 路径恢复浮点环境。可先测连续短调用是否能在已有的 NativeSafe 批处理中合并转换。涉及阻塞、回调或锁的调用需要原有 GC 协作。任何浮点快路都要验证舍入、异常状态、FTZ 和回调返回后的宿主环境。当前数据支持先做前面几项。[native 转换](../../runtime/src/thread/transitions.c) · [AArch64 浮点环境](../../runtime/src/platform/arch/aarch64_float_environment.c) · [.NET 对短 FFI 调用的适用条件](https://learn.microsoft.com/en-us/dotnet/api/system.runtime.interopservices.suppressgctransitionattribute)

若只安排编译器工作，连续字节复制的证据最直接。原 HTTP 写法在普通版与热库版中都保留了逐字节机器码，显式改用 core 原语后，相同 1 KiB 解码每次 CPU 从 1.008 降至 0.598 µs。旧热库最终 Arm64 的循环回边直接跳到一次 acquire load（`ldar`）和条件 safepoint 检查，随后每轮只做一次 `ldrb`、一次 `strb`。即使慢路一次也没有触发，循环仍逐字节轮询，LLVM 需要保留这条 acquire load 和潜在调用。MIR lowering 已专门识别零初始化，普通生成器则展开为逐元素调用与存储。可在能证明连续且无副作用的初始化器上更早识别字节复制，复用已有批量原语的 GC 合同，在文件系统和加密两个调用方分别核对机器码。协程帧下沉应排在取得分配点数据之后。这样能分别验收默认 Release 的代码生成质量与真实服务器的收益。[数组生成器 lowering](../../compiler/mir-lower/src/body/arrays.rs) · [正文复制实测](HTTP-ATTRIBUTION.md#正文快照的针对性优化) · [现有分配观测的范围](../program-performance/INVESTIGATION.md)
