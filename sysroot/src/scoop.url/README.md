# scoop.url

URI／IRI 解析与构建库，提供相对引用解析、组件编辑、百分号编码和表单 query 编解码。`Url` 是不可变值，适合 HTTP 请求目标和应用地址的处理。结构解析、IP 地址校验和相对解析由普通 Scoop 正文实现，域名处理复用 `scoop.idna`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 解析与相对引用 | `Url.parse`、`resolve`、`parseOrNone` |
| 构建与副本编辑 | `url`、`Url.copy` |
| HTTP 地址 | `httpOrigin`、`httpRequestTarget`、`httpAbsoluteTarget` |
| query 与表单 | `UrlQuery`、`FormUrlEncoded` |
| 百分号与展示 | `PercentEncoding`、`toIriString`、`redacted` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.url" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.url.*

fun main() {
    val base = Url.parse("https://bücher.example/a/b")
    val next = base.resolve("../路径?q=1&q=2#片段")
    println(next)
    println(next.toIriString())
}
```

## 使用约定

采用严格 RFC 3986／3987 profile：相对引用和非 HTTP URI 都可解析，不从 `example.com` 猜测 scheme。反斜杠、裸空白、坏百分号与不支持的 host 写法明确报错。

原文组件操作负责编码，`encoded*` 操作接收已有表示。单段 path 与整体 path 的规则不同；`%2F` 等保留字符不会被解码后重新解释为结构。构建块同步执行一次，返回独立快照。encoded 属性检查新组件的字符与百分号格式，构造边界检查 host 和组件组合。

query 保留重复项、顺序、无值与空值。普通 query 中 `+` 是加号，只有 `FormUrlEncoded` 采用空格规则。域名处理复用 IDNA；HTTP request target 排除 userinfo 和 fragment。

## 示例与参考

- [解析、构建与表单示例](examples/README.md)
- [URL 规范](../../../docs/specs/SCOOP-URL-SPEC.md)
- [国际化域名](../scoop.idna/README.md)

`Url.backendVersion` 返回 `Scoop / RFC 3986 / RFC 3987`，说明当前实现与规范基线。格式错误使用 `UrlParseException`；旧原生后端的 `UrlBackendException` 和 C 错误码已移除。
