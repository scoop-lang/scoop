# Unicode 18.0.0 固定输入

本目录保存 [Unicode 18.0.0 UCD](https://www.unicode.org/Public/18.0.0/ucd/) 的未修改数据文件，用于生成普通 Scoop 共享 Unicode 库的属性、NFC 和完整大小写表。原许可见 LICENSE；原始文件保留各自版本和版权注释。

维护者在仓库根执行 `python3 scripts/generate_text_data.py`。生成结果位于 `sysroot/src/scoop.text.backend/src/data`，作为普通编译期输入提交；应用构建不执行生成器，不读取本目录，也不下载数据。

NFC／casefold 的官方测试数据另外位于所属 Cone 的 `tests/data`，从同版本 UCD 获取，不混用不同版本的算法输入和测试期望。
