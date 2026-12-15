# HTTP 每请求分配与 GC 标记线程

本次以 release HTTP/1.1 回环服务为基准。HTTP 请求头和响应头各显式预留 **128 B**。普通字节构建器在第一次非空写入时至少申请 **64 B**。GC 自动并行度取初始化线程可用的物理核数，上限为 8。四组对照、双机分配数据及回归范围见[验证结果](REQUEST-ALLOCATION-RESULTS.md)。

## 原始剖面与验收口径

nuc12 的原报告位于 `~/repos/scoop/benchmark/http/results/2026-12-07-linux/REPORT.md`。i7-12700H 上，release `9e52a6094` 的服务绑逻辑 CPU 0–7，客户端绑 12–19。下表的分配量来自单 HTTP worker、64 连接的独立 GC 进程，暂停和吞吐来自四 worker、64 连接的独立测量。[服务程序与响应核验](../../benchmark/http/README.md)

| 路径 | 托管 B／请求 | 四 worker STW／测量时长 | 四 worker 请求／秒 |
| --- | ---: | ---: | ---: |
| `/small`，缓存 1 KiB | 7,817 | 18.9% | 228,070 |
| `/large`，缓存 64 KiB | 8,085 | 14.4% | 117,480 |
| `/plaintext`，逐请求生成 13 B | 12,497 | 19.5% | 185,919 |
| `/json`，逐请求编码 45 B | 15,058 | 19.7% | 170,980 |
| `/echo`，聚合并返回 1 KiB | 20,948 | 20.0% | 122,508 |

缓存正文增大 64 倍仅增加 268 B／请求。在单 worker 文本和回显剖面中，含子调用的 `Http1Encoder.beginResponse` 与 `HttpRequestBody.bytes` 分别占 CPU 的 13.1% 与 22%。缓存路径的分配慢路径样本也显示了协程驱动和期限换算。由此设定单 worker 首轮托管分配目标，小缓存、文本、JSON、回显依次为 5,500、8,500、10,000、12,000 B／请求。核数选择用并行大图另外检验。

## 字节构建与 HTTP/1 头

