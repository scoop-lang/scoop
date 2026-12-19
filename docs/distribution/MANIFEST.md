# 发行索引 schema 3

每次发行发布固定的 `manifest.toml`。安装器默认选择一个宿主工具链及其默认目标。用 `target add <triple>` 增加目标。以下示例沿用 `0.1.0-alpha.1` 的 Windows 宿主目标范围。

```toml
schema = 3
release = "1.2.3"
version = "1.2.3"
revision = "<git revision>"

[hosts.x86_64-pc-windows-gnullvm]
toolchain = "toolchain-x86_64-pc-windows-gnullvm"
default-target = "x86_64-pc-windows-msvc-ucrt"
targets = ["x86_64-pc-windows-msvc-ucrt", "x86_64-w64-windows-llvm-mingw-msvcrt", "x86_64-w64-windows-llvm-mingw-ucrt", "aarch64-unknown-linux-ohos"]

[targets.x86_64-w64-windows-llvm-mingw-ucrt]
target = "target-x86_64-w64-windows-llvm-mingw-ucrt"

[archives.target-x86_64-w64-windows-llvm-mingw-ucrt]
path = "scoop-1.2.3-target-x86_64-w64-windows-llvm-mingw-ucrt.tar.xz"
size = 12345
sha256 = "<64 lowercase hex digits>"
```

从 `0.1.0-alpha.7` 起，归档表只列宿主工具链和目标包，省略顶层 `tooling` 字段。安装器须支持未提供该字段的 schema 3 清单。旧版本继续使用各自的清单。

每个宿主和目标保留各自的 `requirements`。安装器将它读取为字符串键到字符串值的映射。Linux 的 `minimum_libc` 对 GNU 宿主是 2.35，对选用相应开发文件的 GNU 应用是 2.31，对 musl 目标是 1.2.2。构建系统由 `build_system` 单独记录。GTK 与 libadwaita 只在准备桌面依赖时检查，基础工具链和普通应用均无需安装。Wasm 的 `features` 使用逗号分隔的单个字符串。

同一目标 ID 只引用一份归档，可跨宿主复用。原生目标归档按 triple 安装四种 runtime、两个系统库、目标文档及原生链接输入。`wasm32-unknown-wasmgc` 归档在 `lib/<triple>/` 安装 `scoop.core.slib`、`scoop.test.slib` 和 `host.mjs`，在 `docs/<triple>/` 安装目标文档。该目标的运行时由引擎提供。MinGW 与鸿蒙目标自带相应 SDK 资源，支持 profiling 的目标同时带采集与反馈构建所需变体。MSVC 目标在宿主上使用 Windows SDK。具备完整 `ios` 组合的宿主可以同时安装真机和模拟器两个目标。其余 Cone 由 PM 从 registry 获取。

每个归档记录文件名、字节数与 SHA-256。R2 发布时将文件名重写为相对于版本索引的下载路径，保留其余字段。生产清单要求宿主声明的全部目标及所有归档完整；本地构建只列出所选的目标。组件列表和发布顺序见[发布设计](DESIGN.md)。

## 共享目标集合

新发行继续使用 schema 3。合并时从顶层 `targets` 的键生成每个 `hosts.<host>.targets`，将该宿主的 `default-target` 排在首位，其余按 canonical triple 的字典序排列。下例用两个宿主和三个目标展示完整的引用关系，省略发行身份、环境要求和归档详情。

```toml
[hosts.aarch64-apple-darwin]
toolchain = "toolchain-aarch64-apple-darwin"
default-target = "aarch64-apple-darwin"
targets = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc-ucrt", "x86_64-w64-windows-llvm-mingw-ucrt"]

[hosts.x86_64-pc-windows-gnullvm]
toolchain = "toolchain-x86_64-pc-windows-gnullvm"
default-target = "x86_64-pc-windows-msvc-ucrt"
targets = ["x86_64-pc-windows-msvc-ucrt", "aarch64-apple-darwin", "x86_64-w64-windows-llvm-mingw-ucrt"]

[targets.aarch64-apple-darwin]
target = "target-aarch64-apple-darwin"

[targets.x86_64-pc-windows-msvc-ucrt]
target = "target-x86_64-pc-windows-msvc-ucrt"

[targets.x86_64-w64-windows-llvm-mingw-ucrt]
target = "target-x86_64-w64-windows-llvm-mingw-ucrt"
```

两个宿主选择 MinGW UCRT 时都解析到同一条 `archives.target-x86_64-w64-windows-llvm-mingw-ucrt`，共用 URL、大小与 SHA-256。只有发行同时含 iOS 真机和模拟器时，才为所有宿主生成同一份 `ios` 组合。工具和 SDK 需求见[跨宿主目标设计](SHARED-TARGETS.md)。

组装正式清单时，每个作业把本次选定的全部宿主作为重复的 `--release-host` 参数传给打包和合并入口。宿主片段的 `planned-targets` 记录写入宿主包的目标顺序，目标片段的 `producer` 记录构建作业。合并器用它们核对计划、生产者和默认项，最终清单省略这两个字段。使用 `--local` 合并局部产物时，只列实际提供的目标。只有一个 iOS 目标时仍能单独安装它。

R2 发布索引按组件分配路径。共享目标使用 `<版本>/targets/<文件名>`，宿主工具链使用 `<版本>/<平台>/<文件名>`，平台为 `macos`、`linux` 或 `windows`。同一目标的下载路径和摘要只在顶层归档表中出现一次。

上述集合相等规则用于新清单的生产和验收。安装器仍按所选版本保存的清单读取目标列表，已发布版本可以保有各自不同的宿主范围。

## R2 发布入口

安装器默认从 `https://release.scoop-lang.org/versions/<version>.toml` 读取精确版本。该索引继续使用 schema 3；例如共享目标的 `archives.<id>.path` 为 `../<version>/targets/<文件名>`，相对于索引 URL 解析后指向同一发行的归档。GitHub Release 保留打包时的 `manifest.toml` 及原归档文件名。

[根目录的 `latest.toml`](https://release.scoop-lang.org/latest.toml) 使用独立的 schema 1，指向最近一次在 R2 完成归档和固定索引上传的工具链版本，包含预发布版本。

```toml
schema = 1
release = "1.2.3"
manifest = "versions/1.2.3.toml"
```

发布工作流先将归档上传到 GitHub Release 草稿，再依次上传 R2 的全部归档、固定版本索引和根目录 `latest.toml`，最后公开 GitHub Release。归档或固定索引上传失败时不更新 `latest.toml`，可以重新运行失败的发布作业。GitHub 仍将预发布版本标为 prerelease，保留 GitHub 自身的稳定版入口。

版本归档和固定索引使用 `Cache-Control: public, max-age=31536000, immutable`；可变的 `latest.toml` 使用 `Cache-Control: no-cache`。工具链的根目录索引与安装器自身的 `installers/latest.toml` 独立。
