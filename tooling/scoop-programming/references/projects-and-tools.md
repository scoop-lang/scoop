# 项目、依赖与 CLI

发行工具链提供 `scoop.core` 和 `scoop.test`。在 `Cone.toml` 中给 `scoop.std`、`scoop.platform` 和其他普通库声明版本，PM 查不到符合要求的产物时使用项目或用户配置的 registry，缺省为 `https://registry.scoop-lang.org/`。用 `scoop-install target list` 查看当前版本提供的目标，`target list --installed` 只列本机已装的目标。用 `scoop-install target add <triple>` 安装目标、随附 SDK 及该目标支持的 profiling 变体。采用共享目标清单的版本在各宿主上提供相同的可安装集合。交叉构建时给 `scoop build` 指定 `--target <triple>`。MinGW 两种 CRT 各带自己的 SDK，MSVC、Apple 或 Linux 目标还可能需要外部 SDK 或工具。运行、测试和 PGO 采集需要能执行目标程序的环境。


所有命令沿用主 skill 选中的 `scoop` 和 sysroot。选项细节以该版本的 `<command> --help` 为准。

## 选择输入形式

| 形式         | 入口与规则                                                                                                                      |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------- |
| 单文件       | `scoop run main.scoop --release` 只编译这个文件，不读取邻近 `Cone.toml` 或其他源码。只隐式依赖 core，名称仍需相应 import。 |
| 可执行 Cone  | `scoop run app --release` 或 `scoop run app/Cone.toml --release` 选择完整项目。默认从 `src/` 递归选择 `.scoop` 文件。           |
| library Cone | `scoop build library --release` 产生库产物；通过库测试或真实消费者验证，不给库添加虚假 main 来运行。                            |

build/run/check/test/doc 省略输入时从当前目录向上查找最近的 `Cone.toml` 及其 workspace；成员目录默认选该成员，workspace 根使用 `default-members`。测试与文档要求 manifest Cone。已有项目直接修改；新项目可使用：

```sh
scoop new my-app --group example.app
scoop new my-lib --group example.lib --kind library
scoop pm new --workspace my-workspace
```

目标目录必须不存在，包括空目录。`new` 默认创建生产源码、`tests/basic.scoop` 和测试依赖；只有确实不需要测试模板时才传 `--no-tests`。name 默认取目录名；目录名含空格等不符合 Cone 名称规则的字符时，用 `--name` 指定合法名称。`--version`、`--package` 也可覆盖默认值；此命令不下载模板或构建程序。

可执行入口是一个顶层、非泛型、非 suspend 的 `main`，参数为无参数或单个 `Array<String>`，返回 Unit 或 Int。**`args[0L]` 是程序启动路径，用户参数从 `args[1L]` 开始**，不同于 Kotlin／Java；无用户参数时仍有第 0 项。`cli/options` 的 `parseCommandLine(args)` 接受这份完整 argv。返回 Int 可指定退出码。

## 搜索包和查看详情

```sh
scoop pm search
scoop pm search "http client" --json
scoop pm search --category database
scoop pm search sqlite --target aarch64-apple-darwin
scoop pm search 数据库 --offline
scoop pm search sqlite --refresh
```

