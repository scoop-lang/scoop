# ICU4X 2.4 分段数据与算法

固定来源为 `icu_segmenter`、`icu_segmenter_data` 和 `icu_collections` 2.4.0，以及其实际使用的 `zerotrie` 0.2.5，Unicode 18／CLDR 49。来源：[ICU4X 2.4](https://github.com/unicode-org/icu4x/releases/tag/icu%402.4.0)。

`src` 保存采用的 V2 状态机、字典遍历和相关声明原文；`data/data` 保存两个 V2 规则及五份字典的 generated 输入。`collections` 和 `zerotrie` 只保留实际移植读取器对应的参考源码与许可，不是 Cargo 构建闭包，普通 Scoop 构建不编译这些 Rust 文件。

维护生成器从固定字面量转换数据，把码点 trie 归并为二级静态页表，把 acceptance／transition 拆成 byte 表。当前 V2 字素与词规则均不需要外部 lookahead。CJ 字典保留 Char16 数据，另外四份保留 ZeroTrieSimpleAscii 和展开的排序字母表；目标运行时不装载 provider，也不展开字典为对象树。

算法用 Scoop 实现，返回 Unicode 标量索引。字典回退同时恢复输入与字素位置，匹配候选须落在字素边界。普通行为、Unicode 18 官方语料和上游字典语料在 charset Cone 测试。

Copyright Unicode, Inc.，完整 Unicode-3.0 条款见各来源保留的 `LICENSE`。上游文件保持原文；Scoop 的布局转换、标量适配和实现改动由此明确说明。
