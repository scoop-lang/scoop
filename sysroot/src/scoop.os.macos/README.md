# scoop.os.macos

macOS FSEvents 目录订阅库。`DirectoryWatch` 观察目录树的后续变化，返回原始事件路径、事件 ID 与 flags，适合文件索引和目录刷新。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 订阅目录树 | `DirectoryWatch.open` |
| 读取批次 | `DirectoryWatch.nextBatch`、`DirectoryEvent` |
| 结束订阅 | `DirectoryWatch.close` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.0"
"scoop:scoop.os.macos" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.os.macos.fsevents.DirectoryWatch
import scoop.platform.fs.Path

fun watchOnce(root: Path) {
    DirectoryWatch.open(root).use { watch -> val events = watch.nextBatch() }
}
```

## 使用约定

仅用于 macOS 目标。订阅从创建时刻开始；FSEvents 可以合并相邻变化，调用方应根据原始 flags 决定是否重新扫描目录。

`nextBatch` 是同步等待，关闭会唤醒待处理的读者。可从其他线程关闭 watch，订阅使用与错误处理继续遵守其声明合同。

## 示例与参考

- [macOS 目录事件规范](../../../docs/specs/SCOOP-OS-SPEC.md#macos-目录事件)
- [平台文件接口](../scoop.platform/README.md)
