# Scoop 字符集库规范

wasm32 GC 的图形文本子集仅提供 `graphemeBoundaries` 和 `unicodeCasefold` 所需的共享逻辑及 Unicode 数据，不选入平台内存与流式转码。

普通 Cone `scoop.charset` 提供字符集识别、内存转换、增量转换和 NFC 规范化。HTTP 文本、字段参数和认证凭据使用这些能力。公共依赖为 core、std、platform 和共享 Unicode 基础库 `scoop.text.backend`。

## 1. 后端与范围

编码识别、BOM 和全部 43 种编码的增量转换由普通 Scoop 代码实现。遗留编码固定采用 WHATWG Encoding 提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c` 的索引及 codec 算法；UTF-8／16／32、真正的 ASCII／Latin-1 按 Unicode 与相应编码标准实现。各目标消费相同的普通 `.slib`，不调用系统 iconv、进程 locale 或 Rust 编码库。实际全集、显式别名及非对称映射见 [ENCODINGS.md](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/ENCODINGS.md)。标准输入和许可随源码保留，维护用 Python 生成静态字节表，普通构建不执行生成器。

支持 UTF-8、US-ASCII、ISO-8859-1、Windows-1252、UTF-16LE／BE、UTF-32LE／BE、GB18030、GBK、Big5、Shift_JIS、EUC-JP 和 ISO-2022-JP。GB18030 为 WHATWG 定义的带网页兼容差异的 2022 映射，不提供年份别名。GBK 解码兼容四字节 GB18030，编码限 GBK；Big5 可解码为一对标量；Shift_JIS、EUC-KR 包含标准所选的厂商扩展；EUC-JP 解码支持 JIS X 0212，编码不输出该集合。CP1258 不隐式分解或规范化。严格转换拒绝该标准中的非法输入／不可表示字符，不额外承诺一一映射或旧后端的实现特例。

NFC、完整大小写和字符分类使用普通 Scoop 共享 Unicode 基础库及固定 Unicode 18.0.0 数据，macOS 也不读取系统 Unicode 数据。这些入口的实现及交付合同见[共享 Unicode 基础库规范](SCOOP-TEXT-BACKEND-SPEC.md)。分段和列宽也使用 Scoop 算法及同版本静态数据，整体迁移见[设计](../text-backend/DESIGN.md)。此库不改变 core String 的 UTF-8 表示，也不把这些依赖加入仅依赖 core 的 `scoop.std`。语言检测、浏览器编码猜测与完整国际化服务不属于本库。

## 2. 公共合同

`Charset` 为不可变配置，提供常见编码的具名实例和 `forName`／`forNameOrNone`。普通未知名称抛 UnsupportedCharsetException，OrNone 仅转换这一正常查找失败。`decode(data: List<Byte>): String` 与 `encode(text: String): Array<Byte>` 返回独立快照，默认严格处理非法序列或不能表示的字符。

名称解析采用 ASCII 大小写无关的显式名称表，拒绝空名、前后空白、`CHAR`／`WCHAR_T`、宿主内部／交换字节序名称及转换后缀。`availableNames` 列出 canonical name 和明确接受的别名；`backendVersion` 标明 Scoop 实现及所选 WHATWG 提交。别名解析后以 canonical name 比较和 hash，不通过 locale 补全名称，不采用浏览器把 ASCII／Latin-1 标签映射为 Windows-1252 的规则。

除后端名称外，显式补充不带连字符的 UTF8、UTF16、UTF16LE、UTF16BE、UTF32、UTF32LE、UTF32BE，分别映射到对应 UTF 标准名称；这些别名也包含在 availableNames 中。大小写规则相同，不进行任意删标点或模糊匹配。

显式有损入口名为 `decodeLossy`／`encodeLossy`：解码使用 U+FFFD，编码使用能在目标编码中表示的 `?`；不启用隐式 transliteration 或静默丢弃。状态编码的 shift 状态与错误恢复由转换器管理，调用者不能跳过字节并假定剩余状态仍然有效。

显式字节序的 UTF-16／32 不以 BOM 改变已经指定的字节序。BOM 是否作为签名消费由配置表达；默认仅消费与所选编码一致的开头签名，冲突时报错，不在流中间删除 U+FEFF。无明确字节序的名称须给出 BOM 或显式默认字节序，不取宿主字节序。

`CharsetDecodeOptions` 提供 `bom`（Consume／Preserve／Require）和可选 `defaultByteOrder`；Preserve 将匹配的签名作为 U+FEFF 数据保留，Require 在缺少签名时失败。无字节序的 UTF-16／32 优先采用输入签名，无签名时才使用显式默认值。显式字节序与反向签名冲突在所有模式下失败。非 Unicode 签名编码不能使用 Require。

`CharsetEncodeOptions` 提供 `emitBom` 和可选 `byteOrder`。无字节序的 UTF-16／32 编码必须选择字节序；其他明确编码不得被此选项悄悄改变。emitBom 只对 UTF-8／16／32 有意义。encode 的 String 输入始终按数据保留开头 U+FEFF，只有显式 emitBom 才另写签名。

`CharsetTranscoder(source, destination, options)` 为 Closeable 的增量引擎；process 使用 NativeByteBuffer 的实际可读／可写前缀，报告 consumed、produced、NeedInput／NeedOutput／Finished。endInput 明确输入结束，保留跨块的部分多字节序列和状态编码状态；严格模式的残缺尾部在结束时失败。所有计数为 Long，NativeByteBorrow 在本次同步步骤后结束。

`CharsetTranscodeOptions` 分别保存上述 decode／encode 选项，以及 malformedInput／unmappableOutput 的 Strict 或 Replace 策略。增量 `process(input, output, endInput = false)` 推进两个 buffer 的实际位置；endInput 只在本次提供的输入全部接收后生效，未消费完时后续调用继续携带 true。Finished 后允许空输入查询完成状态，不能继续追加数据。转换错误后只允许 close；close 幂等，资源最终释放不冒充成功 finish。

Scoop 引擎以 struct／enum 保存 decoder、encoder、有限的重消费字节和待输出单元，不保留 native handle 或跨调用指针。Big5 的一对标量关联到同一源单元。源错误按标准恢复 decoder 状态及重消费队列，Replace 输出 U+FFFD；不可表示输出在同一个编码器中编码 U+003F，不使用 HTML 字符引用。明确 EOF 的残缺尾部为 IncompleteInput，其余非法编码单元为 MalformedInput。不可表示字符的偏移指向对应源单元起点，包括该单元之前尚未产生字符的状态转义；重消费保留原始偏移，偏移不因分块变化。数据错误先提交实际 consumed／produced 并归还 borrow，再抛异常；Scoop 算法的失败不伪造 native backendCode。

处理空输入与暂时无输入不等于 EOF，输出空间不足不等于格式错误。数据错误保存原始输入流中的字节偏移，不把每块起点当成零。`CharsetException` 保存操作、源／目标编码、kind、offset 和后端原因。输入有错误时可能已有输出，增量入口不提供回滚；一次性转换只在完整成功后交付结果。

引擎串行使用，不执行 I/O。HTTP 等流适配逐块调用它即可保持同步／异步流的相同编码语义，不得在上层另写 GBK、UTF-16 等 decoder。只需要现有 UTF-8 能力的库继续使用 core 的公开入口，无须重复引入转换实现。

`normalizeNfc(text: String): String` 对完整 String 执行 Unicode NFC，返回不借用 native 存储的不可变 String，内容未变时允许复用输入。规范分解、组合顺序、组合排除和 Hangul 组合由共享 Scoop 实现处理；不做兼容性折叠、大小写映射、空白删除或 BOM 消费。空字符串、内嵌 NUL 与 U+FEFF 都是普通文本。各次调用没有共享可变状态，不分配或释放后端原生输出；不可恢复分配失败沿现有 runtime 合同。它不对任意流分块分别规范化，因为组合字符可以跨块关联；调用者明确提供完整文本。

### 2.1 Unicode 分段、宽度与大小写

所有目标的扩展字素／词分段移植 ICU4X `icu_segmenter` 2.4.0 的 V2 状态机与字典算法，单标量与完整文本列宽移植 unicode-width 0.2.3；均使用普通 Scoop 值类型、数组和固定 Unicode 18.0.0 静态数据，不随宿主系统升级改变。`unicodeTerminalDataVersion()` 返回共用的数据版本 `18.0.0`。大小写、字符分类和 NFC 也使用普通 Scoop 实现及同版本数据。
`graphemeBoundaries(text)` 返回扩展字素簇边界的 Unicode 标量索引（含 0 和末尾，
空串返回 [0]），`graphemes(text)` 返回各簇的独立 String 数组；不使用缺少上下文的
逐字符 break 判断。算法直接遍历值类型字符数组并产出标量索引，不先构造 UTF-8 字节边界位图。
`wordBoundaries(text): Array<Long>` 使用相同的标量索引与空串约定，返回包括词、空白、标点等所有片段的边界，不筛掉非词片段。所有目标采用固定 ICU4X 2.4.0 的 `cjdict`、`burmesedict`、`khmerdict`、`laodict`、`thaidict` 数据，不依赖字体、窗口、排版或进程 locale。CJ 保留 Char16 trie，其他四份字典保留字母表和压缩字节 trie，读取器仅服务这些固定数据。候选匹配必须落在字素边界，回退同时恢复输入与字素位置；无匹配按该算法延伸至字素末尾。调用者可以据这些边界实现选择，再明确合并路径／标识符等自定义词字符；本接口不隐含这些应用规则。`unicodeTerminalDataVersion()` 的分段版本也适用于此接口。
`unicodeScalarWidth(character, ambiguousAsWide = false)` 使用 unicode-width 的单标量宽度；
`ambiguousAsWide` 显式选择东亚模糊宽度为窄或宽，不读取进程 locale。宽策略也包括希腊字母、重音字母及修饰符号等 East_Asian_Width=Ambiguous 的可显示底字；使用固定 Unicode 18 East_Asian_Width 属性补齐上游 CJK 模式对 Letter／Modifier_Symbol 的窄宽特例。组合标记保持零宽，完整 emoji／变体序列仍使用上下文宽度。控制字符（包括 NUL）返回 -1，
组合字符通常为 0，东亚宽字符为 2，少数上游定义的宽符号可为 3（例如 U+17D8）；不把返回值限制在 0..2。
`unicodeTextWidth(text, ambiguousAsWide = false): Long` 对完整文本使用相同宽度数据和策略，处理组合标记、
VS15/VS16、ZWJ emoji、旗帜和其他上下文宽度规则；不能以逐标量宽度相加替代。空串返回 0，包含 NUL 或
控制字符返回 -1，不解释终端控制序列、tab stop 或换行；窗口宽度、裁切、换行及无底字组合标记仍由调用者处理。
各次操作没有共享可变状态，不保留跨调用的输入指针。
`isUnicodeAlphanumeric` 明确定义为 UCD Alphabetic 或 Decimal_Number，
包括具有 Alphabetic 属性的组合符号；这取代原 GNU ISO C 分类，非十进制且非 Alphabetic
的数字符号（例如 ²、½）不属于该集合。
`unicodeLowercase/unicodeUppercase` 使用完整字符串上下文及与用户 locale 无关的根语言规则，允许一个标量
展开为多个标量，保留希腊词尾 sigma 等上下文规则；`unicodeCasefold` 使用默认的非 Turkic
完整折叠。空串和内嵌 NUL 是普通数据，大小写映射结果使用普通 Scoop String，
不可恢复 OOM 遵守 NFC 的边界。终端序列与字素簇显示策略属于 readline，
不改变 core String 的标量索引语义。

## 3. HTTP 使用与验收

Content-Type 参数解析属于 HTTP；HTTP client 根据显式 charset、调用方选择和协议规定选择 Charset。本库不猜测媒体类型。JSON 的网络表示采用 UTF-8，SSE 采用其规定的 UTF-8；HTTP 历史字段的原始字节不被整体当成 UTF-8 解码。

Basic／Digest 在选择 UTF-8 凭据时按 RFC 7617／7616 调用 normalizeNfc，再编码和计算凭据；字段语法、凭据选择和摘要分别保留在 HTTP、client 和 crypto。

编码测试验证全部单字节表、多字节状态和范围边界，以及 BOM、跨块重消费、增量状态、输出背压和分块独立的错误偏移。Unicode 算法使用同版本 NFC、CaseFolding、GraphemeBreakTest、WordBreakTest 及字典匹配／回退用例验证；列宽覆盖实际序列状态、模糊宽度、控制 sentinel 和各文字合字。readline 验证实际编辑行为。本次迁移仅进行本地 Scoop 消费与链接验证；已有直接消费者结果按变更范围复用，不扩展无关 HTTP client 组合测试。

依据：[WHATWG Encoding](https://encoding.spec.whatwg.org/)、[Unicode 18](https://www.unicode.org/versions/Unicode18.0.0/)、[UAX #15](https://www.unicode.org/reports/tr15/)、[RFC 8187](https://www.rfc-editor.org/rfc/rfc8187.html)、[RFC 7616](https://www.rfc-editor.org/rfc/rfc7616.html)、[RFC 7617](https://www.rfc-editor.org/rfc/rfc7617.html)。
