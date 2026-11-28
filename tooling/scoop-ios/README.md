# scoop ios

在 macOS 上用 Scoop 编写 iPhone 和 iPad 应用。工具从 `native-app` Cone 生成普通 Xcode 工程。可以在 Xcode 里设断点、选运行设备，也可以用终端构建和启动同一个应用。

## 第一次运行

在 Apple Silicon Mac 上安装 Scoop 工具链和完整 Xcode，运行 `scoop-install component add ios`。组件同时提供 arm64 模拟器和真机的系统库、UI 和 runtime。若手动解包，还需同版本的 `sources` 组件提供 `include/scoop_app.h`，标准安装默认包含它。在 Xcode 安装一个 iOS Simulator runtime 后，运行以下命令。

```sh
scoop ios new counter --group dev.example
cd counter
open ios/App.xcodeproj
```

选择共享 scheme `App` 和一个 iPhone 模拟器，按 ⌘R。新应用显示数字 **0** 和 Liquid Glass 风格的 **Increment** 按钮，每点一次加 1。界面跟随系统的浅色和深色外观。计数状态、布局和主题都在 `src/app.scoop`，修改步长后再按 ⌘R 即可看到变化。`src/ios.scoop` 将这个组件挂载到 UIKit 窗口。默认 Bundle ID 是 `dev.example.counter`，创建时可以用 `--bundle-id` 指定自己的标识。

## 终端命令

从刚创建的项目目录运行以下命令。`SIMULATOR_UDID` 取自 `xcrun simctl list devices available`。真机使用 Xcode「Devices and Simulators」中对应设备的 Identifier。

```sh
scoop ios generate
scoop ios build
scoop ios run --simulator "$SIMULATOR_UDID"
scoop ios build --sdk device --release --no-sign
scoop ios run --device "$DEVICE_UDID" --release
```

`build` 默认构建 Debug 模拟器版本，最后一行给出实际 `.app` 路径。`run` 为选定设备构建、安装并启动应用，可自动引导模拟器。用 `--release` 选择 Release，`--derived-data <目录>` 可为 Xcode 指定构建目录。真机运行需要已配对的设备和 Xcode 开发签名。个人设置可写在 `ios/Local.xcconfig`，例如 `DEVELOPMENT_TEAM = YOUR_TEAM_ID`。

## 维护工程

| 要改什么 | 在哪里改 |
| --- | --- |
| Scoop 代码和依赖 | `src/` 和 `Cone.toml`。直接 Build 即可编译变更的本地依赖。 |
| UIKit 代码及资源 | `ios/Host/`。Xcode 会自动纳入新源文件和资源。 |
| 宿主与 Scoop 交换的函数表 | `ios/Bridge/AppApi.h` 和配套的 Scoop 声明。宿主通过 `@import ScoopApp;` 使用公开接口。 |
| Bundle ID、版本、部署下限、签名 | `ios/App.xcconfig` 存放共享设置，`ios/Info.plist` 存放场景清单，`ios/Local.xcconfig` 接受本机覆盖。 |
| 更新工具提供的 Xcode 构建规则 | 运行 `scoop ios generate`。生成器维护 `App.xcodeproj/project.pbxproj` 和共享 `App.xcscheme`，保留项目自有文件及其他 scheme。 |

`generate`、`build` 和 `run` 都接受成员目录或 `Cone.toml` 路径。已有 `native-app` 提供上表的宿主、桥接头和配置后，使用 `scoop ios generate <成员路径>` 即可接入。工程目录默认在成员的 `ios/`，也可用 `--project-dir` 指定相对于成员目录的位置。Gallery 的宿主就在成员目录内。[Gallery 示例](../../sysroot/src/scoop.ui.component/examples/shadcn/README.md#在-iphone-和-ipad-上运行)

共享配置默认从 `~/.scoop` 读取工具、头文件和目标库。用其他安装根执行 `new` 时，新项目会在忽略提交的 `Local.xcconfig` 中记录它。在另一台 Mac 检出项目时，将本机安装根填入该文件的 `SCOOP_TOOLCHAIN_ROOT`。如驱动或目标库独立安装，再设置 `SCOOP_EXECUTABLE` 或 `SCOOP_SYSROOT`。开发仓库可设置 `LLVM_SYS_221_PREFIX` 指向配套 LLVM。这样从 Finder 打开的 Xcode 也能找到同一工具链。[开发安装](../../scripts/README.md) · [工程和构建契约](../../docs/scoop-ios/DESIGN.md)
