# HTTP 协议后端迁入 Scoop

本轮把 HTTP/1 解码和 HTTP/2 的帧、HPACK、流控及消息状态从 llhttp／nghttp2 迁入普通 Scoop Cone。现有 Http1Decoder、Http1Encoder、Http2Session 及异步连接的调用方式继续使用；backend 诊断名称改为 Scoop，HTTP/1 服务端也接受任意合法扩展方法。协议合同先更新于 [HTTP 规范](../specs/SCOOP-HTTP-SPEC.md)。

## 参考实现与实际取舍

| 参考 | 采用的经验 | 本轮落点 |
| --- | --- | --- |
| [Netty HttpObjectDecoder](https://netty.io/4.2/xref/io/netty/handler/codec/http/HttpObjectDecoder.html) | 增量状态区分起始行、字段、定长和 chunk；只扫描新输入，复用字节缓冲 | HTTP/1 在 native 输入上扫描，跨分段只保存未完成行，避免每字节分配和整块重扫 |
| [Rust h2 发送流](https://docs.rs/h2/latest/h2/struct.SendStream.html)、[流控实现](https://github.com/hyperium/h2/blob/master/src/proto/streams/flow_control.rs) | 应用待发送容量与线上窗口分开；窗口可以因 SETTINGS 缩小变负；消费信用合并更新 | 每流独立 DATA 容量、signed window 值和发送就绪队列，零窗口 finish 仍可前进 |
| [Go textproto Reader](https://go.dev/src/net/textproto/reader.go) | 完整字段才交付，保持重复字段；避免为普通短字段增加多层临时表示 | 字段从完成的 native 区间直接形成最终 Array 快照，不先转 String |
| [Go HPACK Decoder](https://pkg.go.dev/golang.org/x/net/http2/hpack#Decoder.SetEmitEnabled) | 首部列表超限仍保持压缩表同步，停止无用字段交付；表大小由协议值限制 | HPACK 独立于帧和 HTTP 消息，超限流继续必要解码，后续流不失步 |

参考的是状态、缓冲和流控组织，不复制 Netty／Rust／Go 的实现代码或对象模型。协议表来自 RFC 7541 的静态表与 Huffman 字母表；数据来源与再生成入口随表保存。

## 数据与生命周期

协议状态是串行拥有的普通 Scoop 对象。帧头、区间、流控和进度为 struct 值，不为每次步骤创建辅助对象。managed 引用只保存真正需要存活的消息、流和队列；unmanaged buffer 只保存字节，不把 managed reference 写入原生内存。

HTTP/1 未完成行、H2 未完成帧／HPACK、发送 HPACK 与 DATA 使用可增长且可复用的原生存储。容量变化沿现有 GC pressure 机制登记。显式 close 释放容量，release 作为遗漏 close 的后备；两者不重复释放。NativeByteBuffer 输入只在实际同步解析时借用，借用结束后才推进其 reader。数组指针遵守有作用域 pin，任何可移动对象地址都不缓存到会话。

公开 HttpField 和 Data 返回独立 Array。解码器在 native 输入的借用期内用 core 的 `copyBytesFromPointer` 一次复制完整区间，空区间直接返回空数组。调用方可以在 receive 返回后立即复用输入。动态表可以复用合法的不可变字段；未完成数据和发送队列不为中间片段重复创建 Array。发送已序列化帧保留一个稳定输出区间，短取出、reset 和关闭流不能截断线上帧。

每个 HTTP/2 流把第一个待发送首部保存在内联 Option 值槽，只有确有多个首部时才创建额外队列；DATA 存储在第一次写入时创建。公开首部的校验与大小写处理直接构造最终字段数组，不创建中间 class 和 ArrayList。这些选择来自普通请求和 32 流 benchmark 中实际出现的分配热点。

HPACK 静态名称按字节 hash 选择标准表的首个候选，并核验候选字节，避免每字段扫描 61 项和反复读取静态表 getter。动态表使用引用环，插入及淘汰不移动其余字段；动态查找仍按实际表内容比较。正常编码不复制整张表，只有可能触发发送限制的块才保存回滚状态。Huffman 解码复用 unmanaged scratch，完成字段后才产生最终快照。

动态表的槽保存 struct 字段引用与值 hash。常见的首次匹配先比较字节，变化值在首次失配后才计算 hash 以过滤后续候选；hash 相同仍比较完整字节。这样减少变化 path 的重复前缀扫描，并保留稳定字段的快路径。hash 只服务查找，不参与协议状态或来源判断。字段和方法的 RFC token 字符集合以内联的两个 ULong 字表示，避免逐字节函数调用及额外 heap 表。

SETTINGS ACK 是本地接收窗口变更的协议边界。ACK 前收到并消费的 DATA 可以尚未达到旧窗口的更新阈值；应用较小窗口时必须立即按新阈值归还这部分信用，不能等待下一次消费。普通小窗口上传和双向传输都使用这一条流控路径，协议测试及重复异步序列覆盖该时序。

真实服务对照另外发现，无 trailer 的正文结束不应增加空 HEADERS。已确认 EOF 时，把 END_STREAM 放入最后一帧 DATA；DATA 已经发完时用空 DATA 结束，零窗口也可以前进。有 trailer 才经过 HPACK 并发送 trailing HEADERS。接收端继续在 End 前交付空 Trailers，输出种类按实际 DATA 归因；已序列化后缀仍独立存活。这减少无用帧、字段处理与传输调用，协议、零窗口及短输出测试覆盖这条路径。

## HTTP/3 与 QUIC 的下一阶段

本轮留下的是职责边界和可复用数据，不增加尚无实现的 API。下阶段需要独立设计并实现：

1. QUIC 数据报与包保护、TLS 1.3 握手、包号空间、ACK、丢包恢复、拥塞控制、路径和连接 ID；传输输入是 UDP 数据报，不通过 AsyncByteStream 仿造。
2. QUIC 双向／单向流和连接信用、取消及异步等待；HTTP/3 复用流能力，H2 的连接窗口和 HEADERS／CONTINUATION 不带入。
3. HTTP/3 控制流、SETTINGS、请求流帧与 GOAWAY；共享字段／消息／正文语义，扩展版本和目标类型时同步消费者。
4. 独立 QPACK 编解码、encoder／decoder stream、blocked stream 和 insert count；只复用标准 Huffman 数据与字节存储，HPACK 动态表和块顺序不能充当 QPACK。
5. 独立成熟 QUIC／HTTP/3 对端、丢包／重排／流取消组合以及协议和实际网络 benchmark。

HTTP/1、HTTP/2 的测试和 benchmark 完成本轮验收；HTTP/3／QUIC 不纳入本轮已实现能力，也不作为延迟当前交付的额外门槛。

## 性能验证

[协议 benchmark](../../benchmark/http/codecs.scoop) 在同一公开 API 下测 H1 普通／逐字节／chunked／64 KiB body 和 H2 稳定／变化 HPACK、逐字节、16 KiB body、32 并发流。旧协议源码固定在迁移起点，迁移初版在首次调优前保存；三个版本均以相同 benchmark 源码、修复后的编译器和相同 core／runtime 构建。每次检查头、DATA 大小、结束次数和 checksum，默认 GC 开启。

网络测量复用 [HTTP benchmark](../../benchmark/http/README.md) 的真实服务与响应核验。正式计时串行执行，与编译、功能测试和 profiler 分开。报告区分协议层和完整网络结果，给出独立进程中位数及范围、CPU、RSS、延迟与全部失败；优化决策从当前采样热点出发，完成后重测。结果记录于[性能报告](REPORT.md)。
