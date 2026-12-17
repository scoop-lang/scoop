# Ryu 最短十进制转换

来源：https://github.com/ulfjack/ryu

固定 commit：`4c0618b0e44f7ef027ebae05d2cc7812048f7c8f`（2026-02-10）。
本目录仅包含 f2s/d2s 最短转换及其必要头文件，保留上游原文。
采用随附 Apache-2.0 许可证；上游同时提供 Boost-1.0 许可。
Scoop 的文本形状由普通 core `floating_text.scoop` 处理，managed String 分配与复制复用 typed StringCopy。原生目标的 core 直接以 C ABI GCLeaf 调用 Ryu 的 buffered_n 入口，旧 C 格式包装已退役。

WebAssembly GC 使用 [Scoop 移植](../../src/scoop.core/platform/wasmgc/ryu.scoop)，沿用上游版权和 Apache-2.0 许可。移植以 `d2s.c` 的区间缩减同时处理 binary32 和 binary64，使用 `d2s_small_table.h` 的[压缩表](../../src/scoop.core/platform/wasmgc/ryu_tables.scoop)、整数分段乘法和 core 的十进制写入函数，无需原生符号。

不构建通用 128 位、fixed precision 或实验性 parser。