`ByteArrayBuilder(initialCapacity = n)` 一次预留正容量，初始长度为零。默认空构建器首次写入取 `max(64, required)`，后续按需翻倍，`clear()` 保留容量。扩容只搬迁已写前缀，追加不可变字节数组直接复制连续区间。其他 `List<Byte>` 先取得完整快照，读取异常时保留原内容。导出数组独立，长度等于已写字节数。[标准库规范](../specs/SCOOP-STDLIB-SPEC.md#51-字节构建与读取) · [构建器](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/src/bytes/byte_builder.scoop)

core 提供字节数组的受检区间复制、可写数组的重叠移动及不可变前缀快照。范围用 `count <= size - offset` 检查。LLVM 仅在可重叠的路径发出 `memmove`。生成快照时先分配目标，再从有效 GC 引用取得源地址。native 来源通过受限的 `@Unsafe copyBytesFromPointer` 复制，`NativeByteBuffer` 在持有自身状态期间完成复制，成功后才推进读游标。[字节操作](../../sysroot/src/scoop.core/src/byte_ranges.scoop) · [代码生成](../../compiler/codegen/src/function/instruction/byte_copy.rs) · [native 缓冲](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/src/memory/native_byte_buffer.scoop)

128 B 覆盖基准中完整的 115 B 文本响应头。过去分段写入的后备容量依次为 13、26、52、104、208 B。64 B 通用起步仍需增长一次，调用点预留 128 B 只需一块后备数组。nuc12 首轮 builder 消费程序各执行 50,000 次、三组独立进程并扣除启动量，旧版／64 B 默认／128 B 预留分别为 1,288／440／328 B 每次构建。逐字节写 5 B 从 120 升至 176 B，写 40 B 从 336 降至 208 B。通用和协议调用点因此使用不同初值。

`Http1Encoder.beginRequest` 和 `beginResponse` 共用 128 B 常量，响应缓存命中在创建构建器之前返回。字段名、CRLF、协议字节和空分帧序列共享不可变数据。编码器在一趟字段遍历中输出原序字段并记录定界事实，直接写十进制状态码和长度。校验成功后才发布缓存和消息状态。缓存按头对象、请求方法及分帧方式匹配，HEAD、短写进度、Connection 关闭和 trailer 使用各自的协议规则。127、128、129、1,024 B 的请求与响应头均有逐字节回归。[HTTP/1 编码器](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/src/http1_encoder.scoop) · [字段写出](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/src/http1_output.scoop) · [头部边界测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/tests/http1_head_capacity.scoop)

## 正文、路由与请求状态

- **正文聚合**在同一次加锁选择中取得单消费者流与可信的长度提示，发生实际解码时按未知长度处理。小正文预留声明长度加 1 B，其他情况从聚合上限与 8 KiB 的较小值加 1 B 起步。连续短读直接追加到请求私有 native 缓冲，读满后用非零读取确认 EOF，额外的一个字节触发 413。长正文按实际输入增长，满缓冲先探测下一字节，正常 EOF 后只生成一次独立托管快照。连接、流、解压与 trailer 的错误仍由选定的 source 传递。[聚合](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/body/aggregate.scoop) · [视图选择](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/body/state.scoop)
- **请求字段与正文状态**按首次使用创建。一次请求内复用锁、字段视图和 Expect 解析结果。分派及首次读共享校验，100 Continue 仍只发送一次。请求结束时同步退役正文，即使应用稍后才第一次读，也会看到关闭状态。响应草稿先引用不可变字段数组，第一次编辑才复制。普通长度字段一次形成最终有序数组。[请求字段](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/request_fields.scoop) · [正文所有权](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/request_body.scoop) · [响应准备](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/response_plan.scoop)
- **路由**在配置完成时为每个确定的字面路径保存解析结果及对应 trie 节点，表的大小由已注册路由数决定。精确匹配时复用不可变路径，带 query、动态段及不同编码写法按原始输入解析。无转义的段直接使用 UTF-8 字节，捕获列表只在进入参数或尾段分支时建立。原始路径、编码斜线、表单加号、方法选择和组 fallback 均有覆盖。[路由](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/route_trie.scoop) · [路径](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/path.scoop) · [路由测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/tests/literal_targets.scoop)
- **期限与协程**在管线入口保存单调时钟值，首次需要总期限时才创建请求闹钟。HTTP/1 的头部与读写空闲期限均按绝对截止时刻判断，实际安排通知或报告超时才计算时长。每请求独立的 Job、父子取消、上下文绑定及连接公平让出继续生效。Job 的监听状态按需建立，单个监听保存在一个槽中，多个监听仍按序在解锁后执行。端点与缓存正文发送合并了纯转发的私有挂起调用。[期限](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/request_deadline.scoop) · [空闲时钟](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.asyncio/src/http1_idle.scoop) · [监听](../../sysroot/src/scoop.core/src/coroutine_listeners.scoop) · [逐层基准](../../tests/benchmarks/http-layers/README.md)

## GC 标记线程

未设置 `SCOOP_GC_WORKERS` 时，标记线程池初始化一次，默认取可用物理核数与 8 的较小值，至少为 1，数目包含执行收集的协调线程。候选扫描容量小于 4 MiB 时继续串行。显式设置 1–16 优先于拓扑探测，并覆盖小集合的自动选择。线程创建失败沿用回收已创建线程、降为串行的处理。[运行时规范 §3.9](../specs/SCOOP-RUNTIME-SPEC.md#39-分代收集) · [标记线程池](../../runtime/src/gc/mark_pool.c)

| 平台 | 可用核的计算 |
| --- | --- |
| Linux | 动态取得初始化线程的 affinity，按 `core_cpus_list` 或 `thread_siblings_list` 在允许集合内去重，可处理稀疏、高编号 CPU。拓扑缺失或无效时取允许的逻辑 CPU 数，affinity 读取失败取在线数。 |
| Darwin | 查询 `hw.physicalcpu`，失败取在线 CPU 数。本机 M4 Pro 的 14 个物理核触及默认上限 8。 |
| Windows | 在每个 processor group 内将核记录与可用 affinity 求交，再应用线程或进程的 CPU Sets 和独占分配。软选择与硬 affinity 冲突时采用硬 affinity，查询失败时取已知可用的逻辑 CPU 数。[Windows 分组](https://learn.microsoft.com/en-us/windows/win32/procthread/processor-groups) · [CPU Sets](https://learn.microsoft.com/en-us/windows/win32/procthread/cpu-sets) |

nuc12 的 0–7 对应四个 SMT 物理核。自动模式在这组 CPU 的足量并行工作上从 8 个标记线程降至 4 个。显式设置 4 与自动选择 4 的小收集行为不同，三种大图和四组 HTTP 对照分别覆盖物理核计数与实际服务负载。[Linux 拓扑](../../runtime/src/platform/os/linux_cpu_topology.h) · [亲和掩码与存活图测试](../../runtime/tests/gc_cpu_affinity_test.c) · [验证结果](REQUEST-ALLOCATION-RESULTS.md)
