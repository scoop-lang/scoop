# 发行索引 schema 2

本文描述当前可用的 schema 2。下一轮拟议的 schema 3、安装选择及切换顺序见[发布组件设计](DESIGN.md#构建索引和安装器)。

每次发行发布固定的 `manifest.toml`。安装器按记录的归档 ID 解析组件。下面是 Apple Silicon 宿主的索引节选，完整索引还列出其他目标和每个引用的归档。

```toml
schema = 2
release = "1.2.3"
version = "1.2.3"
revision = "<git revision>"
sources = "sources"
tools = "tools"
vendor-llvm = "vendor-llvm"

[hosts.aarch64-apple-darwin]
default-target = "aarch64-apple-darwin"
targets = ["aarch64-apple-darwin", "x86_64-apple-darwin", "aarch64-apple-ios", "aarch64-apple-ios-sim", "aarch64-unknown-linux-ohos"]
ios = ["aarch64-apple-ios", "aarch64-apple-ios-sim"]
bin = "bin-aarch64-apple-darwin"

[targets.aarch64-apple-ios]
base = "lib-base-aarch64-apple-ios"
gui = "lib-gui-aarch64-apple-ios"
vendor-base = ["vendor-base-common", "vendor-backtrace"]
vendor-gui = ["vendor-gui-common"]

[targets.aarch64-apple-darwin]
base = "lib-base-aarch64-apple-darwin"
gui = "lib-gui-aarch64-apple-darwin"
profiling = "lib-profiling-aarch64-apple-darwin"

[targets.aarch64-unknown-linux-ohos]
base = "lib-base-aarch64-unknown-linux-ohos"
gui = "lib-gui-aarch64-unknown-linux-ohos"
native = "native-aarch64-unknown-linux-ohos"
vendor-base = ["vendor-base-common", "vendor-backtrace"]
vendor-gui = ["vendor-gui-common", "vendor-gui-hmos"]

[archives.tools]
path = "scoop-1.2.3-tools.tar.xz"
size = 12345
sha256 = "<64 lowercase hex digits>"
```

默认安装选择宿主 `bin`、全局 `tools` 和 `sources`、所选目标的 `base` 与必需的 `native`。各目标的 `requirements` 记录对应 OS、SDK 与 ABI 的要求。GUI 可单独追加，安装器同时选取同目标的 base。Apple Silicon 的 `ios` 可一次选择两套目标的 base 与 GUI。musl 提供 base。

`profiling` 是同 target 的可选完整模板/采集组件，缺省安装不选择它。引用存在时，归档提供 Profiling/full 与 Release/full 两套系统库、训练位置映射、profiling runtime 和目标 compiler-rt profile archive；两套库均包含该目标所有系统 Cone。它依赖同 target 的 base 及原有必要 native 组件；使用 GUI 的 native 资源仍需 gui。不存在引用表示这个 release/target 未提供该组件。追加、移除与升级沿既有组件选择，不把它当作新的 target 或版本。

`component add vendor-base --target T` 和 `component add vendor-gui --target T` 按数组选择上游源码。多个目标共用的归档只下载一次，最后一个使用它的选择撤销时才删除。整组 `vendor` 包含可选的宿主 `vendor-llvm` 以及已选目标和库对应的上游源码。更新时继承这些选择。

每个归档对应一个 `manifest-<组件 ID>.toml`。宿主片段声明可消费的目标，base 片段声明目标所需的其他组件。共享作业只生产一次 tools、sources 和原始 vendor 源码。鸿蒙目标的三个机器包由 Apple Silicon 生产，四个宿主引用相同的 ID。发布时按本次作业的清单收集归档及片段，检查发行身份、引用、文件和大小，最后更新固定索引。每个归档的 SHA-256 在生成时计算。[构建设计](COMPONENT-BUILD-DESIGN.md) · [发行工作流](../../.github/workflows/release.yml)

本地按组件汇总时，`package_manifest.py --local` 需要宿主、tools、sources、所选目标的 base 和运行该目标所需的 native。GUI 二进制已归档即可列入索引，每组 vendor 源码所需的归档齐全后即可单独列入。iOS 整组在真机和模拟器的基础库与 GUI 都具备时提供。正式发行仍核对全部计划归档。

官网镜像先上传归档，再发布 `versions/<版本>.toml`。最后更新的 `latest.toml` 是独立的指针格式。

```toml
schema = 1
release = "1.2.3"
manifest = "versions/1.2.3.toml"
```

追加组件使用已安装版本的固定索引。离线或私有镜像可传入本地或 HTTP(S) manifest。
