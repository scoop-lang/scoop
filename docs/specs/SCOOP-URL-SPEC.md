# Scoop URL 库规范

提供独立普通 Cone `scoop:scoop.url:0.1.0`，依赖 core、std 和 [IDNA](SCOOP-IDNA-SPEC.md)。本库负责 URL 的解析、相对引用解析、组件修改与拼装，不执行 DNS、文件或网络 I/O。客户端行为另见 [HTTP client 规范](SCOOP-HTTP-CLIENT-SPEC.md)。

## 1. 语法选择与实现

采用 RFC 3986 的 URI reference 语法、相对解析与点段规则，并按 RFC 3987 将 Unicode 输入映射为 URI。它适用于库和服务端调用；不声称实现浏览器 WHATWG URL 的全部容错行为。非法百分号、裸空白、控制字符、反斜杠和非法端口明确报错，不自动剥掉换行或把反斜杠改成路径分隔符。

URI 结构解析、IPv4／IPv6／IPvFuture、组件验证、RFC 3986 相对解析及序列化完全由本 Cone 的普通 Scoop 正文实现。web client 复用这一套实现。域名转换调用 `scoop.idna`，不重复实现 IDNA，也不链接 uriparser 或其他原生 URL 后端。uriparser 的 BSD 许可源码只作为既有行为与定向测试的参考，普通构建不执行其准备脚本。

Unicode 输入先按 IRI 规则把非 ASCII 标量编码为 UTF-8 百分号字节，再交给同一 URI parser；ASCII 结构分隔符保持不变，并保留转换后的每个字节到原 UTF-8 字节位置的映射。解析出的网络 host 在明确边界进行百分号解码、严格 UTF-8 和 IDNA 转换。此适配不重写 URI 状态机，不把整个输入先解码后再寻找分隔符。

`Url` 表示绝对或相对引用；允许无 authority 的绝对 URI 和非 HTTP scheme。通用 URI 的 registered-name 按组件保留；只有取得网络 host 或转换为网络 origin 时才要求 DNS 名或 IP。本库不猜测 scheme 专属语义，rootless path 也按 RFC 3986 的通用相对解析规则处理。HTTP client 只接受绝对 `http`／`https` URL，WebSocket 入口接受 `ws`／`wss`。

## 2. 值与公共入口

Url 为不可变、可比较与 hash 的普通值对象，持有 Scoop 组件快照，不持有需要用户关闭的 native parser。解析直接产生完整 Scoop 组件，普通输入、输出使用 String、List 和 Array，不持有原生句柄或依赖原生布局。

| API／数据 | 合同 |
| --- | --- |
| `Url.parse(text)`／`parseOrNone(text)` | 接受完整引用；后者仅把 URL 格式失败转为 None |
| `base.resolve(reference)` | 按 RFC 3986 第 5 节返回新值，reference 可为 String 或 Url |
| `url.toString()` | 生成该值的 ASCII URI；保留有语义影响的组件及已编码字节 |
| `url.toIriString()` | 生成 Unicode 展示文本；不用于 DNS、TLS、签名或 origin 比较 |
| `url(configure: UrlBuilder.() -> Unit = {}): Url` | 从空引用配置并检查完整组件，返回不可变值；`url()` 是合法的空相对引用 |
| `base.copy(configure: UrlBuilder.() -> Unit = {}): Url` | 从 base 的组件快照开始配置，返回独立值；空配置保留所有组件，原值不变 |
| `scheme`、`authority`、`encodedPath`、`encodedQuery`、`encodedFragment` | 保存是否存在及编码后的独立组件；缺失和空串不同 |
| `authority.networkHost()` | 返回已解析的规范 DNS／IP，与 scheme 和端口策略无关；非法网络 host 报告 Host 错误，不改变通用 URI |
| `httpOrigin()` | 验证 HTTP／WebSocket 网络目标并返回规范化 scheme、host、有效端口 |
| `httpRequestTarget()` | 返回 path 与可选 query；空 path 变为 `/`，不包含 fragment 或 userinfo |
| `httpAbsoluteTarget()` | 返回代理请求所需的绝对形式；使用相同网络目标校验并排除 userinfo 与 fragment |

