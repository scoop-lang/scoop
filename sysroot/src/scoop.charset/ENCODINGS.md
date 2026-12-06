# 字符集名称

普通 Scoop 转换器采用 WHATWG Encoding 固定提交 `7d2e3e08e11f57ba1b080390b490d53648c6f69c` 的映射和 codec 算法。下面是全部 **43 个 canonical name** 及显式别名，ASCII 大小写无关，不去除空白、不模糊匹配、不回退 locale。

UTF 无字节序名称须提供 BOM 或显式字节序。ASCII 拒绝高位字节；真正的 ISO-8859-1 保留 C1 控制，不把这些名称转成 Windows-1252。

| Canonical name | 名称与别名 |
| --- | --- |
| BIG5 | BIG-5、BIG5 |
| CP1250 | CP1250、WINDOWS-1250 |
| CP1251 | CP1251、WINDOWS-1251 |
| CP1252 | CP1252、WINDOWS-1252 |
| CP1253 | CP1253、WINDOWS-1253 |
| CP1254 | CP1254、WINDOWS-1254 |
| CP1255 | CP1255、WINDOWS-1255 |
| CP1256 | CP1256、WINDOWS-1256 |
| CP1257 | CP1257、WINDOWS-1257 |
| CP1258 | CP1258、WINDOWS-1258 |
| CP866 | 866、CP866、IBM866 |
| CP874 | CP874、WINDOWS-874 |
| EUC-JP | EUC-JP、EUCJP |
| EUC-KR | EUC-KR、EUCKR |
| GB18030 | GB18030 |
| GBK | GBK |
| ISO-2022-JP | ISO-2022-JP |
| ISO-8859-1 | CP819、ISO-8859-1、ISO8859-1、ISO_8859-1、L1、LATIN1 |
| ISO-8859-10 | ISO-8859-10、ISO8859-10、ISO_8859-10 |
| ISO-8859-13 | ISO-8859-13、ISO8859-13、ISO_8859-13 |
| ISO-8859-14 | ISO-8859-14、ISO8859-14、ISO_8859-14 |
| ISO-8859-15 | ISO-8859-15、ISO8859-15、ISO_8859-15 |
| ISO-8859-16 | ISO-8859-16、ISO8859-16、ISO_8859-16 |
| ISO-8859-2 | ISO-8859-2、ISO8859-2、ISO_8859-2 |
| ISO-8859-3 | ISO-8859-3、ISO8859-3、ISO_8859-3 |
| ISO-8859-4 | ISO-8859-4、ISO8859-4、ISO_8859-4 |
| ISO-8859-5 | ISO-8859-5、ISO8859-5、ISO_8859-5 |
| ISO-8859-6 | ISO-8859-6、ISO8859-6、ISO_8859-6 |
| ISO-8859-7 | ISO-8859-7、ISO8859-7、ISO_8859-7 |
| ISO-8859-8 | ISO-8859-8、ISO8859-8、ISO_8859-8 |
| KOI8-R | KOI8-R |
| KOI8-U | KOI8-U |
| MACCYRILLIC | MACCYRILLIC、X-MAC-CYRILLIC |
| MACROMAN | CSMACINTOSH、MAC、MACINTOSH、MACROMAN |
| SHIFT_JIS | MS_KANJI、SHIFT-JIS、SHIFT_JIS、SJIS |
| US-ASCII | ANSI_X3.4-1968、ANSI_X3.4-1986、ASCII、US-ASCII |
| UTF-16 | UTF-16、UTF16 |
| UTF-16BE | UTF-16BE、UTF16BE |
| UTF-16LE | UTF-16LE、UTF16LE |
| UTF-32 | UTF-32、UTF32 |
| UTF-32BE | UTF-32BE、UTF32BE |
| UTF-32LE | UTF-32LE、UTF32LE |
| UTF-8 | UTF-8、UTF8 |

GB18030 使用标准定义的带兼容差异的 2022 映射：两字节采用更新，A3 A0 对应 U+3000，四字节保留标准范围映射，U+E5E5 不可编码，其余标准列出的 18 个 PUA 有非对称编码。GBK 使用相同 decoder，encoder 仅输出 GBK 集合及欧元单字节 80。

Big5 使用 HKSCS 扩展及四个双标量映射，反向查表执行标准的范围排除和重复指针选择。Shift_JIS 的 EUDC 私用字符可解码但不可编码；EUC-JP 可解码 JIS X 0212，encoder 不输出该集合。ISO-2022-JP 采用标准状态、重消费及收尾；EUC-KR 使用 Windows-949 扩展。CP1258 不隐式分解或规范化。

严格表示拒绝标准中的非法单元／不可表示标量，不要求非双射映射往返相等。仅接受上表名称，未列出的历史／厂商／年份变体不映射成近似编码；不提供 replacement、x-user-defined、转换后缀或浏览器编码猜测。

依据：[WHATWG Encoding](https://encoding.spec.whatwg.org/)；原始标准、索引及许可位于 [vendor/text_backend/encoding](../../vendor/text_backend/encoding)。
