# Registry 发布与管理设计

更新于 2026-12-17。PM 和发布工具使用格式 2，增加包版本的目标范围和按 triple 获取的随包静态库。相关进度与用法见[包格式合同](../specs/SCOOP-PACKAGE-SPEC.md#91-按目标分发随包静态库)、[M63 实施记录](PROGRESS.md)和[R2 发布命令](../../tooling/registry/README.md)。

## 1. 正式 registry 的地址和职责

正式 registry 由 Cloudflare R2 bucket 托管。消费者的 base URL 为 `https://registry.scoop-lang.org/`，PM 通过普通 HTTP GET 读取格式 2 的配置、包索引和选中版本的归档。bucket 中当前的包索引记录已经发布的版本。

| 部分 | 职责 |
| --- | --- |
| 库的源码仓库 | 维护 Cone.toml、源码、测试和各目标的原生输入 |
| `scoop pm package` | 展开发布清单，生成共享源码归档和各 triple 的静态库归档，按指定目标检查独立 Cone |
| `scoop pm registry` | 从实际归档生成单包索引，检查候选目录，处理版本的撤回和恢复 |
| 维护者或发布 CI | 从 R2 读取当前包索引，在临时目录调用 PM，将本次归档和索引依序写入同一 bucket |
| 消费者 | 按目标求解和锁定版本，复用共享源码，按需下载该 triple 的静态库 |

项目可将以下配置写入根清单，让普通 registry 依赖选用正式站点。`scoop:*` 裸版本沿用 sysroot 规则。希望从该站点取得某个 `scoop:*` 包时，在该依赖上显式给出同一 `registry` URL。

```toml
[registry]
default = "https://registry.scoop-lang.org/"
```

维护端使用 R2 的 S3 API endpoint、bucket 名和本机或 CI 的写入身份。消费者清单和锁文件只保存公开 base。[R2 接入说明](../../tooling/registry/README.md)

## 2. 已实现的读取协议

已实现的消费者包括：

- `config.json`、`packages/<group>/<name>.json` 和按索引 URL 获取 tar.zst；
- 根据 metadata 求解，仅下载选中的版本；
- 首次下载摘要校验、归档读取、展开清单与索引匹配；
- lock、撤回版本的选择规则、离线使用和跨项目共享缓存。

对应实现主要位于 `compiler/pm/src/sources/registry/`。`RegistryIndex`／`RegistryVersion` 已有完整数据结构，`published_manifest` 已能检查独立发布清单并导出生产依赖。`compiler/manifest/src/package.rs` 已定义 `PublishConfig`，解析器已经接受 include、exclude 和文件映射。

格式 2 的索引、版本级目标筛选、锁定、静态目录管理以及按需获取与链接已实现。作者侧 package 命令见 §3。目标版本求解、锁定和获取的职责见 [PM 设计](DESIGN.md#21-按目标求解和获取静态库)。

另外有两个现有约束必须反映在设计中：

1. 客户端比较已发布 metadata 时，只有 `yanked` 可以不同；archive URL 也必须保持。新环境使用旧 lock 时仍可能读取旧版本的索引，因此必须同时保留索引记录和归档。
2. 已有格式 1 拒绝未知字段。新版站点的 `config.json` 使用 `{"format":2}`，每包索引也使用格式 2。展示信息由独立目录与版本详情承载，见 §7。

消费者下载进度见[包管理设计 §2.2](DESIGN.md#22-下载进度与锁文件更新)。服务端可用 Content-Length 提供归档总量，未给长度时 PM 按实际读取量显示速率，无需额外 HEAD 请求或索引字段。源码归档和按 triple 选择的原生归档分别计量。

## 3. 作者如何准备一个版本

### 3.1 打包与检查

以下命令选择工作区中的一个库，根选择沿用 workspace／`-p` 规则。

```sh
scoop pm package -p org.example:json --list
scoop pm package -p org.example:json --check
```

`--list` 展示最终文件清单和改写后的 Cone.toml，不写归档、不调用编译器。为了固定 Git 依赖，它可能需要获取原声明的 commit；支持复用来源匹配的 lock 和已有 Git 缓存，不能把它描述为始终无需获取来源的操作。

普通 package 完成清单转换、文件选择与归档生成。`--check` 将最终的共享源码归档和检查目标所需的原生归档按包内路径解到临时 Cone，按发布清单解析依赖并创建临时 lock，再调用普通 driver 做一次 release、locked 构建。检查使用随包输入和正式依赖来源。

检查的 target 必须明确记录；默认本机，也可显式指定一个 target。跨平台项目在其支持的目标上运行相应检查，打包器不推导“支持所有平台”的结论。库行为测试仍通过普通 `scoop test` 完成，默认 package 不隐式运行测试。

每个版本输出一份 `target/package/<group>/<name>/<version>.tar.zst` 共享源码归档。对有随包静态库的每个 triple，另生成相邻的 `<version>/<triple>.tar.zst`。`--list` 按归档展示成员。完整打包始终生成所有已声明的目标归档。`<version>.json` 供作者预览，registry add 从实际提交的归档生成索引。

各归档使用稳定文件顺序、固定 tar 时间／owner／mode 和明确的压缩设置。同一工具与输入应得到确定结果。提交和部署使用本次打包得到的同一组文件。

### 3.2 发布清单的转换

| 开发时的声明 | 归档中的形式 |
| --- | --- |
| workspace 继承 | 展开为独立 Cone 的实际字段与依赖 |
| 普通 registry 依赖 | 每条都固定完整 registry URL，保留版本要求 |
| path 依赖 | 必须有发布版本要求与可确定的默认 registry，转换为该 registry 的依赖 |
| Git／GitHub 依赖 | 固定原来源的完整 commit；缺少版本要求时补入该 commit 清单的精确版本 |
| 无显式来源的 scoop 系统库 | 保留 sysroot 来源；隐式 core 在索引展开为精确边 |
| artifact 依赖 | 报错，由作者改为明确的源码来源 |
| workspace、overrides、publish 和本地 lock | 不作为消费者配置进入归档 |

生产与测试依赖都完成转换；索引只导出生产依赖。测试依赖不会变成消费者的传递生产依赖。

发布前需要的依赖版本应已可从其正式来源取得。首版按依赖顺序发布互相依赖的新版本：先发布底层库并部署成功，再检查和发布上层库。`package --workspace` 可以生成多个归档，但不隐式递归发布，也不承诺多个包同时生效。

### 3.3 文件与 native 输入

沿用包管理规范第 9 节的默认文件集、include／exclude 和 `[[publish.files]]` 映射。归档根直接包含独立 Cone.toml；源码、测试和 native 条件分支完整保留，不按打包主机截取文件集。

第 9 节的打包规则覆盖以下清单输入。

- 生产与测试源码选择、native.sources、路径形式的 native.include、readme，以及 Windows 的 rc 输入；
- 现有 native argv 规则已识别的 include／forced-include 路径参数，包括相应的 Windows 参数；
- sysroot 相对 include 和逻辑 native libraries 保持原有含义，不复制宿主 SDK 或系统库；
- 源码内 includeStr／includeBytes／includeDir、C 头文件和 RC 中的相对资源关系，由作者保留相应文件布局。打包器不扫描并改写源码字符串或实现另一套预处理器；
- bundle 是外部工具的 metadata。PM 保留表，作者显式纳入其配置及资源；PM 不解析整套 bundle 配置，也不把源码包检查描述为应用安装包检查。

已识别路径不能转换为可独立使用的包内路径或现有逻辑系统输入时，定位到具体声明报错。对任意源码文本、工具 metadata 或宏参数不作“已证明全部路径可移植”的承诺，实际编译与应用打包仍按各自职责报告输入错误。

文件映射保留相对目录关系；symlink 按实际目标读取，归档只写普通文件／目录。必要的路径边界、映射冲突和遍历循环检查沿用普通 I/O 职责，不检查 owner、权限或文件系统来源。

### 3.4 按 triple 发布静态库

例如 `org.example:draw:1.4.0` 使用两份 Skia 静态库。以下是完整的 Cone 清单。作者使用 Scoop 目标目录中的 canonical triple，真机和模拟器分别声明。

```toml
schema = 1

[cone]
group = "org.example"
name = "draw"
version = "1.4.0"
kind = "library"
supported-targets = ["aarch64-apple-ios", "aarch64-apple-ios-sim"]

[[native.libraries]]
name = "scoop_skia"
kind = "static"

[native.libraries.files]
aarch64-apple-ios = "native/ios/libscoop_skia.a"
aarch64-apple-ios-sim = "native/ios-sim/libscoop_skia.a"
```

`supported-targets` 约束整个版本，省略时版本可参与任一目标的求解。空数组、重复、未知 triple 或别名在声明处报错。`files` 为已启用的静态库指定具体文件。上述两个目标都启用了 `scoop_skia`，因此两项都必须提供。只在部分支持目标使用某库时，用该条目的 `when` 限定生效范围。目标上的普通系统库仍可用已有的逻辑库声明。

同一 triple 的文件还需满足实际链接目标的 ABI。例如 macOS 归档内目标文件声明的最低部署版本须不高于应用使用的部署版本。PM 按 triple 选包，这项检查由现有链接器完成。

打包器先按 §3.3 生成文件清单。共享源码归档保存展开后的完整 Cone.toml、源码、头文件和资源。把 `files` 引用的静态库从共享清单划入各自的目标归档，归档成员使用清单中的包内相对路径。同一 triple 启用的多份 `.a` 共用一个归档。缺少应交付的文件或被 `publish.exclude` 排除时，指出对应 triple 和路径。没有随包静态库的目标只消费共享源码。

以下是发布到 `packages/org.example/draw.json` 的索引。示例摘要用于展示字段间的对应关系，发布工具使用各自压缩归档的实际 SHA-256。

```json
{
  "format": 2,
  "group": "org.example",
  "name": "draw",
  "versions": [{
    "version": "1.4.0",
    "kind": "library",
    "supported-targets": ["aarch64-apple-ios", "aarch64-apple-ios-sim"],
    "dependencies": [
      {"key": "scoop:scoop.core", "version": "=0.1.0", "source": {"kind": "sysroot"}}
    ],
    "archive": "archives/org.example/draw/1.4.0.tar.zst",
    "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
    "native-archives": {
      "aarch64-apple-ios": {
        "archive": "archives/org.example/draw/1.4.0/aarch64-apple-ios.tar.zst",
        "sha256": "1111111111111111111111111111111111111111111111111111111111111111"
      },
      "aarch64-apple-ios-sim": {
        "archive": "archives/org.example/draw/1.4.0/aarch64-apple-ios-sim.tar.zst",
        "sha256": "2222222222222222222222222222222222222222222222222222222222222222"
      }
    },
    "yanked": false
  }]
}
```

每个版本的 `archive` 和 `sha256` 必填。索引按清单原样保留可选的目标限制。`native-archives` 只列有随包静态库的 triple，纯源码版本省略整个表。所有归档 URL 均相对于 registry base 解析，也可使用显式 HTTP(S) URL。索引只公布求解与下载需要的信息，逻辑库名和文件路径由共享清单提供。

### 3.5 scoop.ui 系列如何采用

`scoop.ui` 本身包含 Scoop 和 C++ 源码，并依赖 `scoop.graphics` 等 Cone。各层可独立发布版本；需要从 registry 取得的 `scoop:*` 依赖在发布清单中显式给出 registry URL，裸版本按既有规则由 sysroot 提供。由实际拥有归档的一层声明 `files`，传递消费者无需逐层重复列出同一个文件。[scoop.ui 清单](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/Cone.toml)

对仓库现有清单执行 `package --list` 时，`scoop.ui.component.desktop` 可直接列出发布文件。`scoop.ui` 和 `scoop.graphics` 都通过 path 声明了测试依赖 `scoop.tests:graphics-native:0.1.0`。给这两个 Cone 的发布环境配置默认 registry 后，两份清单都能独立展开。正式发布时还需让该测试库在指定来源可取，测试依赖只进入发布清单。

例如当前 `scoop.graphics` 声明了逻辑库 `scoop_skia` 和 sysroot 相对的 Skia 头文件。若迁为自带静态库，该版本应列出真实提供的 triple、指定 `kind = "static"` 并为各目标填写 `files`。需要随包分发的头文件进入共享源码归档；继续使用 sysroot 的头文件则由对应 SDK 提供。系统 framework 和其他系统库保留原声明。包对支持目标的承诺取自作者声明，PM 按当前 triple 检查整个传递闭包。[scoop.graphics 清单](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/Cone.toml)

## 4. 本地 registry 管理接口

开发时可直接发布到用户目录的格式 2 仓库。下例假设工作区包含库 `org.example:util` 与可执行工具 `org.example:lint`。

```sh
scoop pm publish --workspace --registry local
scoop install org.example:lint --registry local
scoop pm add org.example:util ../consumer --version 1.0.0 --registry local
```

`local` 固定指向 `$SCOOP_HOME/registry`，默认是 `~/.scoop/registry`。PM 直接读写配置、索引和相对路径归档，无需启动服务器。发布可用 `-p group:name` 选择成员，首次自动初始化仓库。带版本要求的 path 依赖会指向 local，用户需一并发布相应成员。每个版本只能发布一次。发布不改变默认来源，也不安装工具。详见[本地发布合同](../specs/SCOOP-PACKAGE-SPEC.md#92-发布到本机仓库)。

维护者也可在指定的本地静态目录运行以下命令。

| 命令 | 行为 |
| --- | --- |
| `registry init --root <dir>` | 创建格式 2 的静态目录，已有相同配置可直接报告已初始化 |
| `registry add --root <dir> <archive>` | 读取共享源码归档的展开清单，按其中的文件映射从相邻的 `<version>/` 导入各目标归档。一次发布该版本的完整记录 |
| `registry yank/unyank --root <dir> <coordinate>` | 只更新指定完整版本的撤回状态；相同状态直接成功，缺少版本报错 |
| `registry reindex --root <dir>` | 按已发布的单包索引重建搜索目录并补齐缺失详情 |
| `registry check --root <dir> --against <base-dir>` | 检查候选目录相对于已接纳目录的变化；只读取本次新增归档来完成归档／manifest 检查 |

统一通过 `scoop pm registry …` 或 `scoop-pm registry …` 调用。这里不增加远端上传命令或 PM 内登录功能。消费者用 `scoop pm search` 和 `scoop pm info` 发现包。

例如：

```sh
scoop pm registry init --root ../registry-staging
scoop pm registry add --root ../registry-staging \
  target/package/org.example/json/1.4.3.tar.zst
scoop pm registry yank --root ../registry-staging org.example:json:1.4.3
```

管理命令通过 `--root` 选择静态目录。部署时只复制公开文件，省略本地写入协调使用的 `.scoop/`。

```text
public/
  config.json
  packages/org.example/json.json
  archives/org.example/json/1.4.3.tar.zst
  packages/org.example/draw.json
  archives/org.example/draw/1.4.0.tar.zst
  archives/org.example/draw/1.4.0/aarch64-apple-ios.tar.zst
  archives/org.example/draw/1.4.0/aarch64-apple-ios-sim.tar.zst
  metadata/org.example/json/1.4.3.json
  packages.json
  index.html
```

add 从源码归档导出坐标、生产依赖和支持范围，核对每个新目标归档的成员与该目标声明的文件集合，并记录每个归档的 URL 和摘要。默认使用上述相对目录。对于示例中的 draw，只有共享归档、真机归档和模拟器归档都已就位，才能原子更新包索引。

### 4.1 更新、冲突与失败

add 在普通文件锁内更新对应包索引，保留全部旧版本，避免并发添加不同版本时丢失记录。已存在的完整版本报“已存在”，不提供覆盖选项，撤回后也不能重用版本。远端发布重试复用同一次打包所得的归档，基于当前包索引重新应用变更。

归档先写临时文件并完成正常读取，然后放到最终位置；索引通过同目录临时文件替换。失败不能让索引指向不完整归档。若归档已落盘而索引更新失败，可以留下未引用归档；重试仅针对该未发布候选确认相同字节后继续，不覆盖索引中已存在的版本。

`registry check --build-target <triple>` 可在已展开的候选中构建支持该目标的新增版本，使用独立 Cone 和临时 lock。普通 check 比较两个目录的 config／包索引和文件变更：旧版本不得删除或改变固定字段，允许 yanked 变化；新增版本必须有匹配归档。check 同时拒绝直接修改或删除旧归档路径。该检查复用已有格式和 published_manifest 规则，不建立第二套依赖语义检查，不重新下载或解包所有未变化的旧版本。

## 5. 向 R2 发布版本

1. 作者测试源码，在目标工具链上运行 `scoop pm package --check --target <triple>`。上层 Cone 所依赖的新版本先从对应来源发布。
2. 维护者取得作者检查过的共享归档和相邻的目标归档目录，运行发布工具的 `add`。工具读取桶中的 `config.json` 和该包的当前索引，调用 `scoop-pm registry add` 验证全部新归档并生成候选索引。包坐标取自归档中的独立 Cone。
3. 先上传共享源码和所有目标归档，再上传版本详情，每个对象使用 `If-None-Match: *`。全部成功后，对已有包使用刚读取的 ETag 条件替换索引，首次发布该包时只在索引不存在时创建。此时消费者即可按锁定的 URL 取得归档。
4. 撤回和恢复使用 `yank`、`unyank`，同样从 R2 当前索引应用变更。以上操作最后自动更新搜索目录。源码仓库可以用已有 CI 执行上述命令。

本地静态目录的检查命令见 §4。正式站点的命令、环境变量和对象键示例见 [R2 发布指南](../../tooling/registry/README.md)。

## 6. 部署与版本管理规则

### 6.1 对象地址与缓存

`config.json`、`packages/<group>/<name>.json` 和 `archives/…` 直接作为桶根下的对象键。格式 2 的源码和原生归档都以公开 base 为解析起点，例如模拟器归档位于 `https://registry.scoop-lang.org/archives/org.example/draw/1.4.0/aarch64-apple-ios-sim.tar.zst`。包名和版本仅作布局示例。

配置、稀疏索引和浏览页使用 `Cache-Control: no-cache`，搜索目录使用 `public, max-age=3600, stale-if-error=86400`，不可变详情和归档可长期缓存。公开域名按请求的对象键返回数据，缺件返回 404。消费者也可按响应头条件刷新目录。客户端的摘要取自实际 tar.zst 字节，ETag 用于更新时比较桶中索引的版本。[Cloudflare R2 条件写入](https://developers.cloudflare.com/r2/api/s3/api/#object-level-operations)

### 6.2 生命周期

| 操作 | 对已发布数据和消费者的影响 |
| --- | --- |
| 发布新版本 | 新增一个完整版本；普通有效 lock 不自动更新 |
| 修复代码、依赖、遗漏文件，或调整支持的 triple／静态库 | 发布新版本，既有版本保留原目标集合及全部归档 URL 与摘要 |
| yank | 只改变 yanked；新选择排除，旧 lock 继续可用，`--precise` 不绕过撤回 |
| unyank | 恢复可被新解析选中；归档与其他 metadata 保持 |
| 修改介绍或维护联系人 | 清单变更发布新版本，网页装饰可单独更新 |
| 更换代码托管位置 | 更新可变说明及后续版本，保留既有来源与归档地址 |
| 废弃一个包 | 页面说明替代方案，可撤回相关版本；保留全部记录和归档 |
| 更名或改变坐标 | 按新 key 发布，由作者提供迁移说明；不自动别名或换绑依赖 |

不把物理删除版本作为常规管理命令。撤回状态只有在客户端进行相关新解析并取得更新索引时才影响选择，不主动使已有缓存或 lock 失效，也不承诺离线客户端立即得知撤回。

### 6.3 失败与重试

归档上传中断时，该包的公开索引仍指向之前的版本。重跑 `add` 时使用同一批归档：若对象已存在，发布工具读取该对象比对 SHA-256；相同则继续，不同则报告对象键并停止。索引的条件写入冲突表示另一位维护者已经更新了这个包。重跑操作会读取最新索引，保留其他版本以及撤回状态。

已发布版本有问题时，维护者撤回该版本并发布修复版。撤回后原索引记录和归档继续为已有 lock 服务。浏览页可以单独重新生成。

## 7. 浏览页面与包发现

保留浏览器读取的 schema 1 路径数组和展示配置，使用独立的 search 版本标记可检索目录。网站可继续按 path 打开稀疏索引。PM 的搜索在客户端完成，按包和版本延迟加载长介绍。目录、详情、排序和 JSON 示例字段见[包管理规范 §8.4](../specs/SCOOP-PACKAGE-SPEC.md#84-包发现)。

选用 [Cargo](https://doc.rust-lang.org/cargo/reference/manifest.html) 的简述、README、分类与关键词分工，沿用 Scoop 的显式 workspace 继承。[npm](https://docs.npmjs.com/cli/v11/configuring-npm/package-json/) 与 [Python 项目元数据](https://packaging.python.org/en/latest/specifications/pyproject-toml/) 的结构化联系人和多作者写法适合个人与组织。长介绍允许显式覆盖，通常只需维护 README。逐版保留简短字段可以在目标过滤后准确介绍实际选中的版本。当前目录规模适合一次获取紧凑 JSON，无需额外服务。

本地 PM 按包锁定发布，在短暂的目录锁内替换对应项。`scoop pm registry reindex --root <目录>` 以所有单包索引为准重建，复用已有详情。缺少详情时从对应共享源码归档提取独立清单与 README，不需要目标归档或重发版本。旧网页的手工简介只在作者没有提供时补充，分类和图标配置随路径保留。

R2 工具以单包临时目录调用同一 PM。正常发布复用已有版本的短字段，无需逐版获取历史详情或归档。提交稀疏索引后重新读取全局目录和该包的最新稀疏索引，只合并对应 path。使用目录原 ETag 或首次创建条件，冲突时从最新数据重试，避免同包的旧发布覆盖后来的撤回。重建也在列举前读取目录 ETag，冲突后重新列举。稀疏索引提交后目录更新失败可重跑同一发布或执行 `reindex`，未提交的归档不参与重建。`site` 保留自定义首页，可另行生成静态页面，正常发布无需调用它。[操作与迁移](../../tooling/registry/README.md)

客户端使用 [HTTP 缓存规则](https://www.rfc-editor.org/rfc/rfc9111.html) 和 [stale-if-error](https://www.rfc-editor.org/rfc/rfc5861.html) 处理时效和临时错误。显式离线时按用户要求查看磁盘上的历史副本，状态不刷新。

## 8. 实施顺序与验收

R1 至 R4 从本地文件绑定推进到正式 PM 链接。R5 交付 R2 发布工具，生产启用以公开站点的实际读取结果为准。各平台的验收记录见 [实施记录](PROGRESS.md)。

| 阶段 | 交付内容 | 代表性验收 |
| --- | --- | --- |
| R1 清单与本地链接（已实现） | manifest 解析 `supported-targets` 和静态库 `files`。PM 在 path／Git 源码上检查支持范围，通过 prepare 向 driver 交付选中的文件绑定。 | 本地应用经传递依赖调用真实 `.a` 中的函数。验证不支持的目标、缺少文件、同名冲突，以及只改 `.a` 后重新链接。 |
| R2 打包与静态目录（已实现） | 实现 `package --list/--check`、发布清单转换、按目标拆包及格式 2 的 `registry init/add/check/yank/unyank`。 | 检查实际 tar 成员和索引，源码包包含各平台源码和头文件，两份目标包各含自己的 `.a`。缺少其中一份时 add 失败，原索引仍可用。纯源码库只生成一份归档。 |
| R3 求解与锁定（已实现） | PM 读取格式 2 索引，按请求的 triple 筛选版本，写入格式 2 的目标 resolution 及可选 `source.native`。 | 以 §3.4 的真机／模拟器例子验证版本回溯、精确要求无解、锁定版本复用和显式更新。HTTP 请求记录显示求解只读索引，`resolve` 只补选中的源码。 |
| R4 按需获取与链接（已实现） | 接通 fetch、prepare、独立目标缓存、driver 传递绑定和原生配套文件交付。 | 实际发布后由新应用 build/run，终端输出来自随包静态库。记录 GET，确认只下载所选版本的源码和当前 triple 的原生归档。第二项目复用缓存，另一 triple 复用同版源码。验证 locked 补取、离线缺件、frozen 命中、摘要错误和并发首次获取。 |
| R5 R2 发布与正式启用 | 维护工具对 R2 增量发布归档、条件更新索引和撤回状态，正式 base 为 `https://registry.scoop-lang.org/`。 | S3 兼容环境验证纯源码包、双目标静态库、失败重试及并发撤回。上线以正式域名能读取格式 2 配置、首批实际版本的索引及锁定归档为准。 |

清单语法落在 `compiler/manifest`，求解、lock、归档和发布命令落在 `compiler/pm`。`compiler/protocol` 与 `compiler/scoop` 随 prepare 变更一起更新，驱动沿现有原生库绑定、更新判断和链接流程消费所选文件。各阶段复用现有归档 reader、下载摘要检查、普通文件锁和原子发布。`package --check` 调用配套 driver 做所选目标的 release 构建。

测试重点：

- 打包文件集、映射冲突、漏掉明确声明的输入、稳定归档输出与两张依赖表的转换；
- 不把根 override 当作原 Git 来源，不发布浮动 ref 或本地 path／artifact；
- 实际 native vendor 编译，并用不同于打包宿主的目标验证归档选择；
- 并发添加同包不同版本、重复版本拒绝、yank 状态幂等、失败后索引仍可读；
- 使用真实发布命令改造现有静态 HTTP fixture，覆盖新版本消费和旧 lock 获取，不再仅手写 tar／JSON；
- 保留已有下载完整性、共享缓存与离线测试，不为每个库复制同一轮冷／热下载验收。

普通验证使用 release 和已有预编译 sysroot；源码、工具与原产物保持存在。归档格式、命令行、HTTP 发布和失败场景使用 PM 测试／必要 CLI fixture，普通库行为留在 Cone tests。修改代码后按仓库要求先格式化与 lint，再测试；验收日志放在仓库外。

## 9. 实施时同步的文档

[包管理规范 §9.1](../specs/SCOOP-PACKAGE-SPEC.md#91-按目标分发随包静态库)记录现行合同。语言规范 §12.2 定义清单语法，编译器规范 §2.8 定义文件绑定。包管理规范覆盖索引、CLI、lock、prepare 与缓存，编程指南提供可运行命令。

registry 携带指定 triple 的预编译 `.slib` 留待后续单独设计。本轮的 registry 版本始终交付共享源码。