authority 区分 userinfo、host 和显式 port。`UrlAuthority.encodedHost` 保存不含方括号的 IP literal 文本，authority 序列化补上方括号；builder 的 `encodedHost` 输入和 getter 仍包含 IP literal 的方括号。网络 host 用 `UrlHost { Dns(String), Ipv4(Array<Byte>), Ipv6(Array<Byte>) }` 表示，DNS 值为已经校验的小写 A-label，IP 为网络序字节快照。通用 registered-name 不能未经验证直接变成 Dns。IPv6 在 URI authority 中使用方括号，交给 DNS／TLS 时使用实际地址或不带括号的名称。

IPv4 只接受四段十进制的规范地址范围，拒绝十六进制、八进制和少段数字地址的浏览器兼容写法；不得在 URL 校验后让系统 resolver 将被当成域名的输入重新解释为另一种数字地址。IPvFuture 可以作为通用 URI 数据解析，M54 HTTP 网络目标不接受它。带 IPv6 zone identifier 的文本不属于本期 RFC 3986 profile，解析明确报错；不在 client 中去掉 zone 后继续连接。

port 必须为十进制 `0..65535`，显式空端口为格式错误；HTTP client 连接目标另拒绝零。origin 按 scheme、DNS A-label／IP 字节和有效端口比较，默认 HTTP／WS 为 80、HTTPS／WSS 为 443。省略默认端口与显式默认端口属于同一 origin；ws／http 等不同 scheme 不因此自动相等。userinfo、path、query、fragment 不属于 origin。

网络 DNS 名可保留表示绝对名称的末尾根点用于序列化和解析。证书名称比较使用去掉该根点的 A-label；origin、Cookie 和连接池统一使用去掉根点后的 DNS 名，禁止各层各自选择规范化方式。根域本身、空 host 和非 DNS registered-name 不能成为 HTTP 连接目标。

authority 保存 host 的网络解释结果与失败原因。DNS 同时需要传输和展示表示时调用 `Idna.parse`，复用 `IdnaName` 的两种快照；origin、展示和字段访问不重新执行 IDNA。通用 registered-name 的网络解释失败不使 URI 本身失效，`networkHost` 或 `httpOrigin` 才报告对应 host 错误。支持的网络 scheme 在序列化时采用已取得的规范 A-label。

`UrlAuthority.networkHost()` 同样适用于 SOCKS5 等非 HTTP scheme 及相对 authority；只读取既有网络解释结果，不重新解析 URL、映射 IDNA、选择默认端口或执行 DNS。调用者负责所属协议的 scheme 与端口规则。它与 `httpOrigin().host` 使用同一套 DNS 根点、严格 IPv4、IPv6 与错误规则；后者仍只接受既有 HTTP／WebSocket scheme。取得网络 host 不改写通用 URI 的 registered-name 或其他组件。

## 3. 编码、参数与拼装

### 3.1 接收者构造入口

`url { ... }` 与 `base.copy { ... }` 都同步执行 configure 恰好一次，在成功完成组件组合检查后返回 Url。没有必需组件，空引用是有效的默认值。配置抛出的异常原样传播，不发布部分结果；组件解析与最终装配使用普通 Scoop 值，不执行网络或文件 I/O。保存并继续修改 builder 不影响已经返回的 Url。

`UrlBuilder` 只由这两个入口在内部创建，构造器和 snapshot 方法不公开。旧 `Url.toBuilder()`、公开 `UrlBuilder()`、链式 `setX` 和 `build()` 直接删除。配置属性读写同一份组件状态；后写覆盖先写，追加操作按执行顺序生效。copy 初始化直接复用已有组件快照及 authority 的网络解释，不重复运行 IDNA；新输入和最终组件组合仍按各自真实边界检查。

| UrlBuilder 可写属性 | 类型、初始值与规则 |
| --- | --- |
| `scheme` | `String? = None`；None 清除，存在时立即检查 scheme 语法并规范化 ASCII 大小写 |
| `port` | `Int? = None`；None 清除显式端口，存在时必须在 `0..65535`；网络连接另拒绝零 |
| `encodedHost` | `String? = None`；None 不提供 host，Some("") 提供空 host；IPv6／IPvFuture 的已编码输入包含方括号 |
| `encodedUserInfo` | `String? = None`；已编码 userinfo，None 清除 |
| `encodedPath` | `String = ""`；完整已编码 path，不把转义的保留字符改成结构 |
| `encodedQuery` | `String? = None`；不含前导 `?`，None 与 Some("") 不同，不要求键值对形式 |
| `encodedFragment` | `String? = None`；不含前导 `#`，None 与 Some("") 不同 |

