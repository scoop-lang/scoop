# 宽度静态表

`tables.bin` 由 `scripts/generate_text_data.py --component width` 生成，依次包含 narrow root、wide root、middle、leaves 和辅助属性页。各部分的逻辑 byte 偏移同时生成到 `src/width/offsets.scoop`，源数据保持 unicode-width 0.2.3／Unicode 18。

根／middle／leaf 部分沿上游的分层 byte 表，leaf 用每标量两位保存普通宽度或上下文状态标记。辅助属性部分前 8704 字节为 little-endian uint16 页索引，后接 256 字节页；属性 bits 为 emoji、text、modifier、ligature、lam-alef、solidus、zero-width 和宽模式附加位。

标量查询使用普通 Array 读取，完整扫描在字符串及此表的共同借用作用域内使用 byte 指针；两者共用上下文状态解释，不读取 managed 对象布局。这是私有库数据，不是外部输入格式。
