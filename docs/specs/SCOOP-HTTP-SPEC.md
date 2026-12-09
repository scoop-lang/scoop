# Scoop HTTP 库规范

应用层路由、请求 Context、middleware 与结果执行属于独立的 [HTTP server 库](SCOOP-HTTP-SERVER-SPEC.md)，不进入本协议引擎。

iOS 设备和模拟器各自提供协议、异步流适配、客户端和服务端的预编译 Cone。前台客户端和监听服务跟随应用的 EventLoop 生命周期。

本规范使用[库 API 风格](SCOOP-API-STYLE.md)、[异步 I/O](SCOOP-ASYNCIO-SPEC.md)和 [TLS](SCOOP-TLS-SPEC.md)的既有合同，不改变语言语义、runtime ABI 或编译阶段职责。

## 1. 分层与后端

`scoop:scoop.http:0.1.0` 提供字节消息、HTTP/1 增量编解码、HTTP/2 内存会话和协商数据处理，依赖 core、std、platform、url、idna、charset、crypto。`scoop:scoop.http.asyncio:0.1.0` 在普通 AsyncByteStream／AsyncCloseable 上协调传输、body 与连接生命周期。协议库不依赖异步平台后端、TLS 或 socket；异步协议适配不负责 TCP 建连、TLS 握手或证书校验。

HTTP/1 状态机、HTTP/2 帧、HPACK、消息规则、流状态、SETTINGS 和流控全部使用普通 Scoop 实现。生产 Cone 不编译 llhttp，不链接 nghttp2；互操作测试显式使用 nghttp2 作为独立对端。公共接收、事件、短输出、关闭及 EOF 合同由本规范定义，不绑定上游版本或回调顺序。

解析未完成的行、HPACK 输入／输出暂存、待发送 DATA 和帧序列化使用串行拥有的 unmanaged byte storage；其内容不含 managed reference。帧头、字节区间、窗口和输入／输出进度采用值记录。公开消息的 Array 快照只在完成相应数据时构造；已经交付的快照不引用可复用的暂存区。native buffer 的地址可以在其有效借用中用于 Scoop 解析，managed 数组内部地址只在语言规范 §13.11 的借用作用域内使用，不能跨分配或挂起缓存。原生容量沿既有 gcAdjustPressure 登记并在关闭或 release 时归还。

各目标使用同一套 Scoop 协议代码和自己的 platform 内存实现；HTTP/1、HTTP/2 内存 API 不依赖 HAP 网络权限。实际 socket、TLS 和 HTTP transport 仍按所属平台验收，不从内存协议可用推导联网已通过。

协议引擎不增加连接池、自动重试、路由、Cookie jar、响应缓存或下载目的地选择。普通消息接口不提供 server push：客户端声明 ENABLE_PUSH=0，收到 PUSH_PROMISE 为连接 PROTOCOL_ERROR；未知扩展帧按 HTTP/2 规则跳过，不增加通用扩展插件。

HTTP/3／QUIC 为下一阶段：HTTP/1、HTTP/2 的字节流驱动保持独立，HPACK 不充当 QPACK。共享字段、消息语义与正文事件不持有 H2 帧或传输对象。后续 QUIC 使用自己的数据报、TLS 1.3、包号／恢复、连接与流信用；HTTP/3 通过 QUIC stream 和独立的 QPACK 控制流接入。当前不加入不可执行的 Http3 枚举值、虚构工厂或占位传输接口。具体边界与参考实现见[迁移设计](../http-backend/DESIGN.md)。

## 2. 消息、字段与错误

HttpField 的构造参数为 `List<Byte>`，名称和值各取得不随源列表后续修改而变化的 `Array<Byte>` 快照，另有 neverIndex。消息和字段构造可直接保留已经不可变的 Array；其他 List 仍复制为 Array，不能保留可变源列表。字段集合保留顺序和重复项；ASCII 大小写无关查询返回每一项，不合并 Set-Cookie 等同名值。字段值允许后端实际接受的非 ASCII／非 UTF-8 字节。文本转换由调用者通过已有编码 API 显式执行。

方法保留 token 字节。HTTP/1 request-target 保留原有字节；HTTP/2 的 scheme、authority、path 与 CONNECT authority 单独表达。响应有版本、状态码和字段；HTTP/1 保留实际 reason phrase，HTTP/2 没有该数据，不生成默认文本。正常接收的请求／响应头必须具备该消息所需信息，不能把未完成的字段块当作消息交付。

公开 HttpRequestHead 使用 HttpRequestTarget 的 Http1(raw)、Http2(scheme, authority, path)、Connect(authority) 形状；各字节值为 Array 快照。HttpResponseHead 的 reason 是可选字节快照。HttpHeaderLimits 按字段名称和值的合计字节数、单项字节数、字段数量限制接收；Http1Limits 另限制起始行各组成数据的合计字节数，不把分隔符或 OWS 计为字段数据。

body 交付解开 chunked／DATA 定界后的内容字节；不按 Content-Type、Content-Encoding、字符集或百分号编码解释。trailer 独立于初始字段，能够区分未完成、已完成且为空、收到非空字段。信息响应、最终响应、body 结束和协议切换分别可观察。

这些快照表示协议交付的数据，不保证是原始报文镜像。HTTP/1 跳过字段值的起始 OWS，显式 legacy 选项可展开旧式折行；HTTP/2 按本节规则过滤字段，HPACK 表示不保留。需要原始报文的应用在原有传输上记录字节，HTTP 不增加另一套记录机制。

HttpException 保存操作、协议、作用域、stream ID、后端码及已复制的说明。HTTP/1 的消息／定界错误属于连接；HTTP/2 区分操作参数、单流错误与连接错误，RST_STREAM、GOAWAY 和后端忽略的普通字段以实际事件交付。底层 I/O 异常保留原类型。协议异常直接在 Scoop 边界抛出，不穿越 C ABI 展开。backend 标识为 Scoop HTTP/1 或 Scoop HTTP/2；负数 code 为本地操作／解码错误，线上 RST_STREAM／GOAWAY 使用标准 HTTP/2 UInt 错误码。

HttpException 的 isUnexpectedEof 明确表示该错误是否来自后端确认的输入截断；构造参数缺省为 false。HTTP/1 的未完成起始行、字段、定长／chunked body 与 HTTP/2 的仍需输入状态明确标记截断，并保存错误码、说明与作用域。已正常完成的 EOF 不产生此错误，其他语法或协议错误不因随后调用 endInput 而变成截断。使用者据此区分断开的输入和其他协议失败，无须解析错误文本或在高层库绑定后端常量；是否重试仍由使用者的协议与调用策略决定。

