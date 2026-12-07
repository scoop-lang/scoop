# scoop.os.nix

Unix 文件系统扩展库，为 `scoop.platform.fs.Path` 提供原生文件身份、所有者及 FIFO 操作。适用于提供 Unix 文件接口的目标，跨平台的基本文件访问仍使用 `scoop.platform`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| Unix metadata | `Path.unixMetadata`、`UnixFileMetadata` |
| 命名管道 | `Path.createFifo` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.platform" = "0.1.0"
"scoop:scoop.os.nix" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.platform.fs.Path
import scoop.os.nix.fs.unixMetadata

val metadata = Path.fromString(".").unixMetadata()

val owner = metadata.userId

val inode = metadata.inode
```

## 使用约定

`unixMetadata(followLinks = false)` 查询末尾 symlink 本身；默认跟随它。结果同时保留基本 metadata、uid／gid、设备号、inode 和链接数。

`createFifo(mode)` 使用操作系统权限位并受进程 umask 影响。所有 I/O 失败按实际平台错误报告。跨平台项目应通过目标条件选择该依赖及导入它的源码。

## 示例与参考

- [Unix 扩展规范](../../../docs/specs/SCOOP-OS-SPEC.md#unix-文件系统)
- [平台文件接口](../scoop.platform/README.md)
