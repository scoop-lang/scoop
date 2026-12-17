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

工程默认最低版本为 iOS 17.0。在 `ios/App.xcconfig` 设置 `IPHONEOS_DEPLOYMENT_TARGET` 可调整整个工程。单次构建可用 `scoop ios build --ios-deployment-target 26.0`，`scoop ios run` 同样支持。终端构建依次采用显式选项、环境变量 `IPHONEOS_DEPLOYMENT_TARGET`、工程设置。Xcode 宿主和 Scoop framework 使用同一版本。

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

## 选择宿主接收的系统事件

在应用成员的 `Cone.toml` 中填写需要的功能，然后运行 `scoop ios generate`。新建应用默认使用空列表，所有组合共用同一个 Xcode 工程模板。终端 `build` 和 `run` 会自动同步，直接从 Xcode 构建时先手动生成一次。

```toml
[tool.ios]
host-features = ["open-url", "notification-response"]
```

| 功能 | `src/ios.scoop` 回调收到的值 |
| --- | --- |
| `open-url` | 事件 4，`scene` 是目标场景，`payload` 是一个 `UIOpenURLContext`。新场景连接和已打开的场景都能收到。多个 URL 逐个交付。先在应用的 `Info.plist` 注册 URL scheme，可用 `xcrun simctl openurl booted 'myapp://example'` 验证。 |
| `notification-response` | 事件 5，`scene` 是因通知响应而连接的场景，`payload` 是对应的 `UNNotificationResponse`。运行中的通知动作由通知库自己的 `UNUserNotificationCenterDelegate` 接收。冷启动时该代理也可能收到同一次点击，可用事件 5 定位初始窗口，把业务动作统一交给通知中心代理执行一次。 |

两个指针仅在这次主线程回调中借用。在对应的 `when (event)` 分支将它们交给消费该事件的原生桥接函数，若需异步处理，先复制所需值或持有原生对象。连接事件 1 先于同一场景的启动负载。URL scheme、通知授权和签名能力由应用配置。

选择照片、分享文件等从当前窗口发起的操作只需添加相应 Cone 依赖。Kit 库在自己的 `[[native.libraries]]` 声明所用 framework。启用上面的场景转发只使用 UIKit。删除功能并重新生成后，对应的可选转发代码也会移除。

## 通过 Swift 调用系统 API

在应用或依赖 Cone 中用 `[[native.swift]]` 声明 SwiftPM 静态库，设置 `when = { os = "ios" }`。Swift 函数可在内部使用 CryptoKit 等系统 API，通过 `@c` 导出 C ABI，再由 Scoop 的 `@Extern` 调用。该 Cone 用 `[[native.libraries]]` 声明用到的系统 framework。`scoop ios build` 和 Xcode 会按当前设备或模拟器选择 SDK。安装[示例阅读器](https://github.com/scoop-lang/scoop-example)后，可用 `scoop example language/swift-bridge` 查看完整的 CoreText 示例。

## 维护工程

| 要改什么 | 在哪里改 |
| --- | --- |
| Scoop 代码和依赖 | `src/` 和 `Cone.toml`。直接 Build 即可编译变更的本地依赖。 |
| Swift UIKit 宿主及资源 | `ios/Host/AppDelegate.swift` 初始化 Scoop，`ios/Host/SceneDelegate.swift` 处理场景事件。Xcode 会自动纳入新源文件和资源。 |
| 宿主与 Scoop 交换的函数表 | `ios/Bridge/AppApi.h` 和配套的 Scoop 声明。宿主通过 `import ScoopApp` 使用公开接口。 |
| Bundle ID、版本、部署下限、签名 | `ios/App.xcconfig` 存放共享设置，`ios/Info.plist` 存放场景清单，`ios/Local.xcconfig` 接受本机覆盖。 |
| 场景包装与 Xcode 构建规则 | 运行 `scoop ios generate`。生成器维护 `ios/Generated/ScoopSceneHost.swift`、`App.xcodeproj/project.pbxproj` 和共享 `App.xcscheme`，这些文件可以提交。 |

`generate`、`build` 和 `run` 都接受成员目录或 `Cone.toml` 路径。已有 `native-app` 提供上表的宿主、桥接头和配置后，使用 `scoop ios generate <成员路径>` 即可接入。工程目录默认在成员的 `ios/`，也可用 `--project-dir` 指定相对于成员目录的位置。Gallery 的宿主就在成员目录内。[Gallery 示例](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/README.md#在-iphone-和-ipad-上运行)

接入自定义宿主时，在 `Host/` 用 `ScoopSceneEventHandling` 实现静态方法 `handle(_:in:payload:)`。计数器的场景代理继承 `ScoopSceneHost<CounterSceneEvents>`。在 `Info.plist` 的 `UISceneDelegateClassName` 填入该代理的模块名和类名，例如 `$(PRODUCT_MODULE_NAME).SceneDelegate`。UIKit 创建代理后，生成的生命周期方法把事件交给应用自己的 Scoop 函数表。从 Objective-C 模板迁移时，把原 `main.m` 的应用和场景逻辑移到两个 Swift 源文件，移除旧入口和旧的 `Generated/ScoopSceneHost.h`、`.m`。运行 `scoop ios generate` 更新工程。[计数器宿主](templates/AppDelegate.swift) · [计数器场景](templates/SceneDelegate.swift) · [Gallery 自定义回调](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/ios/Host/SceneDelegate.swift)

共享配置默认从 `~/.scoop` 读取工具、头文件和目标库。用其他安装根执行 `new` 时，新项目会在忽略提交的 `Local.xcconfig` 中记录它。在另一台 Mac 检出项目时，将本机安装根填入该文件的 `SCOOP_TOOLCHAIN_ROOT`。如驱动或目标库独立安装，再设置 `SCOOP_EXECUTABLE` 或 `SCOOP_SYSROOT`。开发仓库可设置 `LLVM_SYS_221_PREFIX` 指向配套 LLVM。这样从 Finder 打开的 Xcode 也能找到同一工具链。[开发安装](../../scripts/README.md) · [工程和构建契约](../../docs/scoop-ios/DESIGN.md)
