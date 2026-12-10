# 发行索引 schema 3

每次发行发布固定的 `manifest.toml`。安装器默认选择一个宿主工具链及其默认目标。用 `target add <triple>` 增加目标，用 `component add tooling` 单独安装编程 skill 与 VSIX。以下示例沿用 `0.1.0-alpha.1` 的 Windows 宿主目标范围。

```toml
schema = 3
release = "1.2.3"
version = "1.2.3"
revision = "<git revision>"
tooling = "tooling"

[hosts.x86_64-pc-windows-gnullvm]
toolchain = "toolchain-x86_64-pc-windows-gnullvm"
default-target = "x86_64-pc-windows-msvc-ucrt"
targets = ["x86_64-pc-windows-msvc-ucrt", "x86_64-w64-windows-llvm-mingw-msvcrt", "x86_64-w64-windows-llvm-mingw-ucrt", "aarch64-unknown-linux-ohos"]

[targets.x86_64-w64-windows-llvm-mingw-ucrt]
target = "target-x86_64-w64-windows-llvm-mingw-ucrt"

[archives.tooling]
path = "scoop-1.2.3-tooling.tar.xz"
size = 12345
sha256 = "<64 lowercase hex digits>"
```

每个宿主和目标保留各自的 `requirements`。同一目标 ID 只引用一份归档，可跨宿主复用。每个目标归档按 triple 安装四种 runtime、四个系统库、目标文档及原生链接输入。MinGW 与鸿蒙目标自带相应 SDK 资源，支持 profiling 的目标同时带采集与反馈构建所需变体。MSVC 目标在宿主上使用 Windows SDK。Apple 宿主的 `ios` 选择同时安装真机和模拟器两个目标。其余 Cone 由 PM 从 registry 获取。

每个归档记录文件名、字节数与 SHA-256。镜像将文件名重写为下载 URL。生产清单要求宿主声明的全部目标及所有归档完整；本地构建只列出所选的目标。组件列表和发布顺序见[发布设计](DESIGN.md)。

## 共享目标集合（设计稿）

后续发行继续使用 schema 3。合并时从顶层 `targets` 的键生成每个 `hosts.<host>.targets`，将该宿主的 `default-target` 排在首位，其余按 canonical triple 的字典序排列。下例用两个宿主和三个目标展示完整的引用关系，省略发行身份、环境要求和归档详情。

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

上述集合相等规则用于新清单的生产和验收。安装器仍按所选版本保存的清单读取目标列表，已发布版本可以保有各自不同的宿主范围。
