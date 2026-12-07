# scoop.compression

压缩库，在同一个 Cone 中提供内存、增量、同步流和异步流接口。支持 gzip、zlib、raw DEFLATE、Brotli 与 zstd，默认通用压缩使用 zstd level 3。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 内存转换 | `compress`、`decompress`、格式 options |
| 增量 codec | `CompressionEncoder`、`CompressionDecoder` |
| 同步流 | `CompressionSource`／`Sink`、`DecompressionSource`／`Sink` |
| 异步流 | `scoop.compression.asyncio` 的 Async Source／Sink |
| 复制与统计 | `compressTo`、`decompressTo`、`totals` |
| WebSocket 压缩 | `DeflateMessageEncoder`／`Decoder` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.compression" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.compression.*

fun main() {
    val bytes = "Hello，Scoop".toByteArray()
    val encoded = compress(bytes, CompressionOptions.Gzip(GzipOptions()))
    val decoded = decompress(encoded, DecompressionOptions(CompressionFormat.Gzip))
    println(String.fromUtf8(decoded))
}
```

## 使用约定

解压格式显式选择；Automatic 控制选定格式的连续 frame／member 处理，不猜测格式。maxOutputBytes 限制实际解压字节，zstd 的字典与窗口参数只适用于 zstd。

流适配器默认借用上下游，takeOwnership 才交付关闭责任。flush 推进当前输出，finish 写出或校验格式结束并排空结果；close 释放资源，不替未完成流补写结束标记。

异步 package 与同步入口共用格式和增量算法。I/O 等待会挂起，编码计算仍是本地工作，短读写和背压按真实游标推进；取消路径只收尾，不强行继续 finish。

## 示例与参考

- [内存与文件流示例](examples/README.md)
- [压缩规范](../../../docs/specs/SCOOP-COMPRESSION-SPEC.md)
