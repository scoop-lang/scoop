# Scoop text backend 实施记录

开始日期：2026-12-06。工作分支：`codex/text-backend-scoop`。目标方案见[设计](DESIGN.md)。实现按大项完整后进行格式化、静态检查和必要本地验证；每项完成提交并推送，再合入 `origin/main`。编译器或底层库缺口单独分支、PR 和合并后更新工具链。

Unicode 基线按用户后续要求升级为 18.0.0，配套分段来源 ICU4X 2.4.0、列宽来源 unicode-width 0.2.3；不会把版本字符串升级而继续使用旧数据。

## 当前进度

- 共享 Unicode：已完成固定 Unicode 18 数据、NFC、完整 root 大小写／casefold、Alnum、CCC 及 Bidi／Joining typed 属性，并迁移 charset 的对应调用。
- 原始 Punycode：Scoop RFC 3492 codec 已实现并通过本地验证。
- 编码：全部 43 个 canonical name 的标准 codec、BOM、增量调度和公开入口已迁入 Scoop。
- 分段／列宽：Unicode 18 的字素、五份字典词分段和完整上下文列宽已迁入 Scoop。
- IDNA 域名：Unicode 18 的 UTS #46、ContextJ、域名级 Bidi 和 DNS 长度已迁入 Scoop。
- 窗口 Linux 比较和旧后端退出：已完成；维护、打包、许可、真实消费与本地测量闭合。

## 第一项：共享 Unicode

普通 `scoop.text.backend` Cone 无文本 native 依赖，静态表合计 302,016 字节。生成器读取固定 UCD 本地文件，采用规范分解展开、组合排除、root SpecialCasing／full folding 和 UCD 默认属性；原始数据与许可一并保存。NFC 复用 std 稳定排序，只重排需要排序的 nonstarter 段。

本地 release 验证：生成器 6 项单测、共享库 5 项测试、charset 21 项原有测试全部通过。共享库包括完整 Unicode 18 NFC 语料的 20,171 条向量／100,855 个关系、1,606 条 C／F 完整折叠映射和必要上下文／属性测试。移动加 minor GC 的长组合段定向测试 1／1 通过。共享库和 charset 的生产 `.slib` 已构建，charset 的静态检查及执行真实消费新预编译共享库。

开发 sysroot 位于仓库外的 `scoop-work/text-backend-scoop/sysroot`，复用当前安装的预编译系统资源，仅发布本次更新的库；没有重复复制或重建完整 sysroot。编码、分段、列宽和 IDNA 此时仍使用旧后端，其数据版本按各自当前入口报告；没有提前声称整体已升级完成。

## 第二项：原始 Punycode

RFC 3492 编码／解码及数字自适应、basic 分隔和溢出检查已迁入 Scoop，公开 Punycode 调用不再进入 native 分配／复制／释放路径。使用 64 位无符号状态，覆盖补充平面和超过旧 32 位 delta 的合法 raw 输入；域名长度规则仍属于 IDNA。上游原算法及许可作为维护参考保存。

IDNA Cone 的本地 release 13／13 测试通过，包括原有域名与消费者回归及新增 raw codec 边界／64 位用例。移动加 minor GC 的 raw codec 定向测试 1／1 通过。生产 `.slib` 已构建；域名转换与其原生后端继续留待后续迁移。

## 第三项：全部编码与增量转换

