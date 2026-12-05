# Scoop IDNA 库规范

普通 Cone `scoop.idna` 依赖 core、std 和共享 Unicode 基础库 `scoop.text.backend`，为 URL 与 HTTP 域名处理提供国际化域名转换。URL 解析规则见[URL 库规范](SCOOP-URL-SPEC.md)。

## 1. 实现选择

全部目标使用普通 Scoop 实现 UTS #46 和 RFC 3492。UTS #46 固定采用 Unicode 18.0.0 的 `IdnaMappingTable.txt`，调用同版本共享 NFC、CCC、Bidi 与 Joining 属性。macOS 也不读取系统 ICU 数据；`Idna.unicodeVersion` 返回 `18.0.0`，`backendVersion` 标明 Scoop、UTS #46 和数据版本。

原始 Punycode 使用 64 位无符号 Bootstring 状态和显式溢出检查，不施加 DNS 标签长度或旧 idna 内部输入限制；其算法与 Unicode 字符分配版本无关。两个实现均使用 managed String、值类型及数组，不调用文本 native 归档、不分配或归还原生转换结果。

## 2. 转换合同

采用 UTS #46 non-transitional，启用 STD3、连字符、ContextJ、Bidi 和 DNS 长度检查。顺序为固定映射、NFC、标签拆分与 A-label 解码、标签有效性及 ContextJ、规范 A-label 和 DNS 长度、整个域名的 Bidi 检查，再构造 ASCII 与 Unicode 两种表示。ASCII 与已有 `xn--` 输入使用同一验证流程。

接受 UTS #46 允许的符号名称（如 `☃.example`），不另行执行 ContextO（如 `a·b.cat` 可接受），不按 NV8／XV8 标记额外拒绝字符。STD3 在 NFC 后的标签上检查，拒绝 ASCII 字母、数字与连字符之外的标签字符，包括内嵌 NUL、控制字符、下划线和空白；映射不得通过删除这些非法字符取得成功。

输入为 String，已有 core 的合法 UTF-8 保证。空域名、空中间标签、连续根点和开头根点报 IdnaException。末尾最多一个根点，转换后保留。原始输入恰为 `.`、U+3002、U+FF0E 或 U+FF61 时允许作为独立根域值；其他输入不能仅因映射后成为根点而绕过普通标签检查。URL／HTTP 另要求实际 host。

每标签不超过 63 字节，DNS wire name 长度 `1 + Σ(1 + labelBytes)` 不超过 255，均按最终规范 ASCII／A-label 结果计算；末尾根点不增加普通标签。单标签入口拒绝任何映射后的分隔符，其他有效性规则相同。

普通 U-label 与解码的 A-label 都必须是 NFC，不以 combining mark 开头，不在首尾或第三／第四位置包含禁止的连字符，且每个标量在映射表中为 valid 或 non-transitional deviation。开头 mark 按 General_Category 的 Mn／Mc／Me 判定，不能仅用非零 CCC 近似。

A-label payload 必须正确解码，至少含一个非 ASCII 标量，并能重新编码成输入的小写规范 A-label。解码后的标签不再次执行兼容或大小写映射来掩盖无效形式；不接受仅解码出 ASCII 的伪 A-label、非 NFC 或非规范数字表示。

ContextJ 按 RFC 5892 的 Joiner 条件执行：ZWJ 之前必须为 CCC=Virama；ZWNJ 之前为 Virama，或忽略 Joining_Type=Transparent 后，其左侧为 Left／Dual、右侧为 Right／Dual。若任何标签包含 Bidi R、AL 或 AN，按 RFC 5893 验证整个域名的所有标签，包含 ASCII 及已解码 A-label；执行首尾方向规则、允许类和 EN／AN 混用检查。

不提供 transitional 开关、IDNA2003、混淆检测或注册局政策。转换结果表示算法合法，不表示已注册或可解析。

## 3. 公共 API

| API | 结果 |
| --- | --- |
| `Idna.parse(domain): IdnaName` | 一次验证后返回规范 `ascii` 与 `unicode`，供传输及展示复用 |
| `Idna.toAscii(domain): String` | 小写 ASCII／A-label，保留可选末尾根点 |
| `Idna.toUnicode(domain): String` | 规范 U-label；与 ASCII 入口执行同样的 DNS 与有效性检查 |
| `Idna.toAsciiOrNone(domain)`／`toUnicodeOrNone(domain)` | 仅将普通域名验证失败转换成 None |
| `Idna.labelToAscii(label)`／`labelToUnicode(label)` | 单标签版本，拒绝分隔符，使用相同 profile |
| `Punycode.encode(text)`／`decode(text)` | RFC 3492 原始 codec，与域名验证分离 |

