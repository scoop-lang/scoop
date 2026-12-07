# UTS #46 静态布局

维护命令：`python3 scripts/generate_text_data.py --component idna`。

`uts46-properties.bin` 前 8,704 字节为 4,352 个小端 uint16 页号；每页 256 个小端 uint32。低 3 位为 valid／mapped／ignored／deviation／disallowed，bit 3 标记 Mn／Mc／Me，其他位为一基 mapping id。重复默认页共享。

`uts46-mappings.bin` 是按 id 排列的 `(scalarOffset, scalarCount)` 八字节记录，`uts46-scalars.bin` 为小端 uint32 标量池。相同映射序列共享记录和标量。Scoop 查询返回带完整 payload 的值类型，mapped 状态不依赖空的 Option 或后续 unwrap。

普通构建只读取编译期数据，不下载、生成或验证整张表；域名规则、ContextJ 和 Bidi 使用普通 Scoop 标量与标签值类型数组。
