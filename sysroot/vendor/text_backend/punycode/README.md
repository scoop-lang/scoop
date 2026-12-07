# Punycode 算法参考

保留 idna 1.1.0 的 `src/punycode.rs` 原文件及 MIT／Apache-2.0 许可，作为 RFC 3492 Scoop 移植的算法参考及版权通知。Scoop 实现位于 `sysroot/src/scoop.idna/src/punycode`，不编译或调用这里的 Rust 源码，不移植上游的内部 caller 类型和输入长度限制。

实现采用 RFC 参数和 64 位无符号 Bootstring 状态，以明确检查报告整数溢出，使用普通 String／Char 数组并保留 raw codec 的标量语义。依据：[RFC 3492](https://www.rfc-editor.org/rfc/rfc3492)、[idna 1.1.0](https://docs.rs/idna/1.1.0/idna/punycode/index.html)。
