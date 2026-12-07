# scoop.charset

字符集与 Unicode 文本工具库，提供 43 种编码的严格或有损转换、增量转码、NFC、完整大小写、字素和词边界，以及终端列宽。Unicode 算法使用固定的 18.0.0 数据，不依赖进程 locale。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 编码与解码 | `Charset`、`encode`／`decode`、`encodeLossy`／`decodeLossy` |
| 编码名称和 BOM | `Charset.forName`、`availableNames`、转换 options |
| 增量转换 | `CharsetTranscoder`、`process` |
| Unicode 文本 | `normalizeNfc`、大小写与 `unicodeCasefold` |
| 分段与终端列宽 | `graphemeBoundaries`、`wordBoundaries`、`unicodeTextWidth` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.charset" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.charset.*

fun main() {
    val bytes = Charset.Gbk.encode("中文")
    println(Charset.Gbk.decode(bytes))
    println(normalizeNfc("Jose\u{0301}"))
}
```

## 使用约定

严格转换报告非法输入、残缺尾部和不可表示字符；有损转换必须显式选择。编码名称按明确的别名表解析，未知名称不会退回系统编码。

BOM 和字节序通过 `CharsetDecodeOptions`／`CharsetEncodeOptions` 控制。增量转码保留分块间的编码状态，使用 `NativeByteBuffer` 的真实游标与 NeedInput／NeedOutput／Finished 结果推进；`close` 不代替 finish，也不关闭借用的 buffer。

分段 API 返回 Unicode 标量索引，词边界保留空白和标点片段。NFC 应用于完整文本，不对任意流分块分别执行。终端宽度计算处理完整序列，不应逐标量相加；tab、换行和终端控制序列由调用方处理。

## 示例与参考

- [转码与 Unicode 示例](examples/README.md)
- [编码名称列表](ENCODINGS.md)
- [字符集规范](../../../docs/specs/SCOOP-CHARSET-SPEC.md)
- [共享 Unicode 基础](../scoop.text.backend/README.md)