encoded 属性立即检查该组件允许的 URI ASCII 与百分号格式，保留已编码组件并统一百分号 hex 大小写。host 的 IP literal／registered-name 语法与最终组件组合在构造边界检查。getter 读取当前配置的组件文本；网络 host 的最终 A-label／IP 表示由生成的 Url 提供。单独清除 host 不隐式清除 userinfo 或 port，非法组合在构造边界报错。

| UrlBuilder 成员操作，均返回 Unit | 合同 |
| --- | --- |
| `host(value: String)` | 原文 Unicode host，采用已有 IDNA 规则；裸 IPv6 地址自动加方括号，其他数据按 host 规则编码 |
| `userInfo(value: String?)` | 原文 userinfo，编码分隔符；None 清除 |
| `path(value: String)` | 完整原文 path，保留 `/` 作为路径分隔符；修改 encodedPath |
| `appendPathSegment(value: String)` | 追加一个原文段，将 `/`、`?`、`#` 及恰为 `.`／`..` 的段编码为数据 |
| `appendEncodedPathSegment(value: String)` | 追加已编码段，校验百分号且拒绝裸 `/`、`?`、`#`，不二次编码 |
| `query(value: String?)` | 编码整个原文 query，不将输入解析为参数；None 清除 |
| `queryParameters(value: UrlQuery)` | 以普通 URI 参数规则序列化并替换 query，保留重复项和无值／空值区别 |
| `fragment(value: String?)` | 编码原文 fragment；None 清除 |
| `encodedAuthority(value: String?)` | 整体替换 host、userinfo 和 port；None 同时清除三者。存在时仅接受完整 authority，不得混入 path、query 或 fragment |

原文编码与整组替换使用明确的方法，已编码标量使用属性，不提供会丢失保留字符结构的原文 path／query 读写属性。`UrlQuery` 仍是有独立 `add`／`remove`／`set` 值语义的不可变参数集合，不引入第二套 query 数据模型。

```scoop
val base = url {
    scheme = Some("https")
    host("bücher.example")
    path("/api")
    queryParameters(UrlQuery().add("q", Some("x+y")))
}
val item = base.copy {
    appendPathSegment("a/b")
    encodedFragment = Some("")
}
```

### 3.2 编码与参数语义

builder 分开提供接收原文与接收已编码组件的入口：`appendPathSegment` 按 UTF-8 编码单段，`appendEncodedPathSegment` 校验百分号格式但不二次编码；query 和 fragment 同理。原文单段中的 `/`、`?`、`#` 作为数据编码，不能被当成新结构；整体 `path` 操作则保留 `/` 作为路径分隔符。

`UrlQuery` 使用有序重复项，参数值为可选文本或字节，区分 `a`、`a=`、缺少 a；保留重复 key 的顺序。原始 query 无须符合键值形式，只有调用参数接口时才按明确的 `&` 与 `=` 规则解释。设置／删除参数和整体替换 encodedQuery 是不同操作。

参数操作返回新快照：`add` 在末尾追加，`remove` 删除所有同名项，`set` 删除所有同名项后在末尾追加新值；`getAll` 保留匹配项的原顺序。文本 getter 严格按 UTF-8 解码，任意字节可通过 `nameBytes`／`valueBytes` 访问。

通用百分号 codec 提供字节输入／输出和明确的 UTF-8 文本入口，解码结果不必是合法 UTF-8。`+` 在普通 URL query 中保持加号；只有 `FormUrlEncoded` 明确按表单规则将空格编码为加号、将加号编码为 `%2B`。表单编码与解析在 URL 库中复用，HTTP 库只负责 application/x-www-form-urlencoded 的媒体类型和消息 body。

转义的保留字符不会为了展示而解码后再序列化。`%2F` 不变成路径分隔符，`%26` 不变成参数分隔符。scheme 与网络 DNS host 规范化大小写；百分号 hex 输出统一大写。不会自动排序 query、合并重复项、删除空 query／fragment、折叠连续斜杠或进行文件系统路径规范化。