UTF、真正的 ASCII／Latin-1、27 种单字节编码及七种多字节配置已统一迁入 Scoop。遗留编码固定使用 WHATWG Encoding 提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c` 的索引和算法，名称采用明确的 ASCII 别名表，不维持 encoding_rs 的历史标签行为。静态编码表合计 956,132 字节，普通构建不运行生成器或 Rust 工具。

decoder、encoder、BOM 头、重消费字节、单／双标量及待输出字节均使用值类型；`CharsetTranscoder` 只保留普通 Scoop 状态，不保留 native handle 或跨调用指针。严格错误先推进实际 buffer 位置并归还 borrow，再抛结构化异常；Replace 通过相同 encoder 写出问号，保持 ISO 状态。

本地 release 静态检查、生成器 8 项单测及 charset 29／29 项测试通过。新增覆盖全部单字节表、高位未定义 byte、UTF 标量边界和最大子段恢复、GB 范围／兼容映射、Big5 双标量及第二标量的源偏移、日文反向集合、ISO 转义／重复切换、短块／背压和失败进度。移动加 minor GC 的 pending 输出与跨块状态测试 1／1 通过。生产 `.slib` 已构建并发布到开发 sysroot；URL 预编译消费者随前一项 IDNA 指纹更新，复用本地缓存的同版本 uriparser 头文件。

## 第四项：分段与完整终端列宽

移植 ICU4X 2.4 的 V2 字素／词状态机、五份字典与匹配／回退算法，以及 unicode-width 0.2.3 的完整反向扫描。固定数据全部为 Unicode 18，`unicodeTerminalDataVersion()` 同步报告 18.0.0。规则直接返回标量索引，字典和宽度状态使用值类型；graphemes 取得一次字符快照，避免每段从头扫描原字符串。

CJ 保留 Char16 trie，其他四份字典保留上游的 ZeroTrieSimpleAscii 和排序字母表，未展开为对象树。候选回退同时恢复字符与字素位置；字典前缀在 EOF 仍返回最后边界。分段表与字典共 3,198,829 字节，列宽表／属性 42,112 字节。生成器只读取固定字面量及原始 UCD，不编译 Rust exporter。

本地静态检查、生成器 10 项单测及 charset 36／36 项 release 测试通过。覆盖 Unicode 18 的 853 条 GraphemeBreakTest、1,944 条 WordBreakTest、ICU4X 99 条字典语料、回退／无匹配／前缀及补充平面、216 条上游列宽向量和 3,963 条完整 emoji。移动加 minor GC 的字典回退与终端前缀测试 1／1 通过。charset 已移除全部文本 native 依赖并构建生产 `.slib`；readline 本地消费这一预编译产物，40 项 release 测试通过（包含真实 PTY 编辑、模式恢复及挂起／恢复），0 失败；6 个由 PTY 父测试启动的子测试在顶层标记 ignored。其静态检查与生产 `.slib` 构建通过。

## 第五项：UTS #46 域名

域名处理已统一为普通 Scoop／Unicode 18。固定映射和标量池共 225,804 字节，4007 个独立映射；使用共享 NFC、CCC、Bidi／Joining 属性。STD3 在 NFC 后验证，允许等号与 overlay 规范组合为 UTS #46 合法符号。A-label 解码、NFC、规范往返、ContextJ 与整个域名的 Bidi 都保留实际错误类别及已知标签索引。

标签与标量记录使用值类型数组；同一验证后的标量属性复用于 ContextJ 与 Bidi，普通 NFC 标签不重复规范化。一次处理生成 ASCII／Unicode 两种表示，IDNA 不再有 native handle、输出分配／释放或文本 archive 声明。

生成器 12 项单测、IDNA 17／17 项 release 测试通过，覆盖 6,394 条 Unicode 18 IdnaTestV2，跳过 2 条 core String 不能表示的未配对 surrogate；根域及尾根点采用既定 DNS wire 长度合同。移动加 minor GC 的标签数组与双结果测试 1／1 通过。生产 `.slib` 已构建，URL 消费新预编译 IDNA 的静态检查和 22／22 项测试通过。

## 第六项：窗口比较、退出与最终验证

Linux 快捷键字符比较改为共享的完整 casefold 后 NFC；状态和字符快照继续使用普通值类型数组。原平台 C 比较适配按 source 条件保留于其他平台，Linux 不再调用文本 C ABI。旧 Rust package、C facade／头文件、构建入口和完整 Cargo vendor 闭包均已删除。base 构建、库／源码组件和许可收集只交付普通文本 Cone、生成表及实际采用的来源；编译器本身的 Rust 依赖与通知继续正常交付。

本地窗口完整静态检查通过，现有快捷键测试 1／1 通过。Linux 的真实 Scoop 比较源码与所属测试在临时普通 Cone 中本地编译执行，1／1 通过；此项不需要 GTK 或 Linux 运行环境，也不作为 Linux 窗口后端的跨平台验收。维护和打包脚本共 42 项本地测试中 39 通过、3 项按平台跳过；生成器 12 项通过。采用的九组来源许可均实际存在并进入收集。

测量发现 readline 的 ANSI 样式扫描反复通过标量索引从头读取字符串。现改为一次 `Array<Char>` 快照、顺序索引及 builder 追加，避免逐样式 `String.slice`。既有渲染行为保持，补充平面、组合字符、样式尾部及非法样式的回归与原控制字符／换行测试 2／2 通过；静态检查和生产 `.slib` 构建通过。

四个基准及最后的组合应用均真实消费新的预编译 `.slib`。组合应用覆盖 IDNA／URL、Punycode、GB18030、完整列宽和 readline，运行通过并报告 18.0.0。五个 release executable 的定义符号均无旧文本 C 导出或 Rust runtime 导出；五次捕获的真实 native 链接参数无旧 text archive。开发 sysroot 中原 archive 仍存在，验证没有通过隐藏输入或工具实现。

### 本地性能与体积

[基准源码和运行说明](../../tests/benchmarks/text/README.md)。同一套本地 release 工具链，每项三个独立进程，时间取中位数；分配是计时区间的 GC 字节，RSS 是进程峰值的三次最大值。输入和预先复用的 native buffer 在计时前准备，结果分配与转换器仍计入测量。文件大小为实际链接后的 executable，不是数据表总和。

| 工作负载 | 每次输入字节 × 次数 | 时间中位数 | GC 分配 | 峰值 RSS | executable |
| --- | ---: | ---: | ---: | ---: | ---: |
| GB18030 → UTF-8 增量流 | 27,648 × 128 | 58.60 ms | 0.21 MiB | 4.80 MiB | 5.07 MiB |
| 完整 casefold 后 NFC | 4,608 × 512 | 192.74 ms | 34.84 MiB | 5.53 MiB | 0.82 MiB |
| 五字典混合文字分词 | 10,944 × 128 | 45.64 ms | 45.81 MiB | 8.27 MiB | 4.96 MiB |
| 完整列宽加 readline viewport | 4,864 × 256 | 85.04 ms | 110.17 MiB | 25.61 MiB | 5.23 MiB |

编码流输入吞吐约 57.6 MiB/s，整批仅 0.21 MiB GC 分配，转换器没有逐标量对象分配。同一 readline 负载的 256 次渲染由线性扫描改动前的 4,361.19 ms 降至 85.04 ms，约 51 倍；这是消费方扫描改动的本地对照，不是与旧 Rust 后端的总体比较。

共享 Unicode 单独消费约 0.82 MiB；字符集消费者当前仍保留该 Cone 的完整静态表，成品约 5 MiB。没有假定迁入 Scoop 自动消除所有未调用表，也没有为此次迁移新增通用 DCE 或 runtime primitive。原始测量、链接记录和构建日志位于仓库外 `scoop-work/text-backend-scoop`，这里只保留范围与结果。

## 与原 Rust 后端的本地对照

2026-12-06 补测。基线采用本地仍保留的 `0.0.0-dev.local.20261204210013161748` 安装资源：encoding_rs 0.8.42、`scoop_text_backend 0.1.0; Apple ICU`，IDNA／分段／列宽报告 Unicode 17.0.0。新版本为当前 Scoop／Unicode 18 实现。两版使用同一 Scoop 编译器、相同 core／std／platform 与同一份 runtime，均为本机 ARM64 release；旧 archive 直接复用，不为比较重新构建 Rust。

每个程序先执行一次相同操作预热，再执行固定批量；五轮交替先后顺序、各自新进程，报告时间中位数。没有在测量时并行构建或并行跑其他基准。Unicode 组合对照改用两版都存在的 `scoop.charset.unicodeCasefold` 与 `normalizeNfc`，因此此项的程序大小包含 charset Cone，与上节单独消费共享 Unicode 的 0.82 MiB 不是相同依赖集合。

原 macOS NFC／大小写及 IDNA 使用系统 ICU／Core Foundation，因此这里比较的是原后端的实际集成路径，不代表其他平台纯 Rust ICU4X 的结果。Unicode 17 → 18 也包含数据和规则演进，不把结果归为单纯语言差异。

| 工作负载 | 每轮输入字节 × 次数 | 原后端 | Scoop 后端 | 新／旧耗时 |
| --- | ---: | ---: | ---: | ---: |
| GB18030 → UTF-8 增量流 | 27,648 × 128 | 57.96 ms | 58.70 ms | 1.013 |
| 完整 casefold 后 NFC | 4,608 × 512 | 54.25 ms | 199.43 ms | 3.676 |
| 五字典混合文字分词 | 10,944 × 128 | 24.20 ms | 40.70 ms | 1.682 |
| 完整文本列宽 | 4,864 × 4096 | 62.20 ms | 270.52 ms | 4.349 |
| IDNA parse，五种域名 | 100 × 8192 | 60.30 ms | 119.65 ms | 1.984 |
| Punycode 编码／解码，五种标签 | 49 × 8192 | 18.65 ms | 12.23 ms | 0.656 |
| 完整列宽加 readline viewport | 4,864 × 256 | 4745.22 ms | 85.41 ms | 0.018 |

编码流基本持平，Punycode 耗时下降约 34%；NFC／casefold、词分段、完整列宽和 IDNA 分别为原耗时的约 3.68、1.68、4.35 和 1.98 倍，存在明确回退。完整 readline 负载由 4,745.22 ms 降为 85.41 ms，约快 55.6 倍。

为分开 renderer 与后端的影响，另用同一份当前 readline 源码、保留原 charset／Rust 后端重建一份 `.slib`。其相同负载为 464.90 ms：线性 renderer 扫描本身约改善 10.2 倍；在相同 renderer 下，新文本后端集成路径再改善约 5.44 倍。这仍包含 charset 的 graphemes 包装、标量宽度 FFI 和数据版本变化，不能当作 Rust 分段内核与 Scoop 分段内核的纯计算比较。

额外探针对两版逐项比较完整编码 byte 序列、规范化字符串、字素／词边界位置、IDNA ASCII／Unicode、Punycode 结果、渲染行及光标，共 20 行输出相同；七项计时 checksum 也相同。输入为已有字符与有效名称，该核对不替代 Unicode 18 标准语料测试。

| 工作负载 | GC 分配 MiB，原／新 | 峰值 RSS MiB，原／新 | executable MiB，原／新 |
| --- | ---: | ---: | ---: |
| GB18030 → UTF-8 增量流 | 0.20／0.21 | 3.83／4.80 | 0.77／5.07 |
| 完整 casefold 后 NFC | 16.91／34.84 | 7.44／6.02 | 0.49／4.96 |
| 五字典混合文字分词 | 24.96／41.69 | 5.92／7.78 | 4.19／4.96 |
| 完整文本列宽 | 0.00／32.28 | 2.89／4.64 | 0.50／4.91 |
| IDNA parse，五种域名 | 14.12／120.31 | 4.41／5.78 | 0.42／1.17 |
| Punycode 编码／解码，五种标签 | 11.75／17.94 | 4.05／4.23 | 0.44／1.01 |
| 完整列宽加 readline viewport | 89.23／110.17 | 28.59／25.56 | 4.47／5.23 |

GC 分配只记录 Scoop heap，原后端的 Rust／CF／ICU native 分配不在这一计数器内，因此不能把此列当成两版总分配量。峰值 RSS 包含两边进程的全部 resident 内存，取五次最大值。完整宽度 API 在原版本没有 GC 分配，新版本的字符快照产生 32.28 MiB GC 分配；IDNA 新实现也增加了较多 managed 中间结果，后续应结合热点 profile 减少重复扫描、快照、String 和数组构造。

字符集的普通消费者成品体积明显增加；新库目前保留完整静态表。已有值类型与扁平数组优势不能代替热点及静态数据选择的实测。性能回退已如实记录，本次补测没有把额外优化或新 runtime primitive 扩展进来。

原始输入 Cone、预热代码、五轮 JSON／日志与三组程序位于仓库外 `scoop-work/text-backend-comparison`。基准输入沿用上节的 codec、Unicode、words 和 readline；完整宽度使用相同 readline 字符串，IDNA 每轮处理 `bücher.example`、`例え.テスト`、`παράδειγμα.δοκιμή`、`مثال.إختبار`、`www.example.com`，Punycode 每轮对 `bücher`、`例え`、`παράδειγμα`、`mañana`、`日本語` 做编码／解码。

## 性能优化：完整列宽（2026-12-06）

先独立修复并合并 [PR #332](https://github.com/scoop-lang/scoop/pull/332)，补齐 `const val Array<Byte> = includeBytes(...)`，随后更新 main、文本工作分支、配套编译器、base 系统库与四种 runtime。宽度查表改用常量，命名状态改用整数常量；保持 `WidthInfo`／`WidthStep` 值类型，按位字段判断状态并内联短操作。完整文本通过一次 UTF-8 借用反向扫描，合并控制字符判断并去掉字符数组快照；默认状态的 ASCII 和不需要额外属性的标量有直接路径。

相同输入、预热与五轮交替新进程，完整宽度的 Scoop 优化前／后为 **272.33／76.05 ms**，约快 **3.58 倍**；GC 分配由 **32.28 MiB 降至零**。同轮旧后端为 **61.79 ms**，新版本仍约慢 23%，剩余数组访问开销继续保留为优化对象。当前宽度消费者约 4.90 MiB，静态表选择的体积问题尚未闭合。

原字符集 36 项 release 测试通过；最终扫描核的 5 项宽度测试通过，包括 216 条完整上游回归和 3,963 条 Emoji 18 向量。动态构造 String 的 moving／minor GC 专项通过，验证字节借用、正常返回与控制字符路径；生成器 12 项测试通过。基准工具补齐七个公共 API 消费者，支持两套配套工具链先构建、后交替测量并核对 checksum。原始 profile、输入、测量和日志位于仓库外 `scoop-work/text-backend-optimization`。NFC／casefold、IDNA、分词和静态表体积继续优化。

## 性能优化：NFC 与完整大小写（2026-12-06）

共享属性页加入 UCD NFC_QC、规范分解和非恒等 full casefold 映射存在位。已 NFC 且 CCC 有序的 String 直接复用；其他输入保留完整分解、稳定重排与组合规则。内部规范化数组改为 Char／CCC 值记录，CCC 只查一次，组合直接覆盖已消费前缀并写入 StringBuilder。大小写与规范化在字符串借用内共用私有 UTF-8 标量解码，去掉迭代器和额外字符快照；映射表用 `includeBytes` 常量。

相同消费者、预热和五轮交替新进程，casefold 后 NFC 的 Scoop 优化前／后为 **199.24／67.81 ms**，约快 **2.94 倍**；GC 分配为 **34.84／26.17 MiB**，减少约 25%。同轮旧后端为 **54.67 ms**，仍有约 24% 的耗时差距。共享 NFC 更新使同一 IDNA 负载降至 **73.01 ms**；此时尚未改标签扫描和属性查询，旧后端为 60.28 ms。

Unicode 18 官方 NFC 全部 20,171 条、100,855 个关系及 1,606 条 C／F 映射通过；原 5 项共享库测试与新增动态 String moving／minor GC 专项通过。生成器 13 项测试、charset 3 项规范化组合和 IDNA 17 项测试通过，包含 6,394 条 IdnaTestV2、ContextJ／Bidi 及规范 A-label 检查。属性表增加 3,072 字节，公共 API 与 Unicode 18 基线保持。日志、语料计量和各轮 JSON 留在仓库外 `text-backend-optimization`；继续处理 IDNA、分词、数组访问和静态表选择。

## 性能优化：IDNA 标签与映射（2026-12-06）

标签直接构造缓存 Char／Bidi／Joining／CCC 的扁平值数组，使用共享 `UnicodeIdnaProperties` 一次查询三个属性，去掉字符快照、标量列表和最终数组复制。ASCII LDH／点按固定 UTS #46 表走直接映射，已映射的小写 ASCII String 复用原值；其他输入继续完整映射和 NFC，保留 STD3、ContextJ、整个域名的 Bidi、规范 A-label 和 DNS 长度检查。三个 IDNA 数据表改用 `includeBytes` 常量，容器按输入预留容量。

同一五域名消费者、预热及五轮交替新进程，Scoop 优化前／后为 **120.01／48.63 ms**，约快 **2.47 倍**；同轮旧后端为 **60.44 ms**，新实现约快 20%。GC 分配由 **120.31／77.69 MiB**，减少约 35%；旧后端的 native 分配仍不包含在 GC 计数内。标签优化前、仅更新 NFC 的版本为 73.01 ms。当前 IDNA 消费者 1,105,632 字节。

共享属性记录的 ASCII／默认值测试、IDNA 17 项 release 测试和 moving／minor GC 标签专项全部通过；包含 6,394 条 Unicode 18 IdnaTestV2。URL 22 项测试通过，charset、URL 和 readline 生产 `.slib` 随共享属性接口更新完成。原始测量、日志留在仓库外；继续处理分词、数组访问和静态表选择。

## 性能优化：词典扫描与静态表选择（2026-12-06）

词典游标在每个复杂文字段开始时选择一次 byte 表／字母表，后续匹配及回退复用该值状态。Char16 的值和终结标记共享节点读取；词典结果直接追加到总边界列表，去掉逐段边界数组和复制。编码、分段与词典表使用 `includeBytes` 常量，规则值在操作入口构造，原有成员选择和链接现在可以删掉未使用表。

五轮交替新进程，分词优化前／后为 **40.71／38.82 ms**，同轮旧后端为 **24.27 ms**；本轮主要减少分配和体积，耗时差距继续处理。GC 分配从 **41.69 降到 20.94 MiB**，减少约 50%。分词消费者 3,780,560 字节，旧后端 4,391,312 字节。完整宽度消费者从 **5,135,792 降到 560,176 字节**，减少约 89%，旧后端 526,928 字节；宽度耗时仍约 76 ms，没有把体积收益算作扫描加速。

charset 36 项 release 测试通过，包括 Unicode 18 的 853 条字素、1,944 条词边界、99 条 ICU4X 词典向量和完整列宽／编码回归。五文字段及终端前缀回退的 moving／minor GC 专项通过。readline 更新生产 `.slib` 后，47 项测试为 41 通过、6 个独立子进程入口按既定规则忽略，实际 PTY 父测试通过。日志及各轮 JSON 留在仓库外；继续验证核心数组访问的热点开销。

## 性能优化：宽度扫描的固定表读取（2026-12-06）

五部分数据合为一份 42,112 字节的静态表，生成器同时输出逻辑偏移。完整字符串扫描在字符串／表的共同借用内使用原始 byte 指针和 GC-free 值状态；标量查询保留同表的普通数组路径，宽度与状态解释共用同一实现。旧五个生成文件退出，未引入 C 文本算法。

同源码、工具链、运行时的五轮交替新进程，完整宽度为 **70.68 → 61.77 ms**，降低约 13%；GC 分配保持零，成品为 560,128 字节。当前扫描接近原后端的约 62 ms，最终同工具链对照留待合并其余优化后一并记录。

charset 36 项、13 项生成器测试通过；包含 216 条上游宽度回归和 3,963 条 Emoji 18 向量。动态字符串、控制字符和宽策略的 moving／minor GC 专项通过；readline 47 项为 41 通过、6 个子进程入口按规则忽略。拼接表逐部分与原生成内容核对一致，再退役旧文件。原始日志与 JSON 位于仓库外。

## 性能优化：词典字母表编码复用（2026-12-06）

四种 byte 词典每段只转换一次标量到字母表索引，候选匹配与回退复用编码。临时缓冲为扁平 `MutableArray<UByte>`，仅在出现相应脚本时为本次分词创建一次；CJ、ASCII 和字素分段保持原路径。未匹配符号使用原有 sentinel，不修改回退或字素边界规则。

同源码、工具链、运行时的五轮交替新进程，词典分词为 **33.53 → 27.08 ms**，降低约 19%；GC 分配为 **20.94 → 21.46 MiB**，增加约 0.53 MiB，成品保持 3,797,056 字节。该缓存减少实际重复二分查表，尚有与原版本约 24 ms 的小幅差距，最终同工具链测量统一记录。

charset 36 项测试通过，包含全部 99 条 ICU4X 词典、官方字素／词边界和完整列宽／编码回归；五文字段及终端前缀回退的 moving／minor GC 专项通过。readline 更新后 47 项为 41 通过、6 个子进程入口按规则忽略。原始测量留在仓库外。

## 性能优化：规范段缓冲与 NFC 峰值内存（2026-12-06）

最终内存测量发现，整串 Char／CCC 缓冲在此负载中使峰值 RSS 达到约 26.8 MiB。NFC 改为复用当前规范段的值缓冲，在新 CCC=0 标量处稳定重排并组合已有段；只在无法继续组合时输出，保留 Hangul 和零 CCC 对的跨段组合。普通连续 starter 复用单个槽，缓存值快照并跳过已经确定无组合的 ASCII 查表；长 nonstarter 段仍可正常增长，没有长度截断。

同源码、工具链、运行时的五轮交替新进程，casefold 后 NFC 为 **59.68 → 58.67 ms**，时间基本保持并略降；GC 分配为 **26.17 → 8.71 MiB**，减少约 67%，峰值 RSS **26.75 → 4.41 MiB**，减少约 84%。成品为 874,352 字节，仅增加 16 字节。该方案没有恢复此前失败的完整计数扫描，也未增加数据字段或 C 文本算法。

共享库 7 项测试通过，包含 20,171 条官方 NFC／100,855 个关系、1,606 条 full casefold 及新增零 CCC 组合／阻挡／前导 nonstarter 断言。长组合段和动态 String 的 moving／minor GC 两项专项通过。charset 3 项 NFC 组合、IDNA 17 项、URL 22 项、readline 41 项测试通过，PTY 子进程入口的 6 项既定忽略保持。原始日志与各轮 JSON 留在仓库外。

## 优化后与原后端的最终对照（2026-12-06）

原调用层直接从保留的安装源码重建，继续链接原 `libscoop_text_backend.a`，没有重编 Rust archive。双方使用本轮相同 Scoop 编译器、core／std／platform、LLVM 22.1.8 和运行时，仅文本库及 readline 实现不同；普通 ARM64 release、相同消费者／预热、五轮交替新进程。原后端为 encoding_rs 0.8.42／Apple ICU／Unicode 17，当前为 Scoop／WHATWG／Unicode 18，数据版本与系统 ICU 的区别仍适用。

| 负载 | 原后端 ms | 当前 Scoop ms | 当前／原 |
| --- | ---: | ---: | ---: |
| GB18030 编码流 | 58.33 | 58.91 | 1.010 |
| 完整 casefold 后 NFC | 53.63 | 58.68 | 1.094 |
| 五文字词典分词 | 24.69 | 26.03 | 1.054 |
| 完整列宽 | 62.39 | 61.51 | 0.986 |
| 五种域名 IDNA parse | 59.60 | 42.66 | 0.716 |
| 五组 Punycode 往返 | 20.48 | 13.26 | 0.647 |
| 完整 readline 渲染负载 | 4,743.53 | 64.64 | 0.014 |

编码与列宽基本持平；Unicode 和词典分词仍约慢 9%／5%，已经大幅收敛最初约 3.68／1.68 倍的差距。IDNA 约快 28%，Punycode 约快 35%，完整 readline 约快 73 倍。readline 包含渲染算法演进，不能把这一倍数解释为纯语言收益；最初同类线性 Rust renderer 的额外对照仍见前文。

| 负载 | 原／当前 GC 分配 MiB | 原／当前峰值 RSS MiB | 原／当前成品 MiB |
| --- | ---: | ---: | ---: |
| 编码流 | 0.20／0.21 | 3.84／4.42 | 0.77／1.59 |
| casefold 后 NFC | 16.91／8.71 | 7.44／4.41 | 0.49／0.83 |
| 词典分词 | 24.96／21.46 | 5.89／5.98 | 4.19／3.62 |
| 完整列宽 | 0／0 | 2.89／2.95 | 0.50／0.53 |
| IDNA | 14.12／77.69 | 4.42／4.61 | 0.42／1.07 |
| Punycode | 11.75／17.94 | 4.06／4.00 | 0.44／0.45 |
| readline | 89.25／108.15 | 28.62／25.22 | 4.48／4.10 |

GC 计数仍仅包含 Scoop heap，原 Rust／CF／ICU 的 native 分配未计入，不能用该列判断总分配；RSS 包含完整进程，取各次最大值。宽度已消除字符快照分配，成品从约 4.90 MiB 降到约 0.53 MiB；字典消费者也小于原后端。编码和 IDNA 的当前成品仍大于原版本，完整编码映射及不同表表示的空间成本如表保留。

完整编码、规范化、边界、IDNA 两种表示、Punycode 和 readline 输出共 20 行逐项一致，七项 checksum 一致。当前七个成品均无旧文本 C 或 Rust runtime 定义；原 archive／源码仍保留，未通过隐藏输入验收。最终版本经过共享 Unicode 7 项、charset 36 项、IDNA 17 项、URL 22 项和 readline 41 项行为测试，以及定向 moving／minor GC；PTY 的 6 个独立子进程入口按既定规则忽略。原始结果在仓库外 `text-backend-optimization/final-round-v2`，这里只保存概要。

## 环境和范围

规范化容量实验已撤回：完整 QC 同步计数将分配从 26.17 降至 21.67 MiB，但耗时 59.85 → 62.84 ms；恢复提前退出后的容量估算触发列表扩容，分配收益几乎消失，耗时也未改善。生产实现保留已验证的快速检查和原容量策略，不保留未使用的分解数量位。

本地验证使用 macOS ARM64、配套安装的 Scoop 工具链和预编译 sysroot。纯 Scoop 迁移只要求本地验证；不执行跨平台矩阵。依赖下载使用用户指定代理，复用 `~/repos/scoop-dep`，固定标准数据和采用的参考源码保留为维护输入，退役 Cargo 归档已清理。

迁移验收及最初旧后端基线使用 `0.0.0-dev.local.20261204210013161748`，编译器版本标识 `1b53927a79ddb5c6377382dee2a373ccea674a16+modified`。优化使用仓库外 `text-backend-optimization/compiler-sysroot` 的更新工具链、LLVM 22.1.8 及重建的目标资源；配套代码生成器已安装。编译期 `includeBytes` 常量闭合的编译器修复已通过 [PR #332](https://github.com/scoop-lang/scoop/pull/332) 合入 main，跨 Cone 接口版本为 96；核心数组／列表短正文提示已通过 [PR #333](https://github.com/scoop-lang/scoop/pull/333) 合入 main，并更新开发 sysroot。最终原后端调用层采用同一工具链重建，旧安装资源、源码和 archive 继续保留用于实际比较。

本记录只保存完成范围、结果和必要限制。全部设计职责已完成，本次未执行跨平台运行或整包发行验收。