- 无需项目即可运行。显式 `--registry local` 或 `--registry <URL>` 优先，缺省依次取项目、用户配置和官方 registry。包缓存可用 `--package-cache-dir` 或 `SCOOP_PACKAGE_CACHE_DIR` 指定。
- 对候选运行 `scoop pm info group:name`，也能用 `scoop pm info group:name:version --json` 查精确版本。搜索和无版本详情默认选择未撤回的最高稳定版，其次选预发布版。搜索指定平台后可能选到不同版本，查详情时带上实际选中的版本。两条命令都不会安装依赖或改项目文件。
- JSON 中检查 `index.status` 和 `index.stale`，详情另有 `detail`。HTTP 响应决定缓存有效期，`--refresh` 主动检查，`--offline` 只用本机已有的文件。遇到 `fallback` 或过期快照时，说明结果可能滞后。离线详情需要曾经获取过对应版本的详情文件。发生读取错误时先排查 registry 配置和连通性，不能据此认定没有合适的包。
- 选定版本后用 `scoop pm add group:name --version '=1.2.3'`，按需要显式指定同一 `--registry` 和成员 `-p group:name`。该命令编辑依赖声明。用包含依赖的 `scoop doc . --output-dir target/docs` 及 `scoop api --docs target/docs` [核对 API 和导入路径](libraries.md#查找顺序)。最后运行构建和相关测试。

## 声明依赖与 package

单文件的额外依赖写在首个语言 token 之前：

```scoop
//! dep: scoop:scoop.json:0.1.0

import scoop.json.*
```

每行指定一个精确坐标，包名不限。单文件先查 `--cone-path` 和目标工具链中的匹配产物，找不到时按用户配置的缺省 registry 获取依赖，未配置时使用官方 registry。使用 std 时写 `//! dep: scoop:scoop.std:0.1.0`，使用 platform 时写 `//! dep: scoop:scoop.platform:0.1.1`。锁文件默认保存在包缓存中，可用 `--lockfile` 指定。manifest 模式忽略此注释。把单文件移入 Cone 时要将依赖移到 `Cone.toml`。下面展示 manifest 的字段形状，名称与版本应取实际项目和所选库：

```toml
schema = 1

[cone]
group = "example.app"
name = "report"
version = "0.1.0"
kind = "executable"

[dependencies]
"scoop:scoop.std" = "0.1.0"
"scoop:scoop.json" = "0.1.0"

[test-dependencies]
"scoop:scoop.test" = "0.1.0"
```

- 普通 manifest 默认依赖 core；std 与其他使用的库需显式声明。`"1.2.3"` 是 caret 兼容范围，`"=1.2.3"` 才是精确版本，也可使用 tilde 或比较约束；不支持 `latest`。PM 在一个程序的完整依赖图中为每个 `group:name` 选择一个版本，默认保留有效 lock，新选择优先最新兼容版本。
- 在生产或测试依赖的表值上写 `when = { os = "linux", arch = "x86_64", env = ["gnu", "musl"] }` 可按构建目标选库。使用库的文件通常在 `[[sources]]` 或 `[[test.sources]]` 上写相同条件。共享版本可由成员写 `{ workspace = true, when = { os = "windows" } }` 继承。
- 依赖是 Cone coordinate，import 是源码 package／名称，二者不必同名。例如 `scoop.std` 提供 `scoop.collections`、`scoop.time` 等包。安装根内有库不代表当前 Cone 已声明它；传递依赖也不自动成为直接可访问 API。
- 普通 Cone 的源码 package 必须等于 group 或位于其子包；同一 Cone 的文件可以互用 internal 声明，跨 Cone 需要公开 API。单文件不建立项目的 package 结构，package header 会被忽略并产生 warning。
- 本地源码依赖的写法可从 `language/visibility` 取得，例如 `"example.lib:greeter" = { version = "0.1.0", path = "../library" }`。path 相对声明它的 manifest，coordinate 必须与被引用库一致。
- 显式 `sources` 是完整源码选择清单，不会额外追加默认 `src/`。增加文件前先检查项目是否使用显式清单或平台条件。
- 随包系统库按目标预编译，普通应用复用所选 sysroot。缺失目标、版本不匹配和源码类型错误应分别处理，不自动修改依赖版本或从源码重建 sysroot。

workspace 根用 `[workspace] members = ["app", "library"]` 列出成员目录，可配置 `default-members`。成员通过 `{ workspace = true }` 显式继承根的 `[workspace.cone]` 字段或 `[workspace.dependencies]` 条目。`--workspace` 选择全部成员，`-p group:name` 选择指定成员；`run` 要求所选成员中只有一个 executable。不同程序可以锁定同一依赖的不同版本。

仅支持部分消费目标的 Cone 可在自己的 `[cone]` 表中声明 `supported-targets = ["aarch64-apple-ios", "aarch64-apple-ios-sim"]`。使用 Scoop 目标目录中的 canonical triple，依赖和根都要支持请求的目标。省略该字段可让任一目标参与选择。

格式 2 的 registry 每个版本共享一份源码，随包静态库按 triple 分开。运行 `scoop pm resolve --target <triple>` 可锁定目标原生归档；`scoop pm fetch --target <triple>` 按锁补齐该目标的文件，之后可用 `scoop build --target <triple> --frozen` 离线构建。仅运行 check、doc 或读取 metadata 时无需下载静态库。

发布前在 `[cone]` 写单行 `description`、字符串数组 `categories` 和 `keywords`，可用多种语言。详细说明默认取包内 README.md，也可用 `readme` 指定文件或用 Markdown 的 `long-description` 覆盖详情介绍。`authors = [{ name = "Example Team", url = "https://example.org" }]` 可列出多个作者和组织，支持 email。authors、license、repository、homepage 和 documentation 可从 `[workspace.cone]` 显式继承。发布或撤回版本会自动维护静态搜索目录。

发布库时，先用 `scoop pm package -p group:name --list` 查看共享源码和每个 triple 的归档成员，再用 `scoop pm package -p group:name --check --target <triple>` 构建包内的独立 Cone。将生成的 `target/package/<group>/<name>/<version>.tar.zst` 连同相邻的 `<version>/` 目录交给 `scoop pm registry add --root <静态目录> <源码归档>`。首次创建本地目录使用 `scoop pm registry init --root <静态目录>`。正式 registry 的公开 base 为 `https://registry.scoop-lang.org/`，维护者用 R2 发布命令导入同一份打包输出。


每个成员可以在自己的 `Cone.toml` 中添加 `[tool.<名称>]`。例如在 `[tool.bundle]` 中写 `config = "packaging/Bundle.toml"` 即可引用打包配置。外部工具通过 `scoop pm members --json` 读取该成员的具名表，各自解释字段。

各 group 的裸版本依赖都先查 `--cone-path` 和目标工具链，再使用缺省 registry。显式指定来源可用下列写法。

```toml
[dependencies]
"example.lib:greeter" = { path = "../library" }
"org.example:json" = { version = "1.4.0", registry = "https://registry.scoop-lang.org/" }
"org.example:codec" = { github = "example/codec", rev = "<实际 commit>" }
"org.example:legacy" = { version = "=2.0.1", artifact = "../artifacts/legacy.slib" }
```

Git/GitHub 可指定 branch、tag 或 rev，最终完整 commit 写入 `Cone.lock`；同仓库中的包可用 `subdir` 选择。不要把示例 URL、仓库或 commit 当作已存在的包。registry 托管静态索引、共享源码和可选的目标静态库归档。PM 按索引下载所选版本，源码默认共享在 `~/.scoop/packages/`，构建输出仍归项目和构建缓存管理。

首次下载时，`scoop pm resolve`、`fetch`、`update` 和 `scoop build/run/test/check/doc` 会在 stderr 显示 registry、Cone 版本及传输进度。原生归档行会标明 triple。管道和 CI 使用逐行输出，缓存命中时没有下载日志。自动化使用 PM 的 `--json` 或构建命令的 `--message-format json` 可关闭进度。

缺少 lock 时，普通 build/run 自动调用配套 PM 解析并生成。旧格式 1 的 `Cone.lock` 由普通 resolve、update、fetch 或构建按本次请求重建为格式 2，失败时保留原文件；`--locked` 要求已有匹配 lock，`--frozen` 还禁止联网。提交项目的 `Cone.lock`；修改声明后运行 `scoop pm resolve`，显式升级用 `scoop pm update`，获取已有锁定来源用 `scoop pm fetch`。`deps --why group:name` 解释选择原因，`add/remove` 编辑声明后不自动更新 lock。语言服务缺少 lock 时可调用 PM 初始化，之后离线读取依赖 metadata；提示缺少输入时按实际诊断 resolve/fetch，不将整个语言服务流程描述为始终离线。

### 登记示例和独立测试 Cone

在父 Cone 的 `Cone.toml` 中登记完整子项目。每一项的 `path` 指向带有自己 `Cone.toml` 的目录。选择名默认取目录名，多个入口都叫 `app` 时可用 `name` 区分。

```toml
[[examples]]
name = "gallery"
path = "examples/gallery/app"

[[test-cones]]
path = "tests-cones/api"
```

从父目录执行 `scoop run --example gallery` 运行示例，`scoop test --example gallery` 执行示例自己的测试。`scoop check --test-cone api` 检查独立测试项目的测试源码，`scoop test --test-cones` 运行所有适用于当前目标的登记测试项目。`scoop fmt --examples --check` 检查所选项目各平台的源码格式。已有 workspace 可用 `-p group:name` 指定父成员。各子项目在同一份 `Cone.lock` 中拥有独立记录；普通 `scoop test` 运行当前成员的单元测试。

## 发布到本机仓库与安装工具

在工具项目中执行 `scoop install --path .` 就能试用当前源码。工作区有多个 executable 时加 `-p group:name`。安装按宿主平台编译 release 版本，编译失败时保留上次安装。

要测试按版本分发，可从工作区发布库和工具。以下示例假设工作区包含 `example.lib:greeter` 与 `example.app:report`。

```sh
scoop pm publish --workspace --registry local
scoop pm add example.lib:greeter ../consumer --version 0.1.0 --registry local
scoop install example.app:report --registry local
scoop install --list
scoop uninstall example.app:report
```

- 发布单个 Cone 用 `scoop pm publish --registry local`，指定成员加 `-p group:name`。仓库在 `$SCOOP_HOME/registry`，默认 `~/.scoop/registry`。发布会自动初始化仓库，同一版本不能重复发布。
- 本地依赖写成 `"example.lib:greeter" = { version = "0.1.0", registry = "local" }`。带版本要求的 path 依赖在本地发布时转为 local，需发布对应版本。裸依赖继续查找工具链与默认 registry。
- 按坐标安装省略 `--registry` 时使用用户默认 registry。指定 `example.app:report:0.1.0` 选取精确版本，包括显式指定的预发布版。省略版本选宿主可用且未撤回的最高稳定版。离线使用加 `--offline`。
- 默认只安装名为 Cone name 的程序到 `$SCOOP_HOME/bin`。将该目录加入 `PATH` 后可直接运行。要让同一个可执行程序也可通过 `scoop report` 调用，在它的 `Cone.toml` 中声明两个入口。

```toml
[tool.install]
bin = "report"
subcommand = "report"
```

给 generator 单独设置 `[tool.install]` 下的 `generator = "example.app.codegen"` 后，使用方可写 `@GenerateWith("example.app.codegen", …)`。编译器依次查找显式 `--generator NAME=PATH`、内置 generator 和 `$SCOOP_HOME/generators`。用户子命令位于 `$SCOOP_HOME/commands`。只安装表中列出的入口，同包重装会移除不再声明的入口。工具链本身由 `scoop-install` 管理。

## 按目的选择命令

| 目的         | 命令示例                                       | 结果与限制                                                                           |
| ------------ | ---------------------------------------------- | ------------------------------------------------------------------------------------ |
| 格式化       | `scoop fmt .`                                  | 写回所选生产及测试源码；也可传多个 Cone 或显式文件。                                 |
| CI 格式检查  | `scoop fmt . --check`                          | 不写源码，差异或错误退出 1。                                                         |
| 生产语义检查 | `scoop check . --release`                      | 检查前端及生产入口，不生成根机器产物；需要更新的源码依赖仍可能构建。                 |
| 测试语义检查 | `scoop check . --tests --release`              | 检查生产和测试源码及生成的测试入口，不检查生产 main。                                |
| 编译／链接   | `scoop build . --release`                      | 完成当前 Cone 产物及可执行 Cone 的链接，`-o` 选择输出位置。                          |
| 优化策略 | `scoop build . --release --opt escape=partial,poll=32` | 可单独覆盖分配、调用、循环轮询和 CFG 策略。`--emit optimizations --dump-dir DIR` 记录生效值。 |
| 仅生成产物   | `scoop build . --emit-slib --release`          | 发布根 `.slib`，不准备 runtime 或执行最终链接；测试产物可再加 `--tests`。            |
| 执行         | `scoop run . --release -- Alice --count 2`     | `--` 后原样传给程序。程序的 `--help` 也放在分隔符后。                                |
| 测试         | `scoop test . --release`                       | 编译并运行 manifest Cone 的测试，测试依赖放在 `[test-dependencies]`。需要独占 Application 的测试方法使用 `@Test(useProcess = true)`。              |
| 选择测试     | `scoop test . --release --filter "zero count"` | 按完整测试名称的子串筛选；`--list` 列举含忽略原因的全部匹配用例，`--ignored` 只选被忽略的用例，`--no-run` 仅构建，`--nocapture` 显示输出。 |
| API 文档     | `scoop doc . --no-deps --deny-doc-warnings`    | 生成所选根的离线文档；多根可同时传入，`--output-dir` 选择站点位置。                  |

普通应用验证使用 release，已有项目的明确 profile 要求优先。选择其他 target 时先确认工具包及 native 环境确实支持它，使用 `--target <triple>`，不从规划文档推断已支持的平台。

HarmonyOS ARM64 的目标是 `aarch64-unknown-linux-ohos`，源码条件使用 `when = { os = "hmos" }`，环境值为 `ohos`。它与 Linux GNU / musl 的库和条件独立。首批支持 core、std、test、C / C++ 输入、动态可执行文件和 `native-app` 共享库。安装 `lib-base-aarch64-unknown-linux-ohos` 和 `native-aarch64-unknown-linux-ohos` 后自动定位目标头和运行库；开发环境也可用 `--native-sysroot <OHOS Native SDK>/sysroot` 显式选择，宿主 Clang / LLD 使用配套 LLVM 22。普通应用消费已准备的目标 `.slib` 和 runtime，原生产物需在鸿蒙设备或 ARM64 模拟器运行；当前 base 的二十七库集合与实际验证见[基础库接入记录](../../../docs/harmonyos/BASE-LIBRARIES.md)；静态可执行文件不在支持范围内。GUI 组件已经提供图形、窗口、UiHost、组件、shadcn 与异步窗口桥；本机实现与验证范围见[UI 实施记录](../../../docs/harmonyos/UI-IMPLEMENTATION.md)。[准备与验证步骤](../../../tests/hmos-native-app/README.md)

`scoop hmos new counter --group dev.example` 创建 native-app 和 `hmos/` 中的 ArkTS / NAPI 宿主。设置 `SCOOP_HMOS_HOME` 为 Command Line Tools 根后，用 `scoop hmos build --no-sign` 构建 unsigned HAP，`scoop hmos run --no-sign --device <hdc-id>` 在允许 unsigned HAP 的模拟器安装和启动；真机在 `hmos/build-profile.json5` 配置正常开发签名，省略 `--no-sign`。Windows 使用 `sco hmos`。当前 Hvigor 要求宿主工程路径使用受支持的 ASCII 字符，可以包含空格。默认 `--template counter` 由 ArkTS 显示界面、Scoop 返回计数；`--template ui` 使用 Scoop UiHost、组件、shadcn 与窗口异步桥，需要同目标 GUI 组件。UI 的 `src/app.scoop` 编辑组件与状态，`src/host.scoop` 和 ArkTS 宿主处理窗口、XComponent、输入及配置。DevEco 的模块构建调用相同的 Scoop 更新任务。`generate` 仅更新集成文件，保留作者源码与签名配置；完整环境和命令见 [scoop-hmos](../../../tooling/scoop-hmos/README.md)。

在 Apple Silicon Mac 上运行 `scoop-install component add ios` 安装设备和模拟器的系统库、UI 及运行时。用 `scoop ios new counter --group dev.example` 创建带 Swift UIKit 宿主的 `native-app`，打开 `counter/ios/App.xcodeproj` 选择模拟器并按 ⌘R。初始界面是 Liquid Glass 计数器，修改 `src/app.scoop` 即可调整布局、主题和点击行为。在成员目录运行 `scoop ios build` 可取得 `.app`，`scoop ios run --simulator <UDID>` 和 `scoop ios run --device <UDID>` 可安装并启动，后者需要 Xcode 开发签名。已有成员用 `scoop ios generate` 更新工程。在 `ios/Host/AppDelegate.swift` 初始化 Scoop，在 `ios/Host/SceneDelegate.swift` 处理 UIKit 场景事件。Swift 通过 `import ScoopApp` 调用 C 接口，应用回调声明在 `ios/Bridge/AppApi.h`，签名与显示名称使用 xcconfig。所选 SDK 决定目标 `aarch64-apple-ios-sim` 或 `aarch64-apple-ios`。`when = { os = "ios" }` 选择两者，加上 `env = "simulator"` 只选择模拟器。每个子命令均提供 `--help`。

Swift 和 Objective-C 宿主都可从 C 模块调用 `scoop_app_init`，再持有返回的函数表和 context。自绘窗口在 `appInit` 创建 `scoop.window.ios.UIKitApplication`，由场景代理转发连接和断开，在 `SceneConnected` 接收窗口。用 `SurfaceHost.attach(window, content)` 挂载 Skia 绘制内容，场景失活和恢复继续使用同一个根。需要向独立宿主分发二进制时，可将设备与模拟器 framework 组装为 XCFramework。[双向调用与 XCFramework 示例](../../../tests/ios-native-app/README.md)

需要接收外部 URL 或因通知响应而连接的场景时，在成员 `[tool.ios]` 中填写 `host-features = ["open-url", "notification-response"]`，按需选取。修改后在 Xcode 构建前执行 `scoop ios generate`，终端 `build` 和 `run` 会自动同步。默认功能集为空。各 Kit 的原生 framework 由所用 Cone 的 `native.libraries` 声明。[宿主事件与已有工程接入](../../scoop-ios/README.md#选择宿主接收的系统事件)
采集执行次数使用 `scoop build . --profile profiling`，它采用 release 优化并默认保留行表；普通 debug/release 不采集。程序运行时在 `SCOOP_PROFILE_DIR` 指定目录下为每次运行创建独立子目录，缺省为运行 cwd 下的 `scoop-profile/`。其中 `counts.profraw` 是 LLVM 计数，`runtime.jsonl` 保存启动、GC 总指标、cycle/slice/phase 事件与退出信息；业务标准流保留原用途。GC 事件缓冲满后报告 dropped，总指标继续记录；时间以 ns 为单位，实际时钟精度可能使短阶段或任务的差值为零。正常返回和显式 `exit` 都尝试写出，业务非零退出仍可有有效样本，崩溃或强制终止不保证完整数据。

profiling 默认需要所选目标的专用系统库，目录为 `<sysroot>/lib/<target>/profiling/instrumented`；其中所有系统 Cone 都采用 full 模板导出。缺失时按所用版本的组件安装提示准备，维护构建见仓库 `scripts/README.md`，不自动降级为普通系统库。采集计数可用配套 `llvm-profdata merge` 合并；Scoop 位置映射随 `.slib` 以 `.profile.json` 后缀保存，`scoopc profile-summary <profile-index.json> --message-format json` 读取 Scoop 数据索引并报告逻辑次数。次数不代表耗时，性能比较应使用无插桩 release 程序；独立 PGO 流程的交付状态以 `docs/profiling/PROGRESS.md` 为准。

日常 PGO 使用 `scoop pgo instrument . -- <训练参数>`，然后执行 `scoop pgo optimize -o dist/app`。先安装所选目标的 profiling 组件；命令自动选择 Profiling/full 训练库和 Release/full 无探针库。重复 instrument 会追加样本；默认数据目录为调用 cwd 下的 `target/pgo`，`--data-dir` 可覆盖，`--target-dir` 不改变它。optimize 复用保存的实际根和构建设置，生成后不自动运行；切换 cwd 时指向原数据目录。`--no-run` 可先生成训练程序，按提示使用 `SCOOP_PROFILE_DIR` 外部运行后再 optimize。程序标准流和退出状态保留原用途，非零退出仍可能产生有效样本。

训练时可重复使用 `--rebuild-cone group:name`，让选定依赖的库函数也消费应用反馈。`optimize` 从训练目录恢复同一选择，库源码须与应用已解析版本匹配。 训练输出显示 run 名称，`scoop pgo optimize --run-weight run-ABC123=3` 会把该 run 中的执行次数和类型次数乘以 3，再与其他 run 相加。 用 `scoop pgo compare a/merged/profile.json b/merged/profile.json` 读取训练与留出样本的分布重合度和覆盖情况。

需要降低精确训练开销时可用 `scoop pgo instrument --profile-counter-layout tree`，默认布局为 `local`。要单独测量某个策略，可对同一个数据目录运行两次 optimize，第二次增加 `--profile-switch-weights`、`--profile-loop-unroll`、`--profile-callable-targets` 或 `--profile-copy-lengths` 中的一项。托管回调的目标分布需要在训练 Cone 的 `[optimization]` 中开启 `collect-receivers`。Darwin 上可用 `--profile-function-layout` 对照热调用布局。

Linux x86_64 GNU 也可用 `scoop pgo sample-build . --data-dir target/cpu -o target/app` 生成带行表的普通 Release 程序。在支持用户态分支栈的机器上用 `perf record -e cycles:u -j any,u --buildid-all -o target/cpu/perf.data -- target/app` 运行训练负载。随后执行 `scoop pgo optimize --sample-build target/cpu/sample-build.json --perf-data target/cpu/perf.data -o target/app-pgo`。样本给出指导追加内联的相对热度。可用 `--emit optimizations --dump-dir target/decisions` 查看实际采用的决策。

已有 Scoop 反馈索引时，底层入口为 `scoop build . --release --profile-use path/to/profile.json --profile-use-required`。它消费执行频次来调整 MIR 内联和字符串融合，默认选择组件中 `profiling/release` 的无探针 full 库，生成程序不再采集。`--profile-use-required` 要求本次源码构建图至少有一个优化决策实际使用反馈，在发布最终输出前检查；缺失或正文变化的局部计数仍按静态规则优化。索引、计数和映射更新会触发正常重编译，命中缓存则复用已有反馈摘要。`--profile-use` 仅能与 release 一起使用；该选项接收 Scoop 索引，不直接接收 `.profraw` 或 `.profdata`。便利命令内部固定启用该要求，不需要手工传入这些参数。

构建库时可以用 `--export-ir off|default|full` 选择跨 Cone 优化正文的导出范围，例如 `scoop build library --release --export-ir full`。默认 `default` 保留当前可移植的普通正文及 helper 闭包；`full` 保留所有有 Scoop 正文的函数、方法、构造器和访问器及其支持声明，最终是否内联仍由 consumer 决定。`off` 关闭额外普通优化正文，泛型、默认实参等语义必需模板仍会导出。这一选项不改变公开可见性，也不能恢复预编译依赖已剪掉的正文；只影响本次实际构建的源码 Cone。

single-file run 允许第一个普通程序位置参数开始转发；为避免选项歧义，示例统一使用显式 `--`。从样例复制命令时，确认工作目录、文件名、运行前提和参数都对应当前项目。

## Apple 应用的最低部署版本

`scoop build` 在 stderr 显示每个 Cone 的编译进度。实际执行最终链接时，`Linking` 标记开始，`Linked` 显示链接耗时（秒）。复用最终产物时会跳过这两行。按 Ctrl+C 取消构建，终端会立即显示 `Cancelling build`。`--message-format json` 关闭这些提示。

`scoop bundle . --format app` 使用当前驱动及其选定的 sysroot 读取 `[tool.bundle]`、构建并打包 macOS 应用。构建进度和诊断实时写入 stderr，`--message-format json` 的 stdout 只包含打包结果。Windows 使用 `sco bundle`。驱动从 `libexec/scoop/commands/` 启动配套的外部命令，项目模式通常无需传入 `--scoop` 或 `--sysroot`。

`scoop build --release --macos-deployment-target 15.0` 构建 macOS 程序。iPhone 使用 `scoop build --release --target aarch64-apple-ios --ios-deployment-target 17.0`，模拟器将目标改为 `aarch64-apple-ios-sim`。`scoop link` 接受相同选项，`scoop bundle` 的 macOS 项目模式也可传 `--macos-deployment-target`。Xcode 宿主用 `IPHONEOS_DEPLOYMENT_TARGET` 同时设置宿主和 Scoop framework。

显式选项优先于 `MACOSX_DEPLOYMENT_TARGET`／`IPHONEOS_DEPLOYMENT_TARGET`。缺省值分别为 15.0 和 17.0。分发的系统库按这些版本编译，可用于相同或更高部署版本的应用。若依赖要求更高版本，可提高应用下限或以所需基线重建该依赖。

## macOS 与 iOS 的 Swift 原生库

完整可运行示例用 `scoop example language/swift-bridge` 查看；JSON 输出包含 Cone.toml、Swift package 和 Scoop 调用代码。

需要调用系统 framework 时，可以在普通库 Cone 中维护 Swift package，手写 `@c` 导出函数和 Scoop `@Extern` 声明。Swift 工具链须支持正式 `@c`（Swift 6.3+）及 Swift Build 后端，在 macOS 上可构建 macOS ARM64／x86-64、iPhone 或 iOS 模拟器的原生库。下面是两个 Apple 系统共用的配置。

```toml
[[native.swift]]
package = "native"
product = "SystemBridge"
linkage = "static"
when = { os = ["darwin", "ios"] }

[[native.libraries]]
name = "CoreText"
kind = "framework"
when = { os = ["darwin", "ios"] }
```

`Package.swift` 必须将该 product 显式声明为 `.static`。`@Extern(lib = "SystemBridge", name = "scoop_ct_font_size")` 使用相同 product 名和 Swift 导出名；跨 Cone 调用的 Scoop 声明须为 `public`，参数／返回值遵守既有 C ABI。`build/run/test` 自动构建传递源码 Cone 的 Swift products；可用 `--swift-toolchain` 选择工具链根。`.a` 不代表 Swift runtime 全静态，系统 framework 与 runtime 由实际 autolink 需求解析。

iOS 包在 `Package.swift` 设置兼容的部署版本，例如 `.iOS(.v17)`。分别使用 `--target aarch64-apple-ios` 和 `--target aarch64-apple-ios-sim` 构建设备与模拟器产物。iOS 私有动态 framework 和资源 bundle 由 Xcode 宿主嵌入应用，系统 framework 沿 SDK 链接。

在同一个 Cone.toml 的 `native.libraries` 中显式声明 bridge 所需的系统／第三方 framework；Swift 包自己的链接设置只用于其构建。第三方静态库可在显式 `kind = "static"` 的 `[[native.libraries]]` 下用 `[native.libraries.files]` 绑定。例如 `aarch64-apple-ios = "native/ios/libdraw.a"`。每个启用该库的支持目标都要有一项。PM 和 driver 将传递依赖的绑定用于链接；也可用 `--library-path` 提供无绑定的逻辑库。

Swift 包根递归参与更新检查，包外本地依赖、第三方 framework、宏／插件输入必须在 `native.swift.inputs` 中列出目录／文件，环境变量列入 env；Scoop 不分析可执行的 Package.swift 来推导依赖。只改 Swift 实现时复用 Scoop `.slib`。`Package.resolved` 固定 Swift 远端选择；命中不调用 Swift。offline／frozen 支持命中复用，SwiftPM 无完整离线构建模式，未命中需先正常构建。

库构建和 `--emit-slib` 交付相邻 `<stem>.native/`；搬迁时一起复制，并向 `scoop link` 传 `--library-path <stem>.native`，独立链接不构建 Swift。resource bundle 随程序部署，macOS 项目模式打包自动放入 app 的 `Contents/Resources`。

scoop-bundle 通过 `[[tool.bundle.files]]` 的 from、to 和 `kind = "framework"` 单独列出私有 framework。系统 framework 不列入，不复制也不修改路径。rpath／私有加载名修改和签名只在 bundle 的副本上进行，最终链接保持普通库搜索职责。自动包装和 bindgen 属于下一阶段。

## 语言服务查询

使用所选工具链配套的 `scoop-lsp`；先用 `scoop-lsp query --help` 确认该版本提供入口。在含 Cone.toml 的项目/workspace 目录运行：

```sh
scoop-lsp query hover src/main.scoop --line 8 --column 12 --format json
scoop-lsp query signature src/main.scoop --line 8 --column 20
scoop-lsp query completion src/main.scoop --line 9 --column 10
scoop-lsp query definition src/main.scoop --line 8 --column 12
scoop-lsp query super-declarations src/main.scoop --line 8 --column 12
scoop-lsp query diagnostics src/main.scoop --format json
scoop-lsp query code-actions src/main.scoop --line 8 --column 12 --format json
scoop-lsp query symbols src/main.scoop
```

`scoop-lsp query --format json` 使用 `schema: 2`。查询失败的 `error.code` 是诊断规则编号；进程退出码仍由进程状态表示。

行列应取实际源码；两者从 1 开始，列默认计 Unicode 标量（utf-32）。可选 `--position-encoding utf-8|utf-16|utf-32`；JSON 内 LSP range 仍为零基并附 positionEncoding/rangeBase。用 `--project` 指向另一个 Cone 或 workspace，文件与路径选项仍相对当前目录。`--purpose` 默认为 `auto`，使用各成员在当前目标下已有的锁定图。需要单一用途时指定 `--purpose production` 或 `--purpose test`。`--sysroot`、`--target`、`--package-manager`、`--cone-path`、`--package-cache-dir`、`--lockfile` 可选择已有依赖资源。

文档查询的 `--stdin` 读取完整未保存正文，不改磁盘。JSON 的 result 是原 LSP 结果；diagnostics 包含当前文档及项目诊断。status=empty 表示无结果，partial 表示存在错误或服务器分析问题，要同时读诊断。查询成功含 empty/partial 都退出 0；输入/协议错误退出 1，用法错误退出 2，错误在 stderr。查询不替代 build/test，也不生成机器产物。

`code-actions` 返回已展开的语法/import 编辑。多个 import 路径需要根据实际意图选择；没有动作时继续查看诊断及 API 声明。编辑中的版本 1 仅表示本次临时 buffer，应用前确认正文未变，按 positionEncoding 的零基范围编辑，再执行 `scoop check`。命令不自动修改文件，也不将普通值自动包装为 Some。

type-definition、implementation、references 提供进一步导航。workspace-symbols 只查当前工作区源码声明；查库中尚未使用的名称仍从文档/库源码入手。capabilities 不加载项目，报告实际服务器能力。每次查询使用新会话，结束会回收服务器；缺少 lock 的初始化沿用前述 PM 规则。

VS Code 的 `Peek Type Hierarchy` 逐层展开直接父类型和子类型，`Peek Call Hierarchy` 查看函数、方法、构造、默认表达式、访问器和运算符的调用关系。同一块内选中完整表达式或可独立执行的连续语句时，重构菜单可提供 `Extract Function`。

`Scoop: Show Member Hierarchy` 查看方法和属性的直接上级或覆写。`Scoop: Go to Related Tests` 在 Test 配置内定位测试源码中的实际用法。对跳转关键字用「转到定义」可找到对应循环或 callable。

重构菜单还支持内联字面量或稳定值初始化的局部 `val`、从完整类型选区引入透明 `typealias`，以及检查文件私有顶层函数能否安全删除。

选中符合条件的表达式时，`Extract Constant` 创建文件私有常量，`Extract Property` 创建类私有计算属性，`Extract Parameter` 为文件私有函数添加带默认值的形参。

在普通文件私有函数的调用处，`Inline Function` 可展开表达式体或末尾返回值的块体，保留该处原有求值顺序。

非泛型内部类或文件私有类的普通 final 方法可用于提取接口、提取父类，或在同文件的直接父子类之间上下移。重构菜单按实际签名和已有使用处判断动作是否可用。

`Organize Imports` 删除文件头和块内未使用的普通精确导入与星号导入，保留公开重导出。`Scoop: Move Declaration` 可移动普通顶层函数，包括按现有导入和依赖关系进行的跨 package 与跨 Cone 移动。`Scoop: Change Signature` 可为文件私有函数调整参数顺序、新增带默认值的形参、删除未使用形参或编辑默认值。既有显式实参保持求值顺序。

方法换序可同步更新同文件内部或私有类型的实际重写链，直接调用文件私有函数引用的表达式也可以跟随换序。

## 测试和诊断

从 `scoop example test/assertions --format json` 查看完整 `Cone.toml`、生产文件和测试文件。`@Test` 用于测试容器与用例；`assertEquals` 提供名义与结构相等重载，具体规则见[语言参考](language.md)。遇到候选错误先核对实际参数及内层调用，不要将精确断言改成只报告 Boolean 的断言来绕过诊断。方法或容器上的 `@Test(useProcess = true)` 让每个选中用例在新进程中完成构造、hooks 与正文，适用于 `scoop.window.Application` 等进程唯一资源。普通用例仍可共享同一进程，`--nocapture` 可查看子进程的实时输出。正常返回、边界条件和预期异常用 Cone 测试验证；CLI 退出码、进程交互和编译失败才需要外部验证。

编译器 human／`--message-format json` 诊断写 stderr，stdout 留给程序；同时检查退出状态。检查成功不等于测试执行成功，也不等于所有目标都已验证。已有源码依赖、generator 或 native 工具产生的日志可能同时出现在 stderr，不把整个流假定为单个 JSON 对象。

验证可执行程序自己的标准流时，可以先用 `scoop build . --release -o ./app` 明确输出位置，再直接运行 `./app` 并分别收集 stdout、stderr 和退出码。Windows 使用 `app.exe`。输出路径由公开的 `-o` 选项确定，无需读取 `.scoop-output-*.record` 等内部构建记录。

需要排查具体编译转换或性能问题时，`scoop build . --release --emit optimizations --dump-dir observations` 可观察优化决策；`--emit` 还支持 ast/generated/hir/mir/lir/symbols/all。只选所需阶段，普通程序开发不依赖完整 IR 快照。已有产物链接用 `scoop link --help`；`scoopc` 和 `scoop-link` 是低层入口，应用通常使用 umbrella `scoop` 完成编排。

对仍然很热的虚方法或接口分派，可在需要优化的 Cone 的 `Cone.toml` 写入以下配置，选择要采集的代码。

```toml
[optimization]
collect-receivers = true
```

```sh
scoop pgo instrument . -- input.json
scoop pgo optimize -o ./app
```

自动训练合并各进程类型样本，反馈构建沿用同一份清单。通过 `--no-run` 外部启动时使用命令提示的目录和 `SCOOP_PGO_RECEIVERS=1`。要手工选择调用点，也可以用单独的 release 训练程序。

```sh
scoop build . --release -o ./train --emit mir --dump-dir observations
SCOOP_RECEIVER_PROFILE=counts.toml ./train
```

`counts.toml` 包含可直接替换收集配置的 `[optimization]` 表。MIR 中的 `RecordReceiver` 显示源码调用点对应的十六进制编号。可以只保留选中调用点的全部类型记录，再以普通 `scoop build . --release` 构建。单个类型至少命中 32 次且占比达到 90% 时可选择直接调用；已有短直线叶子正文的目标在占比达到 25% 时也可选择。每个调用点最多使用一个精确守卫；实测时另选独立输入与不同接收者分布。对预编译库内部的调用，训练和消费都应在生产该库时进行。每个训练进程使用自己的输出路径。

查看 CLI、codec 或其他 generator 生成的源码，使用 `scoop build . --release --emit generated --dump-dir observations`，结果位于 `observations/<ConeIdentity>/generated.scoop`。文件按虚拟源码路径分段保留 generator 返回的方法体原文；它不含声明签名，供阅读，不是独立可编译的源码。`--emit all` 将该文件与 ast.txt、hir.txt、mir.txt 等观察放在同一目录；`--dump-scope sources` 同时导出源码依赖 Cone，预编译依赖不会重新生成。缓存中已有观察时直接复制，缺少时只补充所需编译阶段。生成或检查失败仍以诊断展示片段，不发布成功导出。直接使用 `scoopc build main.scoop --out-slib main.slib --emit generated --dump-dir observations` 时，文件位于 `observations/generated.scoop`；省略 `--dump-dir` 则输出到 stdout。

`scoop clean` 会删除所选 target 目录及其中全部 profile／构建缓存；只在确实要清理输出时使用，不作为类型或库查找错误的常规修复。系统库准备与发行脚本属于工具链维护流程。
