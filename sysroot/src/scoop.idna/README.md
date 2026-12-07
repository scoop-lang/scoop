# scoop.idna

国际化域名与原始 Punycode 编解码库。域名入口采用 UTS #46 non-transitional profile，执行 STD3、Bidi、ContextJ 和 DNS 长度检查；共享 Unicode 数据固定为 18.0.0。所有入口都是同步内存计算。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 域名传输与展示 | `Idna.toAscii`、`Idna.toUnicode` |
| 复用已验证表示 | `Idna.parse`、`IdnaName` |
| 单个标签 | `labelToAscii`、`labelToUnicode` |
| 原始 Bootstring | `Punycode.encode`、`Punycode.decode` |
| 格式失败与版本 | `IdnaException`、OrNone 入口、`Idna.unicodeVersion` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.idna" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.idna.*

fun main() {
    val name = Idna.parse("bücher.example")
    println(name.ascii)
    println(name.unicode)
}
```

## 使用约定

域名转换校验完整名称；单标签入口拒绝域名分隔符。`IdnaName` 同时保存 ASCII 和 Unicode 表示，适合一次验证后复用。

原始 `Punycode` 只实现 RFC 3492 编码，不代表结果是合法域名。它保留空串、ASCII 分隔符和标点等原始输入语义。

本库接受 UTS #46 允许的符号域名和 ContextO 情形，不声明完整严格 IDNA2008 校验。OrNone 只转换普通格式失败，其他错误仍报告。域名解析不进行 DNS 查询，也没有需要使用者关闭的 parser。

## 示例与参考

- [IDNA 与 Punycode 示例](examples/README.md)
- [IDNA 规范](../../../docs/specs/SCOOP-IDNA-SPEC.md)
- [URL 与 IRI](../scoop.url/README.md)
