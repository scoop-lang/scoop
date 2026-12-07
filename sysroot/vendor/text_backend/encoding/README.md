# 固定编码数据

原始来源：[WHATWG Encoding](https://github.com/whatwg/encoding/tree/7d2e3e08e11f57ba1b080390b490d53648c6f69c)，固定提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c`。

`encoding.bs`、`encodings.json`、`index-*.txt` 和 `LICENSE` 保持上游原文。Scoop codec 按此标准移植，维护生成器把索引转换为小端静态字节表。名称只采用公开列出的明确别名；真正的 ASCII／Latin-1 不采用浏览器标签别名规则。普通构建不下载数据、不运行 Cargo 或 Python 生成器。

Copyright © WHATWG (Apple, Google, Mozilla, Microsoft)。标准数据采用 CC BY 4.0；并入源码的算法部分采用 BSD 3-Clause，完整条款见 [LICENSE](LICENSE)。
