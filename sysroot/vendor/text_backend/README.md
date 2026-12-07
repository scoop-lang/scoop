# Scoop 文本算法的固定维护输入

运行时算法位于普通 Scoop Cone `scoop.text.backend`、`scoop.charset` 和 `scoop.idna`。本目录保存已采用的标准数据、移植参考源码与原许可；参考 Rust 文件不参与普通构建。

| 目录 | 固定来源与用途 | 许可／通知 |
| --- | --- | --- |
| `unicode` | Unicode 18.0.0 UCD；NFC、完整大小写、属性及 East_Asian_Width | Unicode-3.0 |
| `encoding` | WHATWG Encoding 提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c`；标准源码、名称和映射索引 | 原 `LICENSE` |
| `punycode` | idna 1.1.0 的 RFC 3492 codec 参考；运行时为 Scoop | MIT／Apache-2.0 |
| `segmenter` | ICU4X segmenter／data／collections 2.4.0，ZeroTrie 0.2.5；Unicode 18／CLDR 49 的 V2 规则、五份字典与读取器 | 各来源 Unicode-3.0 `LICENSE` |
| `width` | unicode-width 0.2.3 的完整上下文算法、生成表和测试；Unicode 18 | MIT／Apache-2.0 及 `COPYRIGHT` |
| `idna` | Unicode 18.0.0 IdnaMappingTable 与 IdnaTestV2；UTS #46 | Unicode-3.0 |

维护者显式运行 `python3 scripts/generate_text_data.py`，或用 `--component unicode|encoding|segmenter|width|idna` 更新所属部分。生成器只读取已固定的本地输入，把属性归并为二级页表，保留字典压缩布局，并生成必要的映射池和状态表。生成的 `.bin` 放在所属 Cone，借助现有 `includeBytes` 及普通 `.slib` 交付；普通编译不下载数据、运行生成器或调用 Cargo。

数据升级须同时更新来源说明、生成表、版本查询和相应算法／标准语料测试。移植与布局转换由各子目录 README 明确说明；原始来源及版权通知保持原文。发行的 base 许可组件收集这里实际采用的来源，完整 Cargo vendor 闭包和文本目标 Rust 标准库通知已退出。

整体方案与验证见 [迁移设计](../../../docs/text-backend/DESIGN.md)和[实施记录](../../../docs/text-backend/PROGRESS.md)。
