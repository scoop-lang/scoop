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

## 环境和范围

本地验证使用 macOS ARM64、配套安装的 Scoop 工具链和预编译 sysroot。纯 Scoop 迁移只要求本地验证；不执行跨平台矩阵。依赖下载使用用户指定代理，复用 `~/repos/scoop-dep`，固定标准数据和采用的参考源码保留为维护输入，退役 Cargo 归档已清理。

当前工具链：`0.0.0-dev.local.20261204210013161748`，编译器版本标识 `1b53927a79ddb5c6377382dee2a373ccea674a16+modified`。普通库基于这一套工具链及其目标资源验证，日志和构建缓存位于仓库外。

本记录只保存完成范围、结果和必要限制。全部设计职责已完成，本次未执行跨平台运行或整包发行验收。
