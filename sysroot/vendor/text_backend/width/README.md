# unicode-width 0.2.3

固定来源：[unicode-width 0.2.3](https://crates.io/crates/unicode-width/0.2.3)，其 generated 表明确采用 Unicode 18.0.0。`src` 保存采用的完整文本反向扫描、状态位、辅助属性和 generated 表原文，`tests` 保存实际使用的回归向量及 Emoji 18 数据。

Scoop 移植保留状态规则、emoji／变体／旗帜／标签序列及各文字合字，不按标量或字素简单相加。维护生成器转换固定数值与字面量，普通构建不运行 Rust 或生成器。项目原有控制字符 `-1` 及显式宽模糊底字策略继续保留；生成的向量只为这两项明确策略调整期望。

版权、贡献者及完整许可保留在 [COPYRIGHT](COPYRIGHT)、[LICENSE-MIT](LICENSE-MIT) 和 [LICENSE-APACHE](LICENSE-APACHE)。源代码采用 MIT 或 Apache-2.0，Unicode 测试数据遵守文件头的 Unicode 条款。
