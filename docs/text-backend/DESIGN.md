# Scoop text backend 迁移设计

设计日期：2026-12-05。实施开始：2026-12-06。本文描述实施采用的方案，完成项及实际验证见[实施记录](PROGRESS.md)；规范随每项迁移先行修订。

## 1. 方案

将现有 `sysroot/native/text_backend` 的运行时职责迁入 **普通 Scoop 库**。共享 Unicode 基础放入一个新的 `scoop.text.backend` Cone，字符集转换归 `scoop.charset`，IDNA 与 Punycode 归 `scoop.idna`。输入、输出和持久转换状态都使用普通 Scoop 类型，通过现有 `.slib` 编译、分发和链接。

编码以选定标准为准，不复现 encoding_rs 的实现细节或旧别名集合。遗留编码采用 **WHATWG Encoding 的映射和 codec 算法**；UTF、真正的 ASCII／Latin-1 按各自标准实现。Unicode 基线统一为 **18.0.0**。规则与数据的来源、生成方式、测试责任分别明确。

Unicode 18.0.0 已于 2026-09-16 正式发布，本次实施统一采用该版本的 UCD、IDNA、分段和列宽数据。[官方发布记录](https://www.unicode.org/releases/)

首版的文本算法用 Scoop 实现。已有 C runtime 和 `NativeByteBuffer` 继续提供分配、复制及 native 内存基础能力，**不新增文本算法的 C 依赖**。现有 FFI、数组、字符串、值类型与静态数据能力足以承接这些工作。

本设计的交付范围是现有编码、IDNA、NFC、大小写、分类、字素／词分段和终端宽度。图形段落、字体、HarfBuzz、Skia 和 regex 仍由各自库负责。

## 2. 现有职责和实际消费者

| 职责 | 迁移前实现 | 迁移位置 |
| --- | --- | --- |
| 名称、BOM、增量转换、严格／替换策略 | Rust 包装及 encoding_rs 0.8.42 | `scoop.charset` |
| 原始 Punycode | idna 1.1.0 的 RFC 3492 模块 | `scoop.idna` |
| UTS #46 域名处理 | macOS 系统 ICU；其他目标 idna／ICU4X | `scoop.idna`，调用共享 NFC／属性 |
| NFC、完整大小写、Alnum | macOS Core Foundation／ICU；其他目标 ICU4X | `scoop.text.backend` |
| 扩展字素及词典分词 | 所有目标 ICU4X 2.3.0 | `scoop.charset`，移植实际使用的规则和词典读取算法 |
| 单标量及完整文本列宽 | unicode-width 0.2.2，加显式模糊宽度规则 | `scoop.charset` |
| Linux 快捷键字符比较 | window C 调用 casefold 和 NFC 的旧 C ABI | window 的 Linux Scoop 适配，调用共享 Unicode 实现 |

源码入口：[共享 Unicode](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.text.backend)、[charset](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.charset)、[IDNA](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.idna)、[Linux 字符比较](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/platform/linux/shortcut_compare.scoop)。迁移前的 Rust／C 实现已退出工作树。

生产代码对旧 C ABI 的直接消费集中在上述库。`sysroot/native/text_backend/tests` 是旧 ABI 的专门测试，不构成继续保留该 ABI 的理由。

## 3. 标准和公开行为

### 3.1 编码 profile

遗留编码选 WHATWG 的原因是它同时给出映射表、解码器、编码器和状态恢复规则，适合当前 HTTP 文本等用途，也能直接转成 Scoop 实现。标准依据为 [Encoding Standard](https://encoding.spec.whatwg.org/)；本次调研对应 2026-11-20 更新、源码提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c`。首次实施将该提交的标准源码和配套索引一起固定为维护输入，后续随明确的数据升级更新。[配套源码和索引](https://github.com/whatwg/encoding/tree/7d2e3e08e11f57ba1b080390b490d53648c6f69c)

| 编码族 | 采用的定义 |
| --- | --- |
| UTF-8、UTF-16LE／BE、UTF-32LE／BE | Unicode 编码方案；拒绝代理项和超出 Unicode 标量范围的值 |
| UTF-16、UTF-32 | 相同编码方案，字节序由 BOM／显式选项决定 |
| US-ASCII | ASCII，严格拒绝高位字节 |
| ISO-8859-1 | 真正的 Latin-1，保留 C1 控制字符 |
| 遗留单字节编码 | WHATWG 对应索引与单字节 codec |
| GBK、GB18030、Big5、Shift_JIS、EUC-JP、ISO-2022-JP、EUC-KR | WHATWG 对应 codec 的完整规则 |

这里选择的是一个明确的遗留编码 profile；例如 GB18030 按 WHATWG 的定义，不同时承诺所有年代的国标变体。实现可参考已有成熟源码中的标准算法，但正确性依据是标准和配套数据，旧 Rust 后端不是结果判定器。

首批仍覆盖当前 43 种编码配置，以完成已有功能范围；这不要求保留当前 canonical 拼写及历史别名列表。遗留 canonical name 从选定的 `encodings.json` 生成。别名采用一张明确的小表，保留 ASCII、LATIN1、UTF8／UTF16／UTF32 及其明确端序拼写、CP1250～CP1258、CP866／CP874 等常用名称，不全量引入浏览器 labels。ASCII 解析为真正的 US-ASCII，LATIN1 解析为真正的 ISO-8859-1，通用 UTF-16／32 名称不隐式变成 little-endian。名称按 ASCII 大小写无关匹配，不任意删标点；表内冲突在生成时报告。`availableNames` 由同一声明表产生，未知名称正常报错，不按 locale 补全。

保留 `Charset` 的具名实例和 encode／decode／增量转换的用途。`name`、`backendVersion`、别名和原先依赖 encoding_rs 特例的测试按新定义调整。项目尚未发布，不增加兼容模式、旧后端选择开关或名称转发层。

### 3.2 数据错误、BOM 和进度

编码器／解码器的非法单元和重消费规则遵守所选标准。Scoop 的错误策略仍为 Strict 或 Replace：解码替换为 U+FFFD；编码时把不可表示字符替换为在同一个编码器中编码的 U+003F。后者是本库显式有损 API 的策略，不采用 HTML 数字字符引用处理器。

BOM 和字节序继续由已有 `CharsetDecodeOptions`／`CharsetEncodeOptions` 表达：显式字节序不被反向签名改变，签名只在开头按策略消费，流中间 U+FEFF 是数据，无字节序名称要求 BOM 或显式默认值。各 codec 不再各自猜测 BOM。

增量入口仍报告 Long 型 consumed／produced、NeedInput／NeedOutput／Finished。错误偏移表示原始输入流中失败单元的起点，不依赖分块。转换可以在报错前产生输出；一次性入口只在完整成功后交付结果。**保留这些 API 语义，不冻结旧 backend 在每次调用中恰好消费多少字节。**

### 3.3 Unicode 和 IDNA

NFC、大小写、属性、分段、列宽和 IDNA 的 Unicode 数据统一为 18.0.0，macOS 也使用随库交付的数据。`Idna.unicodeVersion` 和 `unicodeTerminalDataVersion()` 都报告这个基线，backend version 标明 Scoop 实现和相关规则／数据来源。此项改变现有 macOS 可随系统升级变化的政策，实施前须修订库规范。

IDNA 保留现有明确 profile：UTS #46 non-transitional、STD3、连字符、ContextJ、Bidi、DNS 长度检查，以及根点和单标签入口。原始 Punycode 仍是独立 RFC 3492 codec。分段的公开索引仍为 Unicode 标量索引，图形文本的 UTF-8 字节坐标不受本设计影响。

## 4. 代码组织和依赖

```mermaid
flowchart TD
    HTTP[HTTP / 文本消费者] --> Charset[scoop.charset]
    Readline[readline / 文本选择] --> Charset
    URL[URL / DNS 名处理] --> Idna[scoop.idna]
    Charset --> Shared[scoop.text.backend]
    Idna --> Shared
    Window[window Linux 字符比较] --> Shared
    Charset --> Platform[scoop.platform.memory]
    Shared --> Core[core / std]
```

新增 Cone 仅承载已有多个消费者共用的 Unicode 能力；编码和 IDNA 的业务类型留在所属 Cone。这样 IDNA 不必依赖 platform 或遗留编码／词典数据，也不需要再包装一层通用 text engine。

建议目录：

```text
sysroot/libraries/base/src/scoop.text.backend/
  Cone.toml
  src/unicode/           # Properties, NFC and full case mapping
  src/data/              # Embedded Unicode tables
  tests/
sysroot/libraries/base/src/scoop.charset/
  src/codec/             # Names, BOM, decoders, encoders and progress
  src/segment/           # Grapheme rules, word rules and dictionaries
  src/width/             # Scalar and contextual terminal widths
  src/data/              # Encoding, segmentation and width tables
sysroot/libraries/base/src/scoop.idna/
  src/punycode/          # RFC 3492
  src/uts46/             # Mapping, label checks and domain assembly
  src/data/              # UTS #46 mapping tables
sysroot/libraries/base/vendor/text_backend/
  encoding/ unicode/ punycode/ segmenter/ width/ idna/
sysroot/libraries/base/scripts/generate_text_data.py
```

共享 Cone 依赖 core 和 std；不依赖 charset、IDNA、platform、window 或图形库。charset 和 IDNA 分别增加对它的普通依赖。

跨 Cone 的必要函数和属性类型采用 `@DocHidden public`，位于 `scoop.text.backend` package。`internal` 不能用于跨 Cone 调用。共享入口限定为 NFC、root 大小写、full casefold、Alnum，以及 IDNA／分段实际需要的 typed 属性查询；不发布完整 UCD 查询系统或可配置 provider。实现细节和转换状态保持私有。

IDNA 同时需要 Bidi、Joining 和 CCC，使用 `UnicodeIdnaProperties` 值记录及一次属性页查询返回这三个字段。标签直接构造缓存字符与这些属性的扁平值数组，后续有效性、ContextJ 和 Bidi 检查复用该数组，不另建字符快照或复制列表。

## 5. 数据来源、生成和表示

### 5.1 维护输入

| 数据 | 固定输入 | 生成结果的归属 |
| --- | --- | --- |
| 编码名称、单／多字节映射及范围 | WHATWG 同一提交的 `encodings.json`、`index-*.txt` | charset |
| 规范分解、组合、CCC、大小写、Alnum、Bidi／Joining 属性 | [Unicode 18.0.0 UCD](https://www.unicode.org/Public/18.0.0/ucd/) | 共享 Unicode Cone |
| IDNA 状态及映射序列 | [Unicode 18.0.0 IDNA 数据](https://www.unicode.org/Public/18.0.0/idna/)的 `IdnaMappingTable.txt` | IDNA |
| 字素／词规则表及五份词典 | ICU4X 2.4.0 segmenter 源码与配套 Unicode 18 generated data | charset |
| 列宽及序列辅助表 | unicode-width 0.2.3 源码和 Unicode 18 数据，加同版本 East_Asian_Width | charset |

复用现有上游源码和许可。NFC、大小写和 IDNA 使用公开 UCD／IDNA 输入，不把 ICU4X 的通用 provider、数据加载及 locale 系统移植进来。字素／词规则和列宽则移植当前实际使用的算法，保留必要的数据结构和规则。

维护生成器用 Python，沿用仓库 scripts 工作流；目标运行时代码用 Scoop。生成器只转换这些固定数据文件。对于需要提取的 ICU4X／unicode-width generated 源码，只识别固定版本实际使用的字段及字面量，遇到格式变化明确失败；不建立 Rust 解析器，也不通过 Cargo 编译 exporter。生成后的数据随源码提交，普通构建不执行生成器、下载数据或访问网络。

生成器检查实际需要的格式、标量范围、表顺序、映射引用和分解循环；这些是数据转换的正确性检查。生成结果作为库内静态输入，不在启动或每次查询时重新验证整张表。

### 5.2 静态表示

大表通过已实现的 `includeBytes` 嵌入不可变 `Array<Byte>`。文件放在所属 Cone 内，符合[语言规范 §11.19](../specs/SCOOP-SPEC.md#1119-编译期输入-intrinsic)；不生成数十万条 Scoop 数组元素表达式，不在首次调用时创建完整可变表。

静态 byte 表声明为编译期常量。包含多个表引用的规则值在实际操作入口构造，不作为启动时初始化的全局对象持有；让已有的普通成员选择与链接删除未使用数据。编码、分段、列宽分别引用自身实际需要的常量，不为表选择建立新的发布或 DCE 管线。

码点属性采用二级页表，重复默认页在生成时共享。稀疏的一对多映射采用有序键、offset／length 和标量池；组合表按实际二元键查询。Hangul 分解／组合用标准公式。字典保留上游的压缩表示：ICU4X 2.4 的 `cjdict` 为 Char16 trie，缅甸、柬埔寨、老挝和泰语为字母表加 ZeroTrieSimpleAscii；避免展开成庞大的对象树。表的读取按明确字节序组装整数，不把任意 byte 地址强转成有对齐要求的整数指针。

各操作的数据分别嵌入，不建立持有全部数据的全局 singleton；IDNA 映射、词典和编码表分属各自库。先用真实 release 消费者检查现有成员选择和 image 登记实际保留了哪些静态数据，不承诺换成 Scoop 就自动减小最终文件，也不把新的通用 DCE 机制作为迁移前置条件。

ICU4X 2.4 配套 Unicode 18／CLDR 49，并更新了复杂文字分词及压缩词典。词典的实际数据量和最终文件大小在迁移后测量，不沿用旧版本体积结论。[ICU4X 2.4 发布说明](https://github.com/unicode-org/icu4x/releases/tag/icu%402.4.0)

## 6. Scoop 增量转换器

### 6.1 状态和输出

`CharsetTranscoder` 保留现有 public API 和串行使用约定，内部改为持有 Scoop `ConversionEngine`。decoder、encoder、待重消费字节、源单元偏移和待输出数据均属于该对象。stateful codec 使用显式状态类型，不用 native handle 或整数指针恢复 managed 对象。

| 状态／结果 | 必需内容 |
| --- | --- |
| AwaitingHeader | 选定源编码、BOM 策略和已接收的有限头字节 |
| Decoding | 已确定字节序的 decoder、encoder、全流 offset |
| Ending | 已接受 EOF，仍须处理尾部、待输出及编码器收尾 |
| Finished | 已完成，不接受后续非空输入 |
| Failed | 保存实际失败类别和原始流偏移，仅可关闭 |
| Closed | 不再持有转换状态 |
| decoder 输出 | 单标量、同源单元的一对标量、需要输入、结束或具体错误 |
| process 输出 | 完整进度，或携带 consumed／produced 的具体转换错误 |

BOM 决议完成后才构造带明确字节序的 decoder；必要状态随 variant 提供，不以缺少 decoder 的 Option 加后续 unwrap 保证正确性。一对标量用于标准允许的多标量映射，共用源单元 origin。

### 6.2 一次 process

1. 检查转换器状态及串行使用条件，借用 input 的可读前缀和 output 的可写前缀。
2. 先排出上次留下的编码字节；输出已满则返回 NeedOutput。
3. 推进 decoder，保留跨块的部分单元和标准要求重消费的字节。已经接收的字节只计入 consumed 一次，重消费使用原 offset。
4. 把产生的标量交给同一个 encoder。输出不足时保存编码结果的剩余部分；不能因为背压重复执行改变状态的编码操作。
5. 仅在本次输入全部接收后接受 `endInput`。处理残缺尾部，然后执行 encoder 的收尾；收尾字节全部交付后才为 Finished。
6. 归还两次 borrow 并按实际 consumed／produced 推进 buffer，再由公开入口返回状态或抛 `CharsetException`。

普通数据错误也归还已产生的输出和已接收的输入进度。借用失败或其他异常的清理沿 `try/finally`，不能残留 buffer borrow。输出容量为零仍表示 NeedOutput；暂时空输入不是 EOF。Finished 后空输入查询仍返回 Finished。

source origin 记录失败单元的起点，包含产生该标量前的状态转义。非法输入和明确 EOF 才暴露的残缺单元分别为 MalformedInput／IncompleteInput；不可表示输出使用对应源单元的 origin。Replace 按标准恢复状态并继续，不由上层跳过字节。

跨调用只保留有限部分单元、必要的 codec 状态和待输出；其上界由所支持的 codec 决定，不按完整流长度缓冲。不建立通用资源预算。一次性转换使用相同引擎和已有 builder，List 输入取得一次快照。

### 6.3 GC 和 close

纯 Scoop 循环保持 Managed 调用与现有 safepoint；不能因为做字节工作就整体标成 NoGC。普通数组、String 和 engine 引用由既有 GC 保存、重定位和写屏障处理。

`NativeByteBorrow` 的数据区是既有稳定 native 存储，借用期间可由 Scoop 读取／写入并经过正常 safepoint。指针只在本次调用的局部使用，不存入 engine；不对 String／managed 数组地址加对象布局偏移。字符串顺序扫描使用 iterator 或有界 UTF-8 字节读取，不能在循环中反复调用从头扫描的 `getCharAt`。

引擎没有 native owner，close 幂等地进入 Closed 并释放 managed 状态引用，保留现有禁止调用重叠的 busy 协调。无需为它新增 release hook；旧 `charsetFree(handle)` 和相关 release block 随 handle 一起移除。不可恢复分配失败遵守现有 runtime 合同，不新增异常捕获代理。

## 7. Unicode 算法

### 7.1 NFC、大小写和分类

NFC 执行规范分解、按 CCC 稳定重排和受组合阻挡／排除规则约束的组合，覆盖 Hangul。处理完整 String，组合段可跨输入位置延长；不能把任意流块分别规范化，也不能给组合段加任意长度截断。ASCII 和已确定无变化的段可以直接复制，但不修改已发布的 String。

性能路径使用 UCD `NFC_QC` 与 CCC 顺序判断已经规范化的完整 String，确认后直接复用；No／Maybe 或失序进入同一规范化算法。规范分解与 full casefold 的实际映射存在位随现有属性页生成，避免对无映射标量做二分查表。规范化缓冲使用缓存 Char／CCC 的扁平值数组，稳定重排后在原缓冲前缀组合并直接写入 StringBuilder。大小写与规范化扫描复用私有 UTF-8 标量解码，在既有字符串借用的作用域内读取，不发布额外的 UCD provider 或游标 API。

完整大小写使用 UnicodeData／SpecialCasing 的 root 规则，支持多标量展开及 Final_Sigma 上下文。casefold 使用默认非 Turkic 的 full folding，不用 lowercase 代替。Alnum 为 Alphabetic 或 Decimal_Number，与现有公开定义一致。

规范化只保留当前尚需排序／组合的规范段，复用同一个 Char／CCC 值缓冲，把确定的前缀写入 StringBuilder。新 CCC=0 标量到来时先完成当前段的稳定重排与组合；若剩余单个 starter 还能与新标量组合，则继续保留，包括 Hangul 和 UCD 的零 CCC 组合，否则才输出前段。连续 starter 的普通路径直接输出或覆写单个值槽。段按真实规范边界关闭，不按字节块或任意长度截断；完整输入的 NFC 行为保持。

标量结果使用 `String.fromChars`／StringBuilder 构造；已由 codec 保证合法的 UTF-8 可在局部 unsafe 边界使用既有 `String.fromUtf8Unchecked`，不再重复完整 UTF-8 校验。公共 String 输入已有合法 UTF-8 保证。内嵌 NUL 和 U+FEFF 仍是普通内容。

### 7.2 字素和词

字素移植 ICU4X 2.4.0 的规则及 Unicode 18 数据，覆盖 CRLF、Hangul、Extend／SpacingMark／Prepend、Indic conjunct、RI 配对和 emoji ZWJ 上下文。直接产出 scalar boundaries，包含 0 和末尾，空串为 `[0]`；不再构造输入字节数大小的边界位图后逐字符转回标量索引。

词分段保留 locale-independent dictionary profile：ICU4X 2.4 的 Unicode 18 UAX #29 状态机加 `cjdict`、`burmesedict`、`khmerdict`、`laodict`、`thaidict`。规则采用该版本的 V2 状态机数据与算法，不保留旧 V1 已知错误。移植实际字典遍历，包括候选匹配、回退、字素边界检查及两类状态一起回退的处理；不只移植词典数据。

Char16 和 ZeroTrie reader 仅为这五份固定词典服务，保持私有，不移植通用 provider 或字典装载接口。Char16 的补充平面标量转换为两次 code-unit 步骤；字节 trie 使用随字典交付的排序字母表。公共边界不能落在标量内部。需要回看时保存当前输入位置／规则状态，或一次取得该文本的字符数组；不把 UTF-16 索引泄露到公开 API，不每次回退从文本开头扫描。

同一复杂文字段只选择一次词典和字母表，候选匹配复用初始值游标；Char16 的值／终结判断共用同一节点读取。词典边界直接追加到词分段的已有值列表，避免逐段构造、复制边界数组。输入位置、词典状态与字素位置仍按同一匹配结果回退。

四种 byte 词典把同一文字段的标量一次映射为字母表 byte，候选匹配与回退复用编码结果。只有实际遇到这四种脚本时才为本次词分段分配一个扁平 `MutableArray<UByte>` 临时缓冲，复用于多个文字段；ASCII、CJ 和无词典的字素路径不分配该缓冲。未知或超出 ASCII 字母表的值仍按原规则产生未匹配结果。

返回词、空白、标点等全部片段；无词典匹配按所选算法的实际规则处理。readline 的路径／标识符选择策略仍由调用者叠加。

### 7.3 终端列宽

终端列宽没有一个能覆盖现有行为的统一 Unicode codec 标准。这里移植 unicode-width 0.2.3 的完整文本算法和数据，保留项目已经明确的宽度策略：控制字符含 NUL 为 -1、模糊宽度显式选择、少数符号可为 3，以及组合标记、变体、emoji、旗帜和文字合字的上下文宽度。

完整文本宽度按该算法维护序列状态，不能由逐标量或逐字素宽度相加替代。保留 East_Asian_Width=Ambiguous 底字的显式宽策略，不读取 locale。按实际需要做一次正向／反向扫描；初版需要反向访问时可一次取得字符数组，后续只按实测热点优化。字素分段和列宽是两项操作，不共用一个“簇必为两列”的近似规则。

后续优化使用一次 `String.withUtf8Bytes` 借用，在固定字节的作用域内反向解码并计算宽度，控制字符判断合入同一次扫描。查表数据用 `includeBytes` 常量，序列状态保持 `WidthInfo` 值类型，其命名状态使用整数常量；状态判断直接比较位字段，短操作显式内联。默认状态的 ASCII 直接累加，只有实际需要上下文或宽策略时才读取额外属性，每个标量至多读取一次。扫描与状态更新仍由 Scoop 完成。

完整扫描把五部分宽度数据拼成同一个静态 byte 表，由生成器输出各部分的逻辑偏移。字符串借用内再借用该表，GC-free 扫描核使用 `Ptr<Byte>` 读取固定数据，保留完整上下文算法；指针不离开两次借用的共同作用域。标量 API 继续用同一表的普通数组读取，两种读取共用宽度状态转换，避免为每个标量建立借用。表偏移是私有数据布局，不是 managed 对象偏移。

## 8. IDNA 和 Punycode

Punycode 使用 RFC 3492 的有限算法和显式整数溢出检查，普通输入／输出为 Scoop String 和标量 buffer。保留空串、纯 ASCII 分隔符以及原始 codec 的数据语义，格式错误不进入域名 profile 判断。只移植原始算法，不把 idna crate 的 facade 和配置系统一起搬入。

UTS #46 处理流程：

1. 按固定映射表处理 valid／mapped／ignored／deviation／disallowed 状态及 STD3 条件；non-transitional 不折掉 deviation 字符。
2. 执行 NFC，确定标签分隔和可选末尾根点；处理既有单个根分隔符的独立根域入口。
3. 对普通标签和解码的 A-label 执行相同有效性检查，包括开头组合标记、连字符、ContextJ 和 NFC 条件。A-label 必须能往返为规范的有效编码，不接受仅解码出 ASCII 的伪 A-label。
4. 从通过标签检查的 U-label 构造小写 A-label，检查每标签 63 字节和 DNS wire 长度 `1 + Σ(1 + labelBytes) <= 255`。尾点不作为额外普通标签计长。
5. 若域名中存在 RTL 标签，按 RFC 5893 检查整个域名各标签；检查末尾规则及 EN／AN 混用，不能只检查当前非 ASCII 标签。
6. 一次得到拥有独立生命周期的 ascii／unicode。`parse` 和单一表示入口共用这条转换逻辑。

映射对 ASCII 字母、数字、连字符和点使用与固定表一致的直接分支；全部为小写 LDH／点的输入已经完成映射和 NFC，可复用原 String，再进入同一标签检查。其他 ASCII 和 Unicode 仍走完整状态表，保留映射阶段的错误顺序与 NFC 后的 STD3 检查。结果和标签容器按已有输入长度预留容量，不改变标签及 DNS 长度规则。

不附加 ContextO、混淆检测或注册政策。非法域名是 `IdnaException`，OrNone 只转换正常格式失败。实际失败类别和已知标签索引用 typed 结果表达，没有 native 后端原码时 `code = None`；不复现 Rust 的内部错误数值或为了保留旧未知位置而丢弃已知位置。

## 9. C 边界和旧 ABI 的退出

charset、IDNA 和 Unicode 的普通 Scoop 调用直接传递 String／数组及 typed 结果，不再经过“借用 managed 输入 → native 分配结果 → 复制回 Scoop → 按生产者 free”的路径。旧 C 头、目标 archive、free 函数及 Rust allocator 包装在迁移完成后退出。

Linux 快捷键比较的生产入口本来就在 Scoop。按现有目标源码选择拆出 Linux 适配，直接比较共享 `NFC(casefold(text))` 结果，移除 Linux C 中对旧 backend 的调用及 native library 声明。其他目标的原生键盘标签和字符比较合同不因这次迁移改变。

没有实际需要从任意 C 调用全部新算法的消费者，因此不保留通用 C facade，也不增加反向回调来模拟旧 ABI。现有静态 C callback 的 NoGC 约束不能承载一般的 managed String 算法；没有必要为此扩展编译器导出或 runtime 挂接机制。

真正留下的 C 辅助是已有 runtime／platform 的内存基础能力。它们沿现有 FFI 和所有权合同工作，不保存新 engine 的 managed 指针。文本算法本身不新增原生句柄、线程、I/O 或 GCLeaf 标注。

## 10. 构建、分发和许可

维护流程先更新固定输入并显式生成数据，再按现有系统 Cone 依赖图编译共享库、charset、IDNA 及实际受影响消费者。正常应用消费预编译 `.slib`；没有文本专属的 Cargo、Rust target、LTO archive 或新链接入口。编译器本身仍是 Rust 项目，这与目标文本运行时的迁移是两件事。

新共享 Cone 纳入 base 组件和各适用目标的库清单，包括 iOS／HMOS 显式清单。更新 `scripts/prepare_sysroot.py`、`scripts/release.toml` 及对应打包、源码组件、许可测试的实际声明。删除文本的 `build_text_backends.py`／`build_rust_text.py` 准备入口和文档命令，不留过时转发脚本。公共目标元数据只清理失去全部实际消费者的字段，不顺带重构目标系统。

`sysroot/libraries/base/vendor/text_backend` 保留采用的标准数据、上游算法源码、来源版本及原许可／版权通知，去掉完整 Cargo vendor 构建闭包、Cargo.lock／packages.json 和无生产用途的 crate。Rust 工具链标准库通知只退出文本目标资源；编译器及其他 Rust 组件仍保留自身实际需要的许可。移植代码的上游通知不会因运行时代码变成 Scoop 而消失。

缓存沿现有更新规则：输入元数据未变化且所需输出存在时直接复用，判断先于数据读取、生成、复制、工具探测和链接准备。不校验命中产物的内容或生成过程，不增加另一套证明或恢复协议。

## 11. 验证责任

这次把算法移植到 Scoop 后，我们负责 **Scoop 算法和生成表的正确性**。现有规范中“不维护上游 Unicode 符合性测试”的边界不能用来免除这项责任；实施前应相应修订。测试限定在新实现及公开合同，避免扩展成跨库通用验证器。

| 范围 | 必要验证 |
| --- | --- |
| 编码和数据生成 | 所选标准的正／反向映射、非法单元及重消费；单字节表遍历全部 byte；多字节族覆盖各状态和范围边界；canonical name／显式别名表 |
| 增量转换 | 输入 1／2／3 byte 分块、输出 0／1 byte 和正常块；BOM、代理项、重消费、stateful 收尾、背压、严格／替换、分块独立的错误偏移 |
| NFC | Unicode 18 `NormalizationTest.txt` 的 NFC 关系，以及空串、NUL、Hangul 和长组合段 |
| 大小写与属性 | UCD 映射、full folding、Final_Sigma／Case_Ignorable、Alnum 的实际定义及多标量展开 |
| 字素／词 | 同版本 GraphemeBreakTest；WordBreakTest 验证基础规则，五份词典另测匹配／无匹配／回退／混合脚本；不把词典 tailoring 当成默认规则失败 |
| 列宽 | 移植算法涉及的序列状态、控制 sentinel、宽模糊底字、变体和各文字合字；不能仅保留 emoji 示例 |
| IDNA／Punycode | 同版本 IdnaTestV2 中适用选定 profile 的结果、RFC 向量、A-label、ContextJ、跨标签 Bidi、DNS 长度及局部根域合同 |
| GC 和资源 | managed 状态、结果和静态表经过移动／minor GC 后有效；process 归还 borrow；失败／close／重叠调用的已有合同 |
| 产物和链接 | 预编译新 Cone 的真实消费，实际 native 输入闭包不再含旧 text archive；覆盖普通链接及有需要的动态库／移动端链接 |

普通 API、算法和组合行为放在所属 Cone 的 `scoop.test` 测试中。官方数据可由现有编译期输入嵌入测试数据，按其明确格式执行相关关系，不自动联网。旧 C ABI 专测随旧 ABI 删除；只保留实际验证产物、链接、CLI 或 GC 契约所需的专测。

旧 encoding_rs 向量先区分通用 API／进度测试和实现特例。前者继续验证公开合同，后者按选定标准重写或删除；不把旧后端结果做成差分验收门槛。标准有不对称映射时验证实际定义，不要求任意字符往返相等。

普通测试使用 release。GC stress 只用于上述 GC 专测，profile 组合只用于确有需要的编译器／产物正确性专测。本次纯 Scoop 迁移按用户要求仅在本机 macOS ARM64 验证，不开展跨平台验收矩阵；各适用目标的普通库清单仍须更新，不能把未执行的目标记录为运行通过。

性能用编码流、NFC／casefold、词典分词、独立完整列宽、IDNA、Punycode 及 readline 完整宽度七类真实负载，分别记录时间、分配／峰值内存和最终文件大小。先避免每标量 String／临时数组分配、重复输入快照和 O(n²) 位置查询；不预设 SIMD、专属 runtime primitive 或 C 热点实现为第一版前置工作。原始日志留在仓库外。

## 12. 实施顺序和规范同步

| 阶段 | 交付和完成条件 |
| --- | --- |
| T0：规范与数据 | 修订 charset／IDNA／实现规范，固定选定输入、许可和生成方式；用当前静态数据能力完成代表性嵌入及 release 消费检查 |
| T1：基础编码 | 名称表、BOM、UTF／ASCII／Latin-1、Scoop 转换状态及 Punycode；真实普通消费者跑通 |
| T2：遗留编码 | 单字节及七类多字节 codec 全部按标准实现；现有编码范围、流式错误／背压／收尾闭合 |
| T3：共享 Unicode | 属性、NFC、完整大小写及 Alnum；charset 迁移相关入口并完成相应数据／算法测试 |
| T4：分段与宽度 | 字素、基础词规则、五份词典、完整文本列宽；readline 和实际文本选择通过相关测试 |
| T5：IDNA 与退出旧后端 | UTS #46 闭合，迁移 Linux 比较，删除旧 Rust／C facade 和目标 archive；更新各目标准备、打包、许可及受影响消费者 |

新转换器在 T1 先用所属 Cone 测试验证基础编码，T2 完成全部源／目标编码组合的实现后，整体切换公开增量及一次性转换入口。这样不为基础编码与遗留编码建立两条公开转换管线。Punycode、NFC 等独立操作可在完成必要测试后按项切换。不增加运行时可选后端或旧行为 profile。全部职责迁移是最终完成条件，不以剩余 Rust 仍能服务调用方作为结束。

实施首批的规范更新重点：

- [字符集规范 §1、§2、§2.1、§3](../specs/SCOOP-CHARSET-SPEC.md)：标准 profile、名称、Scoop 状态、统一 Unicode 数据和新的测试责任。
- [IDNA 规范 §1、§3、§5](../specs/SCOOP-IDNA-SPEC.md)：Scoop 算法、macOS 数据政策、typed 错误／结果和构建／许可。
- [实现规范 §2.8](../specs/SCOOP-IMPL-SPEC.md#28-程序链接与最终结果复用)：文本从目标 Rust native archive 改为普通系统 Cone；现有 `.slib` 和缓存合同不新增格式。
- [窗口规范](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-WINDOW-SPEC.md)及 Linux 说明：仅同步实际改变的字符比较适配和依赖声明。
- [编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)：同步受影响的名称／版本说明、声明注释、库示例、生成文档和维护命令。内部 kernel 的迁移不机械扩展公共 skill。

语言规范、runtime ABI 和编译器 stage 职责没有新增能力需求，保持现有合同。设计阶段不提前把这些计划改写为“已支持”或“已验证”。
