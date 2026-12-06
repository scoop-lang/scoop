# scoop.os.windows

Windows 注册表读取扩展。它通过进程的原生注册表视图读取当前用户或本机设置，返回保留 Windows 文本表示的 `OsString`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 选择注册表根 | `RegistryHive.CurrentUser`、`RegistryHive.LocalMachine` |
| 读取 32 位整数 | `readDwordOrNone` |
| 读取字符串 | `readStringOrNone` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.0"
"scoop:scoop.os.windows" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.os.windows.registry.RegistryHive
import scoop.platform.system.OsString

val value = RegistryHive
    .CurrentUser
    .readDwordOrNone(
        OsString.fromString("Software\\Example"),
        OsString.fromString("Enabled")
    )
```

## 使用约定

仅用于 Windows 目标。缺失的键或值返回 `None`；类型不匹配、访问失败和非法名称按对应错误报告。子键与值名不能包含 NUL。

本库提供读取能力，应用选择要查询的具体键。跨平台配置应显式分离 Windows 入口与其他平台实现。

## 示例与参考

- [Windows 注册表规范](../../../docs/specs/SCOOP-OS-SPEC.md#windows-注册表)
- [平台字符串](../scoop.platform/README.md)