相对解析按标准移除真正的 `.`／`..` 路径段，`%2E` 是已编码数据，不作为点段。路径段处理保留 rootless 路径、空段、末尾斜杠及避免改变引用含义的前导点段；例如 `g:h/..` 得到 `g:`，`g:/.//x` 的消歧义点段保留。已构造且未改变的组件不在每次访问中重新完整解析；修改只检查新输入与组合后真正受影响的结构。没有 authority 时，组件构造产生的双斜杠前缀以 `/.` 消除歧义；相对路径首段含冒号时以 `./` 保持 path-noscheme 含义。相对解析直接复用已解析组件、host 的解释和合法性，不先序列化再重新解析两个引用；base 必须有 scheme。

`Url.Companion` 实现 `ValueEncoder<Url>` 与 `ValueDecoder<Url>`。编码写出 `toString()` 已保存的规范 ASCII URI，不重新解析、不拆成组件对象，也不使用面向展示的 IRI 或脱敏表示。解码只接受字符串并复用 `parseOrNone`：普通 URL 格式错误转换为当前 decoder path 的 DecodingException，后端运行错误继续传播。相对引用和非 HTTP scheme 同样可往返，不增加网络目标限制，不解析或访问引用的资源。userinfo、有序重复 query、缺失／空 query 与 fragment 按既有 URL 值语义保留。codec 不承诺保留输入的非规范拼写。

## 4. 资源名称与 HTTP 边界

Location 可以是绝对、相对、仅 query 或仅 fragment 的引用，均由 `resolve` 处理。重定向是否允许该 scheme、是否跨 origin、是否转发认证由 client 决定；URL 库只返回规范值。解析不读取环境变量或当前目录，不自动从缺少 scheme 的 `example.com` 猜成 HTTPS。

userinfo 能解析和显式序列化，但 HTTP client 不把它自动转成 Authorization；实际请求目标排除 userinfo，凭据通过显式认证配置提供。日志展示入口 `redacted()` 移除 userinfo，并按调用者指定参数名隐藏 query 值，不修改用于实际传输的 Url。

文件下载目标由调用者提供 Path。Content-Disposition 的文件名只是 HTTP 元数据，不能直接用 Url 或 server 文件名覆盖本地文件。URL 不承担文件系统来源审计、沙箱或路径权限检查。

## 5. 错误、交付与验证

`UrlParseException` 保存 component、输入 UTF-8 字节位置和说明；无法精确归属单字节的组合错误使用可选位置，不伪造 index。IDNA 失败作为 host 错误的明确原因保留；普通分配或其他语言运行错误不被 parseOrNone 吞掉。原 `UrlBackendException` 及 C 错误码映射退役。`Url.backendVersion` 返回 Scoop 实现及 RFC 基线说明。没有 DNS 名称是否存在的预检查。

本 Cone 按现有系统库构建路径发布各目标的普通 `.slib`，不再发布 liburiparser.a 或开发头文件。参考源码与采用的归属／许可沿既有 vendor 和许可流程保存；没有第二套运行后端、选择开关或兼容转发层。

所属 Cone 的 scoop.test 覆盖 RFC 3986 的正常／异常相对解析向量、Unicode host、A-label、IPv4／IPv6、显式默认端口、根点、空组件、有序重复 query、表单加号、百分号双重编码、非法 UTF-8、userinfo 和 CR／LF 注入。验证 parse／url／copy／resolve 的组合结果及与固定参考实现的定向交叉行为，并覆盖默认配置、执行一次、覆盖与追加顺序、异常传播和捕获 builder 后的快照独立性；不要求该 RFC profile 与浏览器容错结果一致。HTTP、client 与 charset 的受影响消费通过各自 scoop.test 验证；外部协议 fixture 按[迁移计划](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/DSL-MIGRATION.md#71-普通行为与组合)的已评估边界保留。

## 6. 依据

- [RFC 3986](https://www.rfc-editor.org/rfc/rfc3986.html)、[RFC 3987](https://www.rfc-editor.org/rfc/rfc3987.html)。
- [uriparser](https://uriparser.github.io/)、[1.0.2 发布](https://github.com/uriparser/uriparser/releases/tag/uriparser-1.0.2)。
- [独立 IDNA 规范](SCOOP-IDNA-SPEC.md)。
