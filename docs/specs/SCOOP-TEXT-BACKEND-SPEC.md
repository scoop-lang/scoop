# Scoop 共享 Unicode 基础库规范

wasm32 GC 只选入字符边界和大小写折叠直接依赖的 Unicode 实现及数据。

普通 Cone `scoop.text.backend` 依赖 core 和 std，为 charset 和 IDNA 提供共用的 Unicode 算法及固定数据。必要的跨 Cone 入口标注 `@DocHidden public`，位于 `scoop.text.backend` package；它们不进入默认导入。迁移范围与实施顺序见[设计](../text-backend/DESIGN.md)。

## 1. 数据和实现

算法使用普通 Scoop 源码，Unicode 数据固定为 18.0.0，包括 macOS。`unicodeDataVersion(): String` 返回 `18.0.0`。数据从同版本 UnicodeData、DerivedCoreProperties、DerivedNormalizationProps、SpecialCasing、CaseFolding、DerivedBidiClass 和 DerivedJoiningType 生成，来源及原许可保存在 `sysroot/libraries/base/vendor/text_backend/unicode`。

大表通过语言规范 §11.19 的 `includeBytes` 静态嵌入，不在第一次调用时解包或构造完整可变表。维护生成器只读取明确固定的本地输入；普通应用消费预编译 `.slib`，不执行生成器或获取外部数据。生成时检查必要的格式、标量映射和分解循环，后续查询复用这份已经建立的数据，不重复验证整表。

## 2. NFC

`normalizeNfc(text: String): String` 对完整 String 执行 Unicode NFC：规范分解、CCC 稳定重排、受阻挡及 Full_Composition_Exclusion 限制的组合，以及 Hangul 的算法分解和组合。返回不可变的合法 UTF-8 String；内容未变时允许复用输入，结果不借用可释放的 native 存储。

输入中 NUL、U+FEFF、控制字符及兼容性字符均为普通内容；本操作不执行兼容性折叠、大小写转换或 BOM 消费。组合段没有任意长度截断，调用方不能把一个任意分块的流逐块调用本入口并声称完成整流 NFC。

## 3. 完整大小写和属性

`rootLowercase(text)`／`rootUppercase(text)` 使用与用户 locale 无关的根语言规则，允许多标量展开；lowercase 包含 Final_Sigma 及 Case_Ignorable 上下文。`fullCasefold(text)` 使用默认非 Turkic 的完整折叠，不能由 lowercase 代替。这些入口返回 String，空串和内嵌 NUL 保留。

`unicodeAlphanumeric(character)` 为 Alphabetic 或 General_Category=Decimal_Number。`unicodeCombiningClass(character)` 返回 canonical combining class；两个查询仅接受已有合法 Unicode 标量的 Char。

`unicodeBidiClass(character): UnicodeBidiClass` 返回 UCD 双向类别，含 L／R／AL、数字、分隔、标记、格式及 isolate 类别。`unicodeJoiningType(character): UnicodeJoiningType` 返回 NonJoining／JoinCausing／DualJoining／LeftJoining／RightJoining／Transparent。这两个普通 enum 提供 IDNA 的 typed 属性，不提供通用 UCD provider 或动态查询系统；未分配标量按同版本 UCD 的默认规则查询。

## 4. GC 和错误

String、数组和临时状态使用普通 managed 表示及现有 safepoint／写屏障。算法不保存调用方的裸地址，不引入 native owner、C 回调或额外 runtime ABI。不因操作码点或字节就将完整算法标注 NoGC；不可恢复分配失败沿现有 runtime 合同处理。

String 输入已有合法 UTF-8 保证。生成的标量和 UTF-8 结果沿已有 String 构造入口发布，不重放输入验证。所有操作没有共享可变转换状态，可按普通库线程规则分别调用。

## 5. 验证和交付

算法和数据由 Scoop 实现承担正确性责任：NFC 使用同版本 NormalizationTest 的规定关系，full folding 使用 CaseFolding 的 C／F 映射；root 上下文、多标量展开、组合排除、Hangul、长组合段和 UCD 默认属性另有必要测试。普通行为使用所属 Cone 的 scoop.test，移动／minor GC 只用于定向正确性验证。

本次纯 Scoop 迁移仅在本机验证，目标库清单沿现有系统 Cone 构建和发布流程更新；不要求建立跨平台验收矩阵。上游 Unicode-3.0 许可及通知随现有源码和许可收集流程交付。
