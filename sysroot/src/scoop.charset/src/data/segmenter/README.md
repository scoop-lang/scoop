# 分段静态布局

维护命令：`python3 scripts/generate_text_data.py --component segmenter`，读取固定 ICU4X 2.4／Unicode 18 数据，不执行 Cargo。

- `*-properties.bin` 前 8,704 字节是 4,352 个小端 uint16 页号；每页 256 个 `(symbol: byte, dictionaryScript: byte)`，默认页共享。
- `*-states.bin` 每状态一个 acceptance byte，255 为 continue，其余为接受状态。所选 V2 数据没有外部 lookahead。
- `*-transitions.bin` 按 `symbol * stateCount + state` 排列，255 为 trash，其余为下一状态。
- `cjdict.bin` 保留小端 uint16 Char16 trie；其他四个 `*dict.bin` 保留上游压缩字节 trie。`*-alphabet.bin` 是排序小端 uint32 标量，索引就是 trie 使用的 ASCII byte。

输入与回退位置、两个 cursor、规则输出都是值类型；输出数组直接保存 Long 标量索引。静态数组通过 includeBytes 嵌入，运行时不验证或构造整张表。