`IdnaName` 的构造归本库，两个字符串为普通不可变 Scoop 值，不持有 native 状态。单一表示入口共用同一次处理逻辑。标签内容、标量数组、ASCII 结果与方向标记采用值类型记录和扁平数组；已验证的标量数组复用于 ContextJ 和域名级 Bidi，不重新解码相同标签。

`IdnaException` 保存 operation、kind、可选 code、detail 和可选 labelIndex。Scoop 验证区分 InvalidLabel、InvalidAlabel、Disallowed、Context、Bidi 和 NameTooLong，并在掌握位置时提供零起始标签索引；不丢弃已知位置来复现旧后端的未知值。本实现的 code 为 None，不伪造 native 数值。Backend 不由普通格式失败产生，也不被 OrNone 吞掉。

原始 Punycode 不执行 IDNA 校验、映射、大小写折叠、标签拆分或 DNS 长度限制。空串往返，纯 ASCII 编码保留末尾分隔符；内嵌 NUL 和标点属于数据。解码接受 ASCII 大小写数字符号，basic 前缀保留大小写；没有 basic 前缀的开头连字符不当作可跳过的分隔符。非法整数序列、64 位状态溢出和非 Unicode 标量报 InvalidLabel，code 和 labelIndex 为 None。

库不保存输入指针，不创建线程或执行 I/O，不为标量工作增加 NoGC／GCLeaf。普通验证失败为 Scoop 异常，不可恢复分配失败沿既有 runtime 合同，不增加 Rust allocator、panic 代理或通用预算。

## 4. DNS、URL 与 TLS 的使用

URL 从已解析的 host 组件调用 IDNA；百分号解码与 IP 识别属于 URL。TLS 接收已验证的 ASCII／A-label DNS 名或 IP，不从展示文本重算。Cookie 域使用同一 A-label，公共后缀判断由 HTTP 策略数据承担。

通用 DNS 的 OsString 接口保留原始名称语义，网络 client 显式传入规范名称。`_service._tcp` 等服务发现名不属于本库的 hostname profile。

## 5. 构建与验收

维护者固定本地标准输入及原许可，用 Python 转换映射、标量池和 mark 属性为静态字节表，再经既有 includeBytes 与普通 `.slib` 构建交付。普通应用不运行生成器、Cargo 或文本工具链，不链接 IDNA 的 Rust／ICU 静态归档。共享 Unicode Cone 及各目标库清单遵守[实现规范 §2.8](SCOOP-IMPL-SPEC.md#28-程序链接与最终结果复用)，不新增产物格式或 runtime ABI。

Unicode 数据采用 Unicode-3.0，Punycode 参考源码保留 MIT／Apache-2.0 通知。源输入、使用版本、转换格式及许可随库源码保留；不保留无生产用途的 Cargo vendor 闭包。

公开行为在所属 Cone 的 scoop.test 中验证。域名测试使用 Unicode 18 IdnaTestV2 的 non-transitional／STD3／hyphen／ContextJ／Bidi／DNS 长度 profile：跳过 core String 无法表示的未配对 surrogate，按本库明确根域及尾根点合同处理 DNS 状态，ASCII 与 Unicode 共用较严格的 ASCII 长度检查。另测真实标签边界、NFC、A-label 规范往返、细分错误及标签索引、域名级 Bidi、结果经过移动／minor GC 后有效和普通并发消费。

本次纯 Scoop 迁移只在本机验证，预编译 IDNA、URL 与实际相关消费者使用同一工具链。旧 C ABI 专测随 ABI 退出，不把普通 API 覆盖复制为 fixture 或扩大无关消费者矩阵。

## 6. 依据

- [Unicode 18 UTS #46 数据](https://www.unicode.org/Public/18.0.0/idna/)。
- [UTS #46](https://www.unicode.org/reports/tr46/)、[RFC 3492](https://www.rfc-editor.org/rfc/rfc3492.html)、[RFC 5892](https://www.rfc-editor.org/rfc/rfc5892.html)、[RFC 5893](https://www.rfc-editor.org/rfc/rfc5893.html)。