## 3. HTTP/1 接收

Http1Decoder 的 client／server 工厂固定接收角色、选项和局部字段限制；对象实现 Closeable，调用者串行使用。receive 消费 NativeByteBuffer 中的实际前缀，nextEvent 取走已完成事件，endInput 明确交付 EOF。关闭后不能继续推进，关闭本身不执行 I/O。

Request／Response、Data、Trailers、End 和 Switch 按解析顺序排队。End 的 Boolean 表示协议允许 keep-alive；没有 trailer 也交付空 Trailers。事件由完整 managed 值保存，后续 receive、endInput、resumeHttp1 和 close 不改变已经返回的消息；关闭清除尚未交付的事件并释放原生暂存。字段保留顺序、重复项、非 ASCII 值和原方法大小写，字段值跳过起始 SP／HTAB，不能截断合法二进制值。

receiveWithProgress 返回 Http1ReceiveResult(count, startedMessages)。本次遇到新消息的第一个实际起始行字节时计数；信息响应与最终响应分别计数，部分起始行也开始消息。零输入返回两个零，普通 receive 与该入口可交替，先前消费的开始不重报。进度来自唯一状态机，不另行扫描起始行。

client 在发送每个请求时按顺序登记合法方法 token。信息响应不移除上下文，最终响应结束后才移除；没有对应请求的响应是操作状态错误。HEAD 响应没有 body；CONNECT 只有 2xx 按成功隧道处理，100／103 等仍等待同一请求的最终响应，407 等拒绝响应按普通定界读取 body。成功 CONNECT 与 101 交付 Switch，停止于该消息边界并保留同次输入的全部后缀。

服务端收到 Upgrade／CONNECT 请求时，在请求 body 完成后交付 Switch；接受或拒绝由服务端响应决定。拒绝后调用 resumeHttp1 从原后缀恢复；接受后移交后缀，不再恢复旧解析器。

接受 HTTP/1.0／1.1 和任意合法方法 token。起始行、字段、chunk 可任意分段；CRLF、消息定界及语法只在唯一的增量状态机校验。默认拒绝非法 token、起始行控制字节、冒号前空白、字段中的 NUL／控制字节、重复或溢出的 Content-Length、TE／CL 冲突、非最终 chunked 请求和无效 chunk 定界。HTTP/1.1 默认持久连接，HTTP/1.0 仅显式 keep-alive 才允许复用，Connection: close 和 EOF 定界要求关闭。仅 EOF 定界 body 在正常 EOF 完成；定长／chunked 截断报 unexpected EOF。

Http1ReceiveOptions 在创建时固定，默认全部关闭：legacyHeaderValues 允许旧式折行和旧字段控制值但始终拒绝 NUL／CR／LF 注入；lenientChunkedLength 允许 TE／CL 共存并以 TE 为准，也允许非 chunked 请求使用 EOF 定界；lenientTransferEncoding 允许 chunked 后还有编码并按 EOF 原样交付 body。lenientTextVersion 放宽数字版本的语法诊断，但执行版本仍限 1.0／1.1，其他文本版本报告 -4，HTTP/2 前言须交给 H2。

optionalLfAfterCr 允许行的 CR 不带 LF，optionalCrBeforeLf 允许 LF 不带 CR；两个选项独立。optionalCrLfAfterChunk 只允许省略 chunk 内容之后的 CRLF，spacesAfterChunkSize 只允许 chunk size 后的 SP。chunk 扩展按 token／quoted-string 语法读取，不放宽正文长度。afterClose 的 Reject、Discard、ParseNextMessage 分别拒绝、丢弃或继续解析关闭声明后的输入；继续解析不保证传输可复用。

HttpHeaderLimits 按字段名称与值数据累计，不计冒号、分隔符或起始 OWS；折行中的实际值字节仍计入。初始字段与 trailer 分别计数。maxStartLineBytes 按方法／目标／协议／版本或协议／版本／reason 的数据字节累计，不计分隔空格。限制跨分段生效，超限报告 -3；不扩展为通用资源预算。

## 4. HTTP/1 发送

同一消息的起始行和字段共用头部缓冲。编码器可以复用不可变的分隔字节、空分帧与已成功编码的头快照。每次开始、接受正文及结束仍按当前消息校验和推进，拒绝的头或 trailer 不发布半条消息。

Http1Encoder 生成起始行、字段、body 定界与结束字节，保持调用者字段的相对顺序。发送方法和字段名必须为合法 token；request-target、reason phrase、字段值不能通过 CR、LF、NUL 等非法结构字节注入报文。接收宽容选项不作用于发送。

编码器固定 HttpRole。beginRequest／beginResponse 返回头部字节，后者显式接收对应请求方法；writeBody 消费 NativeByteBuffer 的指定前缀并返回编码字节，finish 返回结束／trailer 字节。每次 begin 都需要 finish，包括空 body。Http1BodyFraming 为 Empty、Length(count)、Chunked、Eof；isMessageOpen、mustClose、isSwitched 分别表示当前消息、连接复用与协议切换状态。编码器实现 Closeable，不执行传输。

编码器可保留最近一次成功编码的不可变响应头及其结果；只有头对象相同、请求方法字节及定界相同才复用已完成的头部校验和编码。方法参数仍先取得本次快照，不能重复读取有副作用的 List 来判断命中。每次 begin 仍检查编码器状态并重新开始独立的消息长度／完成状态；失败不发布新的编码结果，close 释放保留项。返回的不可变头部字节可以共享，后续编码及 close 不改变已经返回的内容。

传输适配层使用 `prepareBody(count: Long): Http1BodyChunk` 接受非负正文长度并取得独立的 `prefix: Array<Byte>`／`suffix: Array<Byte>`，按 prefix、原正文、suffix 的顺序发送；固定长度与 EOF 定界的前后缀为空，正长度 chunked 为十六进制长度加 CRLF 和末尾 CRLF，零长度不产生终结 chunk。成功准备即从 Content-Length 余量扣除 count，不消费或保留调用者的 buffer；发送失败后不能重试同一已接受片段。`finish` 仍负责最终零 chunk 与 trailer。内存编码用的 `writeBody` 复用相同的长度检查和分帧构造，只在实际需要完整编码数组时复制正文；失败不得提交输入游标或已声明长度。

body 定界显式选择无 body、已知长度、chunked 或响应 EOF。Content-Length 与 Transfer-Encoding 必须与所选定界一致；缺少所需字段时由编码器添加，不允许冲突的重复定界。chunked 仅用于 HTTP/1.1；EOF 定界不用于请求。发送的字节数不得超过已知长度，完成时检查剩余长度；trailer 只随 chunked 结束交付。

