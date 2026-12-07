# HTTP 压缩标准表

生产协议代码为普通 Scoop。`src/backend/hpack/huffman_codes.scoop` 保存 RFC 7541
Appendix B 的 256 个字节符号；`huffman_dfa.bin` 为同一字母表生成的四 bit 转移数据，
含 EOS 与最终 padding 的有效状态。静态首部表对应 RFC 7541 Appendix A。

维护者用 `python3 scripts/generate_http_tables.py` 从仓库固定 nghttp2 1.70.0 参考归档
读取公开字母表并生成 Scoop 数据。脚本自行构造前缀树和转移表，不调用上游生成器、
不下载输入、不生成 C 后端。正常库编译直接消费已提交的 Scoop 数据，不执行生成器，
不链接 nghttp2。参考字母表的 MIT 许可在本目录 `LICENSE`，随既有发行许可流程携带。

再生成后执行 `scoop fmt sysroot/src/scoop.http/src/backend/hpack/huffman_codes.scoop sysroot/src/scoop.http/src/backend/hpack/huffman_dfa.scoop`，再运行 HTTP Cone 中的 RFC 向量与错误码测试。
