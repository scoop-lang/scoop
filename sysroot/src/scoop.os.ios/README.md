# scoop.os.ios

iOS 应用状态扩展，提供 UIKit 受保护数据可用性的即时查询。用于需要根据设备锁定状态决定何时访问受保护文件的应用。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 查询受保护数据 | `isProtectedDataAvailable` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.os.ios" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.os.ios.app.isProtectedDataAvailable

val available = isProtectedDataAvailable()
```

## 使用约定

仅用于 iOS 真机或模拟器目标。返回当前 UIKit 状态；它不会自动观察后续变化，也不会改变文件保护级别。应用从宿主生命周期或自己的事件路径决定查询时机。

## 示例与参考

- [iOS 受保护数据规范](../../../docs/specs/SCOOP-OS-SPEC.md#ios-受保护数据)
- [iOS 应用工具](../../../tooling/scoop-ios/README.md)
