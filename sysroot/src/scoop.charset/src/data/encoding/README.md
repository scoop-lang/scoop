# 编码表布局

由 `python3 scripts/generate_text_data.py --component encoding` 从固定 WHATWG 输入生成。整数为小端 uint32，不在运行时加载或验证整个表。

- `*-decode.bin` 是 pointer 到标量的扁平表；无映射为 `0xffffffff`。单字节表按 27 个 codec、各 128 个高位字节连续排列。
- `*-encode.bin` 是按标量排序的 `(scalar, pointer)` 八字节记录，重复指针选择和 Big5／Shift_JIS 排除在生成时完成。
- `single-encode.bin` 先有 27 个 `(relativeOffset, recordCount)` 八字节目录，再连接各单字节反向表；offset 相对于目录之后的记录区。
- `gb18030-ranges.bin` 是 `(pointer, scalar)` 八字节范围起点，两个字段都按升序排列；标准范围排除及 U+E7C7 特例由 codec 处理。

状态、重消费队列、编码输出和 Big5 双标量单元使用 Scoop 值类型；大表用编译期 `Array<Byte>` 静态嵌入。
