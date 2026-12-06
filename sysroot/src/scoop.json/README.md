# scoop.json

严格 JSON 文本、不可变值树和类型编解码库。它使用 core 的 `ValueEncoder<T>`／`ValueDecoder<T>` 协议，既适合直接处理 JSON 结构，也适合 DTO 和容器的类型转换。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 文本和值树 | `Json.parse`、`Json.stringify`、`JsonValue` |
| 类型编解码 | `encodeToString`／`decodeFromString`、`encodeToValue`／`decodeFromValue` |
| 结构构建 | `jsonObject`、`jsonArray` |
| 对象 map 表示 | `Json.objectEncoder`、`Json.objectDecoder` |
| 精确数字 | `asNumberToken`、`fromNumberToken`、`asIntegralLong` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.json" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.json.*

struct User(val name: String, val scores: Array<Int>) {
    @GenerateWith("scoop.codec", ["ValueEncoder<User>", "ValueDecoder<User>"])
    public companion object : ValueEncoder<User>, ValueDecoder<User> {}
}

fun main() {
    val text = Json.encodeToString(User("Ada", [1, 2]))
    println(text)
    println(Json.decodeFromString<User>(text).name)
}
```

## 使用约定

编码和解码是独立能力；只发送的类型可以只实现 encoder，只接收的类型可以只实现 decoder。没有默认 companion 能力时，传入显式 codec 或使用容器工厂。

对象下标返回 Option：缺少字段为 `None`，显式 JSON null 是 kind 为 Null 的 `Some`。数组索引用 Long。值树不可变，builder 返回独立快照，重复对象字段报错。

数字保留原 token，不强制转换成 Double。`asIntegralLong` 显式接受数值为整数的小数或指数形式，并检查精确范围。默认 HashMap codec 使用键值对数组；需要 JSON object 时明确选择 object encoder／decoder。

## 示例与参考

- [值树与类型 codec 示例](examples/README.md)
- [JSON 规范](../../../docs/specs/SCOOP-JSON-SPEC.md)
