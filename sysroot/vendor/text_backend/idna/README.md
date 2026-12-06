# Unicode 18 UTS #46

原始输入为 [Unicode 18.0.0 IDNA](https://www.unicode.org/Public/18.0.0/idna/) 的 `IdnaMappingTable.txt` 与 `IdnaTestV2.txt`，保持原文；Copyright Unicode, Inc.，许可见 [LICENSE](LICENSE)。mark 属性取同版本 UCD 的 UnicodeData General_Category，不按 CCC 近似。

Scoop 实现固定 non-transitional、STD3、hyphen、ContextJ、域名级 Bidi 和 DNS wire 长度 profile。映射后 NFC，再验证标签；不移植 provider、locale 或注册政策。维护生成器把映射和标量池转换为静态 byte 表，普通构建不运行生成器、Rust 或 native IDNA。

生成的测试语料对应此 profile：只跳过无法构造为 Scoop String 的未配对 surrogate；独立根点及非空域名尾根点执行本库既有的 DNS wire 长度规则。两种表示共用 ASCII 长度检查，失败不交付带错误标记的 Unicode 结果。算法使用原始标准数据，不以旧后端输出作验收门槛。
