# 列宽静态布局

维护命令：`python3 scripts/generate_text_data.py --component width`。原始输入为 unicode-width 0.2.3 generated 表与 Unicode 18 EastAsianWidth。

root、middle、leaf 保留上游多级 2-bit 宽度布局，各层为 byte 数组；特殊值 3 由对应序列状态解释。`properties.bin` 用 4,352 个小端 uint16 页号及共享 256-byte 页，保存 emoji／text presentation、modifier base、ligature／solidus／joining transparency 和明确的宽模糊底字补值。

宽度／序列状态以值类型返回，完整文本做一次字符数组快照和反向扫描。控制字符先按公开合同返回 -1，模糊宽度由显式参数选择。