HTTP/1 与 HTTP/2 的发送 trailer 使用同一组已知字段限制，见[消息工具 §1.11](SCOOP-HTTP-MESSAGE-SPEC.md#111-trailer-声明与发送限制)。普通名称／值的校验和协议定界仍由各自编码器执行，不将 trailer 合并到初始字段；字段错误不能提前提交消息结束。

响应编码持有对应方法上下文，处理 HEAD、信息响应、204、304 和成功 CONNECT 的实际 body 规则。HEAD 与 CONNECT 按精确大小写识别，`head`／`connect` 等 token 使用普通方法规则。101／成功 CONNECT 之后旧编码器不再发送 HTTP 消息。已被本层接受的 body 前缀不因后续传输失败或取消而回滚或自动重发。

## 5. HTTP/2 内存会话

Http2Session 的 client／server 工厂固定角色、接收选项、本地限制和初始 SETTINGS。创建后提交请求、信息／最终响应、body、trailer、RST_STREAM 与 GOAWAY。请求提交返回递增的实际奇数 stream ID，客户端禁用 push，服务端只响应已接收的请求。SETTINGS_MAX_CONCURRENT_STREAMS 在输出打开新流时限制并发；已提交但暂未打开的请求保持排队，不阻塞已打开流的输出。

submitRequest／submitResponse 的 endStream 表示头部后立即结束发送；有 body／trailer 时设为 false，再 writeBody／finish。信息响应必须 endStream=false，不结束流；HEAD／204／304、CONNECT 和 Content-Length 按 HTTP 消息语义校验。每流待发 DATA 容量独立于发送窗口，writeBody 只接受可容纳的前缀，零表示等待输出或 WINDOW_UPDATE。finish 拒绝尚未满足的 Content-Length；有 trailer 时等待已接受 DATA 输出后发送 trailing HEADERS，无 trailer 时把 END_STREAM 合并到最后一帧 DATA。没有待发 DATA 时，无 trailer 的空 DATA 或有 trailer 的 HEADERS 可结束零窗口流，不提前越过已有头或正文；空 DATA 不消耗窗口。接收仍在 End 前按消息合同交付空 Trailers，不要求线上为结束另发空 HEADERS。

HTTP/2 按 RFC 9113 读取 24-byte 客户端前言、9-byte 帧头和长度所需 payload，首个对端帧必须是非 ACK SETTINGS。校验帧长度、流号、帧状态、HEADERS／CONTINUATION 连续性、padding、priority、SETTINGS 值、WINDOW_UPDATE 和 31-bit 窗口溢出。未知帧忽略，但不能插入未结束的首部块。PRIORITY／PING／RST_STREAM／GOAWAY／WINDOW_UPDATE 使用标准规则；自动 PING ACK，应用消费之前不自动归还 DATA 信用。连接协议错误排入本地 GOAWAY；单流消息／状态错误排入 RST_STREAM，其他流继续。HPACK 错误为连接 COMPRESSION_ERROR。

PRIORITY 的非 5-byte payload 产生该流的 FRAME_SIZE_ERROR，在读取完整物理帧后继续处理其他流。初始 SETTINGS 缩小接收窗口和 HPACK 表上限时，以对端 ACK 为同步边界，ACK 前已发送的合法 DATA 仍可接收；窗口调整可以使当前接收信用暂为负值，空 DATA／END_STREAM 不消耗信用。ACK 应用新窗口时，按新阈值归还已累计的消费信用，窗口耗尽时不能等待下一次消费才更新。HPACK 表上限缩小后，对端必须在下一个首部块开头用 table size update 同步。h2c 的 101 隐式确认 HTTP2-Settings，随后前言中的 SETTINGS 仍正常确认。

HPACK 按 RFC 7541 实现静态表、按字节容量驱逐的动态表、indexed／literal／never-index 表示、开头的动态表大小更新及完整 Huffman 编解码。整数、字符串长度、索引、EOS 与最多七个全一 padding bit 均校验。发送表受对端 headerTableSize 控制；接收表受本端所声明值控制。首部块超本地字段限制后仍完成必要的 HPACK 解码和表更新，以保持其他流的压缩上下文一致，停止生成无用消息。压缩输入不得借未压缩大小限制建立通用计算预算。

RequestHeadStarted(streamId) 在唯一状态机识别新请求 HEADERS 及其 padding／priority 前缀后交付；此时首部块尚可未完成。CONTINUATION 不重复开始，响应、trailer、已关闭／忽略流不产生此事件。请求成功交付 Request，拒绝以 StreamClosed 或连接错误结束。伪头必须出现在普通字段之前、不得重复／未知／大写，方法、scheme、authority、path 和 status 满足所属消息要求。普通字段不得携带连接专有字段，TE 仅允许 trailers；204 的 Content-Length: 0 和成功 CONNECT 的 Content-Length 被移除，不虚构 IgnoredField。

Request／Response／Data／Trailers／End、StreamClosed、GoAway、Settings、IgnoredField 和 Failure 按实际状态推进分别可观察。信息响应与最终响应分开，End 前没有 trailer 也交付空 Trailers。正常单向 End 不代表整个流关闭；双向结束才产生一次 StreamClosed(0)。本地 reset 放弃本流未消费 DATA 并归还连接信用；对端 reset 交付 StreamClosed 并保留已经交付 DATA 的消费责任。已关闭流的 consume 只归还连接信用，不能重复消费或超过未消费量。

收到 GOAWAY 后不再打开新请求，未打开或大于最后 stream ID 的本地请求以一次 StreamClosed(REFUSED_STREAM) 结束，不为同次拒绝重复报告 Failure。已接受流继续完成。正常 draining 不为被丢弃的 SETTINGS ACK 报 Failure。发送头超 maxSendHeaderBlockBytes 以单流 Failure 终止该请求，后续请求仍可发送。

receive／takeOutput 使用 NativeByteBuffer 的实际前缀，允许短取出；零容量不推进。未取完的已序列化帧始终完整保留，即使所属流 reset／关闭也不能丢掉帧后缀。takeOutputChunk 的非空片段只属于实际一个流和 Headers／Data／Control 一种种类，HEADERS 和其 CONTINUATION 属 Headers，连接前言与控制帧属 Control；无 trailer 的空 DATA／END_STREAM 仍属本流 Data。两种输出入口可交替。序列化使用可复用的原生缓冲，输出归属保存在值记录，不重新解析已生成字节。

receiveWithProgress 返回独立的 Http2InputProgress 数组，记录本次确认归属的 HEADERS／CONTINUATION／DATA 字节，包括帧头、padding、压缩数据。完整帧头确认归属时一次报告 9 字节，跨调用收集的早先帧头字节在此时归属；payload 按实际消费报告。前言、控制帧、被忽略流不计入；相邻同流可合并。普通 receive 不创建进度数组；归属来自唯一解析状态，快照在之后的接收／关闭后有效。

hasPendingOutput(streamId) 返回该流未序列化的头、DATA、结束标记和未取完 Headers／Data 片段。其他流或 Control 不计入；窗口为零时 wantsWrite 可以为 false 而本流仍 pending。bufferedOutputBytes 只计已经序列化未取出的字节；查询不推进协议或 I/O。wantsRead 在未 EOF、未终止且连接尚需输入时为 true，GOAWAY 后已无活动流可为 false。endInput 幂等；仍需输入时报告 -507 和 unexpected EOF，close 只释放状态，不隐含 GOAWAY。

Http2Settings 声明 headerTableSize、maxConcurrentStreams、initialWindowSize、maxFrameSize、maxHeaderListSize，客户端固定 ENABLE_PUSH=0。Http2Limits 独立限制字段数据、CONTINUATION 数量、发送压缩块字节和每流待发 DATA。超过 CONTINUATION 限制的接收操作报连接错误 -905。窗口更新累计达到具体接收窗口阈值后合并发送，零窗口也必须能得到已消费信用；窗口调整可使发送窗口暂为负数，不能按 UInt 回绕。

Http2ReceiveOptions 的 allowFieldValueEdgeWhitespace 只允许普通字段首尾 SP／HTAB；invalidRegularField 的 Ignore 将非法普通值作为 IgnoredField 交付并移出正常字段，RejectStream 只结束该流。非法名称／伪头和消息一致性错误不可忽略。发送字段始终严格校验，普通字段名转小写并保持顺序，neverIndex 在伪头 indexing 和 HttpField 上保留。

以上限制只承担协议、消息队列和内存边界所需的正确性职责，不建立配额、认证、通用插件或跨阶段校验体系。

## 6. 协商与切换

TLS 协议选择入口只接收实际 ALPN 字节。`h2` 与 `http/1.1` 必须属于调用者允许的协议；未协商时只有显式允许回退才能选 HTTP/1.1。未知 ALPN 或不允许的结果报协商错误，不通过试解析猜测。

selectHttpAlpn 接收可选 ALPN 字节、允许的 HttpProtocol 列表和显式回退选项。尚未选择协议时使用 HttpNegotiationException 保存操作与说明，不给错误虚构已选 HTTP 版本。HttpCleartextProbe 接收允许的 HttpProtocol 列表，逐前缀识别 prior knowledge；protocol 为已选结果，prefix 为已消费前缀快照，buffer 的其余部分仍归调用者。选择完成后不继续消费输入。

明文客户端明确选择 HTTP/1、H2 prior knowledge 或 h2c；服务端声明允许的入口。H2 前言识别支持任意分段，判别期间保留所有输入，最终仍交给唯一的协议消费者；不能丢失部分匹配后转入 HTTP/1 的字节。没有允许的协议、截断的 H2 前言或文本 HTTP/2 都不能静默回退。

h2c 显式生成／验证 Upgrade、Connection、HTTP2-Settings；HTTP2-Settings 采用无 padding 的 base64url SETTINGS payload。升级请求的 HTTP/1 body 必须完成，随后在 H2 状态机中把已发送／收到的请求关联到 stream 1，不重复交付或重发 body。HEAD 上下文保存在该流。拒绝升级时继续交付真实 HTTP/1 响应，不自动重放请求。

prepareHttp2Upgrade 为普通 HTTP/1.1 请求添加升级字段，显式拒绝 CONNECT、已有 Upgrade／HTTP2-Settings 或 Connection: close 冲突。readHttp2UpgradeSettings 验证对端升级字段并解码 payload，实际 SETTINGS 值由 upgradedServer 的同一 SETTINGS 处理入口检查。http2UpgradeAccepted 区分有效 101 与普通拒绝响应，http2UpgradeResponse 构造接受响应。upgradedClient 的 settings 必须与准备请求时相同，客户端固定声明 ENABLE_PUSH=0；upgradedServer 另外接收本端 SETTINGS。两个工厂均只在 HTTP/1 请求 body 完成之后调用，stream 1 的请求头与 body 不再次作为 H2 事件交付。

升级 payload 的格式错误可直接从工厂抛出 HttpException；格式完整而数值非法的对端 SETTINGS 按正常 SETTINGS 接收合同产生本地 GOAWAY，使用者继续通过会话事件处理连接错误，不把它改写为另一套 SETTINGS 检查。

101、成功 CONNECT 及其他协议切换可移交底层 AsyncByteStream／AsyncCloseable 和未消费后缀。移交后旧连接停止协议处理并释放自己的状态；新拥有者先消费后缀，再读取传输。关闭旧连接不能再次关闭已移交资源。

## 7. 异步连接、body 与关闭

异步入口使用 takeOwnership 命名，固定 EventLoop 归属，并接收实际结构化生命周期所需的 CoroutineScope。配置、参数、活动 Job 和登记前取消检查失败时，传输仍归调用者。成功登记后接管，后续失败关闭未交付的连接与 native 状态。交付后不得绕过 HTTP 包装层并发使用传输。

H1 按顺序关联请求与响应，同一方向只允许一个消息 body 操作；未定界完成的 body 不能作为下一条消息。关闭或取消未消费完的 body 关闭连接，不执行无界自动 drain。信息响应不结束对应请求。H2 用 stream ID 分开关联请求、响应和双向 body，单流可以独立结束或取消。

H1 操作在同一次连接状态边界完成同步准备、占用方向和安装本次 idle 状态；准备失败不留下在途操作。取消监听覆盖随后的实际 I/O，操作返回前撤销监听，并在同一次状态边界释放方向和 idle 状态。开始与结束的同步管理不要求另建挂起调用层；失败仍先保留已选择的取消／超时原因，再等待传输和借用的实际收尾。正常操作结束只在连接已经关闭中时推进关闭过程。

H1 接收保留解码器事件的原有顺序；一次输入后的解码、事件入队和首个事件交付可在同一状态边界完成。已无未交付正文数据时，队首相邻 trailer 与结束事件在同一状态边界完成当前 body，不能跨过下一条消息头。消息完成、请求关联及取消监听摘取一起更新，监听的实际撤销始终在状态锁外执行；拒绝升级后的恢复失败仍沿原连接失败路径收尾。

AsyncHttp1Connection 的 takeOwnershipAsClient／takeOwnershipAsServer 接收传输与 CoroutineScope。sendRequest／sendResponse 返回 AsyncHttp1Writer，每条消息用 finish 完成；receiveRequest 在正常 EOF 返回 None，receiveResponse 逐条交付信息／最终响应及 AsyncHttp1Body。body 在消费完数据及结束标记后公开已完成状态和 trailer，之后读取返回零；显式 close 未完成的 body 会关闭连接。服务端按接收顺序使用对应请求方法发送响应，拒绝升级后恢复 HTTP/1；接受切换后通过 takeTransport 移交前缀及传输。H1 的实际读写属于调用操作的 Job，连接另登记一个负责存活与本地关闭的 scope 子任务。

完整响应重载 `sendResponse(head, buffer: NativeByteBuffer, count: Long = buffer.readableBytes, writeIdle: Duration? = ioTimeouts.writeIdle): Unit` 在一次写操作中发送头部、指定的全部正文并完成消息，不交付 writer。允许正文时使用精确 Content-Length；HEAD、无内容状态和切换响应要求 count 为零，沿原编码器处理元数据与定界。整个调用借用源 buffer，成功或失败后按底层实际接受的正文前缀推进游标并结束借用；头部字节不计入正文进度。传输错误、取消和 idle 超时关闭连接且不重试已发送内容。连接以至多 64 KiB 的输出块合并头部和正文，处理短写，最后 flush；不为整条大消息建立额外的完整副本。消息关联、信息响应、关闭与协议切换规则和 writer 入口相同。

不可变数组重载 `sendResponse(head, bytes: Array<Byte>, count: Long = bytes.size, writeIdle: Duration? = ioTimeouts.writeIdle, progress: Http1ResponseProgress? = None): Unit` 使用同一个完整响应过程，直接按块复制到连接输出缓冲，不建立中间 native buffer，不持有跨挂起的 managed 裸指针。count 选择数组前缀且须处于 0～bytes.size。可选 Http1ResponseProgress 的 writtenBytes 在成功／失败返回后表示本次调用实际发送的正文前缀；参数检查成功、进入发送过程时清零，头部不计入，flush 失败保留此前已发送正文。一个 progress 对象同一时间只能属于一次调用，读取进度以该调用结束为边界。输入数组不变，其他定界、错误和清理规则与 native buffer 重载一致。

HTTP/1 客户端工厂可选 captureTimings（默认 false）。开启后，Http1IncomingResponse.firstByteAt 保存包含该响应开始字节的底层 read 完成时的单调 TimeMark，缺省关闭时为 None；信息响应各有自己的值。开始边界来自 receiveWithProgress，时间随待交付的响应开始记录按序保存，跨多次读取的部分起始行和同批读取的流水线响应均正确配对。同次读取的新响应可以具有相同时间。此值表示 HTTP 可见输入的观测时间，不声称是网卡接收时间，也不把完整头部到达时间代替首字节。

AsyncHttp1Connection.pendingResponseFirstByteAt 返回下一条尚未交付完整响应头的开始时间，尚无开始或未开启采样时为 None。该只读状态在输入失败后仍可读取，使头部尚未完整就超时／EOF 的调用也能保留已经确认的首字节；完整响应交付后，时间归入 Http1IncomingResponse，连接上的查询继续指向下一条待交付响应。

客户端最终响应已经定界完成且协议要求关闭连接时，若请求 writer 仍未结束，先交付响应并保留该 writer 的收尾机会；不在响应返回之前使它失效。连接立即失去复用资格，当前 writer 正常 finish 后执行本地关闭，显式 close／取消仍放弃未完成的上传并关闭连接。没有活动 writer 时按原有规则关闭。此规则同样覆盖空响应、EOF 定界和请求声明的 Connection: close，不掩盖实际传输写入失败或非法消息长度。

`AsyncHttp1Connection.isReusable` 是已知协议状态的只读快照：连接开放、没有在途读写或未结束的消息／请求关联，且没有已知 EOF、关闭要求或协议切换时为 true。新建的空闲连接也可以为 true；完成所有信息／最终响应和双向正文之前为 false。它复用本连接的编解码状态，不发送探测、不读取 socket，不保证尚未观察到的对端关闭不会使下一次操作失败。池使用这一事实判断复用资格，不能自己重建 HTTP/1 持久连接或切换规则。

H2 连接所有者作为调用者提供的 CoroutineScope 的子任务登记。共享传输读写使用该所有者的 Job；请求／流等待使用请求自己的 Job。请求取消只发出对应 RST_STREAM、丢弃该流剩余 body 并释放其等待，不取消共享 TLS read／write 的 Job。连接所有者取消关闭整条连接并完成所有流收尾。连接驱动每轮在安排正常 I/O 和空闲计时前观察所有者的取消状态；即使子任务的取消收尾先于所有者的取消回调执行，也应进入关闭流程，不再为已取消的所有者补建普通任务。关闭收尾仍可在已取消的 Job 下完成。每次协议步骤不另建 Job。

AsyncHttp2Connection 的 client／server 所有权工厂接收相同的 HTTP/2 options、limits、settings，以及可选的普通 onEvent 回调。openRequest 返回 AsyncHttp2Stream，acceptRequest 返回请求头与流；客户端流的 receiveResponse 逐条返回信息／最终响应，服务端流用 sendResponse 发送。流实现 AsyncByteStream／AsyncCloseable，readInto 与 writeFrom 允许双向并行，同一方向只能有一个等待；finish 提交结束标记和 trailer，flush 等待该流已接受的输出进入底层传输并完成其 flush，不等待对端确认。close 放弃本流余下数据并提交 CANCEL，不关闭共享连接。

HTTP/2 客户端及 upgraded-client 工厂同样可选 captureTimings（默认 false）。开启后 AsyncHttp2Stream.firstResponseByteAt 保存第一次由 receiveWithProgress 确认归属到该流的输入观测 TimeMark，尚无该流输入或未开启时为 None；这个值包含可能的信息响应，后续最终响应不重置。帧头尚未完整归属时不预先填入时间，其他流和连接控制帧不能填入本流的值。共享驱动只更新固定的流状态，不在此调用挂起 observer。两种协议未开启采样时沿原接收路径运行。

HTTP/2 的 upgraded 所有权工厂另外接收已完成 HTTP/1 请求的方法与协商 SETTINGS，upgradedStream 交付关联的 stream 1；服务端这一流的请求输入已经完成。goAway 提交并发送协议结束通知，关闭仍由独立的 close 负责；停止接收新请求且已无排队请求时 acceptRequest 返回 None。SETTINGS、忽略字段、流关闭、GOAWAY 和后端失败通过 Http2Notice 回调交付，回调在协议步骤返回后、锁外执行，不可挂起；回调抛出异常会结束连接。

服务端异步层转发 `Http2Notice.RequestHeadStarted(streamId)`；当完整请求已进入有界交付队列时另发 `RequestHeadReceived(streamId)`，排队拒绝不发后者。两者与流故障／关闭通知保持事件顺序，并在 acceptRequest 恢复之前交付相应的已入队通知。高层可据此结合自身活动请求状态管理首部总时限与真正空闲，不用其他流流量或控制帧刷新首部计时，也不轮询底层私有状态。

`AsyncHttp2Connection.isDraining` 是本地已提交或已收到 GOAWAY 的只读状态快照，在对应通知之前更新；它不表示已有流都已结束，也不替代 isClosed。仍开放但已经 draining 的连接在 openRequest 提交新流之前抛出 Http2ConnectionDrainingException，不分配 stream ID 或发出新请求。已经提交的流继续按 GOAWAY 的最后 stream ID 和实际流事件完成；对端明确未处理的流保留 REFUSED_STREAM 的原始错误码，不把任意连接失败解释成未处理。

`AsyncHttp2Connection.isClosing` 是连接已经开始本地关闭的只读状态快照：显式 close、所有者取消或连接失败选择终止时立即为 true，完成收尾后仍为 true。isClosed 只在实际传输与协议资源收尾完成后为 true。连接池不得把两者之间的关闭等待期当作可接受新请求的状态；这一判断不执行 I/O，也不改变 GOAWAY 和实际连接失败的分类。

关闭期间新发起的流操作可以立即报告已经选择的连接失败；收到这个异常不表示异步收尾已经完成。需要观察已完成关闭时，调用并等待 `close`，再检查 `isClosed`；已正常完成的其他流仍按下文保留可读取的响应。

Http2Notice.StreamFailure(streamId, cause) 在已存在的流因协议错误、请求取消、I/O 或时限而异常结束时交付一次原始 Throwable，包括连接结束时尚未正常完成的流；即使没有正在等待的 read／write／receiveResponse，也必须交付。它在流状态定稿后、锁外执行，不取代描述线上事件的 StreamClosed 或后端 Failure。正常完成和调用者显式 close 本流不额外产生 StreamFailure；close 仍按原有合同放弃数据并完成本地清理。AsyncHttp2Stream.failure 是该流已选择的终止原因快照，显式 close 的本地原因是 IoClosedException，正常完成不设置失败；异常结束后的快照与通知引用同一原因，后续 close 不覆盖它。使用者可在登记流之后查询一次快照，衔接此前已经交付的通知，不需要轮询或另建计时器。

HTTP/2 已正常关闭的流保留尚未被应用取走的完整响应头与 body，即使连接随后结束也可读取；连接已经释放后不再归还无效窗口。未完成或收到错误 reset 的流在关闭时释放排队数据并报告相应异常。

异步服务端待交付请求数量不超过本端 SETTINGS 的 maxConcurrentStreams，超出时拒绝对应流。每流最多暂存 16 条尚未被应用取走的信息／最终响应头，超过时以 ENHANCE_YOUR_CALM 结束该流。DATA 由实际连接／流窗口背压，应用消费或显式放弃后才归还窗口。上述限制仅约束实际消息队列，不扩展为通用资源预算。

同一协议实例在短临界区中串行推进；底层 I/O、用户代码、Job 通知和 continuation 恢复在锁外。传输每方向至多一个操作；输出背压时仍允许输入推进，以便接收 WINDOW_UPDATE、响应与关闭事件。没有输入、输出空间或状态变化时等待实际事件，不空转。

body readInto／writeFrom 采用既有 NativeByteBuffer 前缀合同，允许短传输。等待到达的数据时无需借用调用者 buffer；实际复制时才同步借用。跨挂起只保留稳定 native allocation，底层借用结束后才复用或释放缓冲。零长度经状态、范围和取消检查后返回零，不推进网络。

H1 输出将分帧前后缀与正文分开传递：正文直接使用调用者 NativeByteBuffer，由底层 transport 按实际接受的前缀推进游标，不再转成托管数组并复制回连接输出缓冲。合法 count 指定本次接受的有界前缀，H1 不再额外按固定块大小截断；完整发送该前缀及其分帧后返回。底层短写逐次推进，失败保留已有进度并关闭连接，不能在后缀失败后重发正文。前后缀与正文共用一次写操作及 I/O idle 观测，最后统一 flush；所有 native 借用完成后才允许关闭和返回。

非空正文在准备阶段同步借用输入以确认其可用，并在该借用范围内选择分帧；不读取或复制正文内容。已被借用的输入在改变编码状态和写出任何字节之前拒绝，连接仍可继续使用。实际 I/O 仍由 transport 持有自己的 native 借用；调用方在整个挂起写操作结束前不得并发变更或关闭输入 buffer。

### 7.1 读写停滞时限

HttpIoTimeoutOptions 的 readIdle／writeIdle 均为可选非负 Duration，默认 None；None 关闭对应计时。所有权工厂的 ioTimeouts 提供缺省配置，在接管前验证；连接的只读 ioTimeouts 属性可查询该配置。H1 的 sendRequest／sendResponse 可覆盖本条消息的 writeIdle，receiveRequest／receiveResponse 可覆盖本条消息的 readIdle；返回的 writer／body 保留该时限。H2 的 openRequest 可传入本流 ioTimeouts，服务端接受的流和 h2c 的 stream 1 使用所有权工厂的配置。覆盖在消息或流入口验证，只影响对应消息或流，不修改复用连接上其他调用的配置。

计时只在有待处理的 I/O 时开始。H1 从本次操作首次调用底层 read／write／flush 开始，以每次真实正数短读／短写重置；当前操作结束后停止。读取已缓冲正文、零长度读取、应用处理数据和两次操作之间的停顿不启动读计时。flush 不虚构字节进度，消息结束与底层 flush 仍受尚未完成的写等待约束。零时限在需要 I/O 时立即到期；已有缓冲可直接完成的读取不因零时限失败。

H2 的读计时仅在该流等待响应头或 body 时有效，按 receiveWithProgress 的本流输入推进；尚未完整到能确认归属的帧头不延长任何流的时限。写计时覆盖该流已接受但尚未发送／flush 的首部、DATA 和结束标记，包括等待流窗口的期间；writeFrom 只把数据入队时，后台写计时继续有效。实际传输按 takeOutputChunk 的流号与类别归属，其他流和 Control 不重置本流时钟。应用暂停 producer 且没有已排队输出时不计写停滞，应用没有发起读取时不计读停滞。完成边界在恢复调用方前停止不再有待处理 I/O 的计时，调用方随后同步处理数据也不延续已经结束的等待。

HttpIoTimeoutException 保存 direction（HttpIoDirection.Read／Write）、protocol、streamId（H1 为零）、limit 和自上次进度以来的 elapsed。同步完成的传输也在完成边界检查已到期时限，迟到字节不把超时改成成功。H1 超时关闭该连接，H2 超时以 CANCEL 结束对应流并保留共享连接；由同次关闭产生的 IoClosedException 不覆盖已选择的超时，独立 I/O 错误和 ResourceUseException 的清理原因仍保留。

H1 的空闲时钟和唤醒均归属连接，按读写方向复用。首次启用计时才创建该方向的时钟，后续操作安装自己的时限；操作结束清空本次时限及最近进度，关闭计时的操作不沿用上一操作的配置。唤醒使用 asyncio 的一次性定时通知并归属连接 owner Job；尚未到期的较早唤醒可由后续操作复用，新的较早期限则替换原通知。回调在连接状态锁下核对通知身份并检查当前实际 I/O 的时钟：没有活动计时则直接退休，有进度或新操作使期限延后则按需重新登记，已替换的迟到通知不能影响新操作。不会为空闲连接反复重新登记，也不保留已结束操作及其 Job。只有活动 I/O 的实际超时或当前通知失败才启动连接关闭。回调不改变 transport 调用的原始 Job，取消与真实 I/O 退休语义保持不变。

H2 计时仍采用普通 CoroutineScope 子任务、EventLoop.sleep 与单调时钟；有进度时调整下一次剩余等待，不为每个 native 步骤创建任务。流结束后取消计时，close 等待这些子任务及其定时 I/O 的真实收尾；已取消 Job 的清理仍可完成。H1 在连接关闭或协议移交时清除并撤销两个方向的通知，不再等待无 buffer 借用的定时器；native timer 由 EventLoop 继续保活并退休，迟到回调不能再影响连接或移交后的 transport。两者均复用 EventLoop 的调度与退休机制，client 只传入配置并映射错误。

### 7.2 关闭与所有权

启动所有者的工厂必须等待子任务完成状态安装和取消监听登记后才交付对象；不能从 launch 返回或未立即写入的字段推断启动失败。等待初始化期间的取消先使子任务停止接管，再沿已有所有权边界清理；跨 executor 由同一状态锁与明确的初始化完成通知协调。

close 只保证本地收尾，不隐含 flush 或对端确认；先拒绝新操作，关闭接管的传输，等待实际 I/O、native 借用和未交付资源结束，再释放协议状态。并发 close 等待同一次收尾，后续幂等。允许在已取消 Job 的 finally 中完成；清理不能因该取消提前退出。正文和清理同时失败使用 ResourceUseException。

HTTP/1 已因本次操作的任务取消选择关闭原因后，底层读取／写入因同一次关闭返回的 IoClosedException 不替换原 CancellationException；独立的协议或 I/O 故障仍保留原类型。由此产生的清理失败仍通过 ResourceUseException 保留，取消结果也必须等实际关闭及借用结束后交付。

协议优雅结束为独立操作，由应用使用现有 Job／定时器控制等待。GC release hook 不驱动协议、不等待网络，不代替显式 close。所有权移交与关闭都必须解除不再需要的 continuation、Job 监听和 buffer 引用。

HttpTransport.takeOwnershipWithPrefix 接管已有传输与字节前缀快照，支持调用者将 HttpCleartextProbe 消费的前缀和输入 buffer 的后缀一起交给选定的协议连接。这个前缀适配器没有后台任务；读取先返回前缀，之后使用原传输，关闭只收尾本地资源。协议连接仍按上述规则登记自己的 scope 子任务。

## 8. 构建、交付与验证

两个 Cone 的源码位于基础库仓库的 `src/`，当前发行经普通 Scoop 编译生成目标 `.slib`。生产 HTTP 不消费 llhttp／nghttp2 的 C 源码、归档或头文件，正常 vendor-base 与目标组件不再准备／交付它们。public suffix、EventStream 校验和及 WebSocket deflate 等已有独立 native 功能按自身合同保留；本次迁移不改动压缩／TLS backend。

维护者为独立互操作测试显式准备 nghttp2。更新 HPACK Huffman 表时，生成器从固定的 nghttp2 源码归档读取参考数据，生成结果及其 MIT 归属随 HTTP 源码交付。旧 llhttp 供应源码及只验证旧 C 实现自回环的测试退出仓库；迁移基线从起点版本构建。这些测试输入不进入普通 HTTP 产物，应用不执行准备脚本。缓存遵守语言／实现规范，真实输入未变化时直接复用。

验证包括原公开 API 测试、独立 HTTP/1 与 nghttp2／Python h2／Rust HTTP/2 对端、RFC HPACK 向量、H2 帧和流状态错误、任意分段、字段快照、重复项、非 ASCII、各兼容开关、流控／并发流／错误作用域、ALPN、prior knowledge、h2c 和切换后缀。异步组合使用真实 loopback、短读写、背压、取消、并发关闭及定向 moving GC。

迁移 benchmark 使用同一工具链、runtime、输入和默认 GC，分别测旧 native 与 Scoop 的协议 CPU、逐字节输入、大正文、动态表变化及多流，再测公开 HTTP 服务。性能采样与正式计时分开，报告全部有效样本、失败、分配／内存与尾延迟限制，热点优化须再次通过协议和组合测试。原始日志、JSON 和采样保存在仓库外，仅提交可复现入口、精简报告和必要图表。

## 9. M54 协议层补齐

### 9.1 扩展方法与上传协调

Http1Encoder、客户端 expectResponse 方法登记及异步 sendRequest 接受任意合法 method token，保留原始大小写和字节。响应定界上下文只区分精确的 HEAD、CONNECT 与普通方法；这一语义分类不是将线上 method 改写成 GET。发送和接收均以合法 token 校验方法，不能让 web client 为扩展方法强制选择 H2 或自己发送请求行。

服务端同样接受扩展方法；独立 native 对端用于验证扩展方法的真实发送与响应接收。HEAD、成功 CONNECT、普通扩展方法、大小写不同 token 和 100／最终响应的关联须组合验证。

H1／H2 异步连接须支持请求写入与响应头读取同时推进，暴露 100 Continue 与早期最终响应的事实。若 M53 现有协调在这些组合上存在缺陷，在 scoop.http.asyncio 修复并回归；client 只实现等待策略。H2 的 SETTINGS、GOAWAY、stream ID、关闭与流容量事件继续使用现有 Http2Notice，不重复解析帧或依赖私有 H2 状态。

### 9.2 消息工具与长连接协议

[HTTP 消息工具规范](SCOOP-HTTP-MESSAGE-SPEC.md)属于本规范的 M54 补充，规定字段参数、日期、认证／缓存字段、Cookie／PSL、multipart、CONNECT 辅助、SSE 与 HTTP/1.1 WebSocket 的公共合同。普通消息数据与内存 parser 位于 scoop.http，相应异步流适配位于 scoop.http.asyncio。

[AWS EventStream 接收规范](SCOOP-HTTP-EVENTSTREAM-SPEC.md)补充同一 body 上的二进制消息读取，为 ConverseStream 提供帧边界、typed headers 与 CRC32 校验。内存 decoder 位于 scoop.http，借用／接管 source 位于 scoop.http.asyncio；校验复用已有 zlib-ng，服务事件含义留在调用方。

[NDJSON 接收规范](SCOOP-HTTP-NDJSON-SPEC.md)补充逐行 UTF-8 记录定界，为 Ollama 原生流提供 LF／CRLF 分块、单记录背压和借用／接管 source；JSON 与服务事件仍由调用方解释。

基础 HTTP Cone 按实际使用增加 url、charset 与 crypto 的普通依赖，仍不依赖 asyncio、TLS 或 socket。异步 HTTP Cone 增加 compression 依赖，用于 WebSocket 消息压缩；由于 compression 在一个 Cone 内交付异步适配，基础 HTTP 引擎不反向依赖它。HTTP client 只组合这些公开能力。

这些新增能力分别验收后才作为 client 前置条件完成；M53 的历史验收不被改写为 M54 已通过。HTTP/2 WebSocket、Extended CONNECT 与 HTTP/3 明确留待后续。


### 协议选项的分组配置

构造配置遵守 [库 API 风格](SCOOP-API-STYLE.md)：接收者回调同步执行一次，标量赋值替换、嵌套块基于当前值修改，异常不发布部分结果。以下结果的 copy(configure) 返回独立描述，原值不变；资源、模型与普通／suspend 函数按原有引用合同保存，构造不执行这些动作。

| 结果 | 构造入口与全部配置字段 |
| --- | --- |
| HttpHeaderLimits | `保留完整值构造；copy(HttpHeaderLimitsBuilder.() -> Unit)`；maxBytes: Long = 65536L；maxFieldBytes: Long = 16384L；maxFields: Long = 100L |
| Http1Limits | `保留完整值构造；copy(Http1LimitsBuilder.() -> Unit)`；headers: HttpHeaderLimits = HttpHeaderLimits()；maxStartLineBytes: Long = 8192L |
| Http1ReceiveOptions | `保留完整值构造；copy(Http1ReceiveOptionsBuilder.() -> Unit)`；legacyHeaderValues: Boolean = false；lenientChunkedLength: Boolean = false；lenientTransferEncoding: Boolean = false；lenientTextVersion: Boolean = false；optionalLfAfterCr: Boolean = false；optionalCrBeforeLf: Boolean = false；optionalCrLfAfterChunk: Boolean = false；spacesAfterChunkSize: Boolean = false；afterClose: Http1AfterClose = Http1AfterClose.Reject |
| Http2ReceiveOptions | `保留完整值构造；copy(Http2ReceiveOptionsBuilder.() -> Unit)`；allowFieldValueEdgeWhitespace: Boolean = false；invalidRegularField: Http2InvalidRegularField = Http2InvalidRegularField.Ignore |
| Http2Limits | `保留完整值构造；copy(Http2LimitsBuilder.() -> Unit)`；headers: HttpHeaderLimits = HttpHeaderLimits()；maxContinuations: Long = 8L；maxSendHeaderBlockBytes: Long = 65536L；maxPendingBodyBytes: Long = 65536L |
| Http2Settings | `保留完整值构造；copy(Http2SettingsBuilder.() -> Unit)`；headerTableSize: UInt = 4096U；maxConcurrentStreams: UInt = 100U；initialWindowSize: UInt = 65535U；maxFrameSize: UInt = 16384U；maxHeaderListSize: UInt = 65536U |
| MultipartLimits | `multipartLimits(configure: MultipartLimitsBuilder.() -> Unit = {})`；maxHeaderBytes: Long = 65536L；maxFields: Long = 100L；maxParts: Long = 1024L；maxBoundaryPaddingBytes: Long = 1024L；dataChunkBytes: Long = 8192L |
| SseLimits | `保留完整值构造；copy(SseLimitsBuilder.() -> Unit)`；maxLineBytes: Long = 65536L；maxEventBytes: Long = 1048576L |
| WebSocketFrameLimits | `保留完整值构造；copy(WebSocketFrameLimitsBuilder.() -> Unit)`；maxFrameBytes: Long = 16777216L；maxMessageBytes: Long = 67108864L；dataChunkBytes: Long = 8192L |

表中有新构造入口的 class 构造器内部化，不保留长参数重载、旧 companion 方法工厂或转发别名。Builder 构造器内部化。协议 struct 与少量小型完整值保留普通构造，copy 和父级配置成员直接复用同一值模型，不为它们另设顶层工厂。所有字段类型、默认策略和非法组合的领域检查仍以上文合同为准。

`httpFields(configure: HttpFieldsBuilder.() -> Unit = {}): Array<HttpField>` 和 `List<HttpField>.copyFields(configure)` 发布独立有序字段数组。add(field)、add(nameBytes, valueBytes)、add(nameText, valueText) 验证并追加；addAll(fields) 顺序追加。set(field)／set(name, value) 删除同名字段后在原第一个同名位置写入一个值，没有旧项时追加；remove(nameBytes／nameText) 按 ASCII 忽略大小写移除全部同名项，clear 清空。操作返回 Unit，名称和值遵守 HttpField 普通字段规则；重复字段原样保留，Set-Cookie 不合并。字段收集不承担某个具体消息的 Host／framing 检查，消息构造仍执行自己的领域校验。

HTTP/1／HTTP/2 limits 的 headers 块修改当前 HttpHeaderLimits；这些是普通协议配置数据，保留值类型与原有比较／消费规则。MultipartLimits 使用独立构造入口，因为它提供一组可复用的接收配置；SseLimits／WebSocketFrameLimits 以小型完整值或父级配置块表达。
