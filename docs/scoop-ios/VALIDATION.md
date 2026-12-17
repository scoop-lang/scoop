# scoop-ios 本机验收

以下记录保留原版工具在各次验证时的结果。当前工程工具由 [scoop-ios](https://github.com/scoop-lang/scoop-ios) 仓库维护，按该仓库的说明安装和复验。

## Swift UIKit 宿主

在 Xcode 27.2 和 iOS 27.2 上，新建计数器和 Gallery 的 Swift 宿主均通过 arm64 模拟器与设备 SDK 的 Release 构建，最低系统版本为 iOS 17。模拟器中的计数器在浅色和深色下分别从 0 点到 1、从 1 点到 2。Gallery 可打开 Settings，退到后台再恢复，返回目录后打开 Toast 并切换样式。[计数器交互](../../tests/ios-native-app/interaction/InteractionTests.swift) · [Gallery 导航](../../tests/ios-native-app/interaction/GalleryTests.swift)

2026-11-30，用 Xcode 开发签名将两个 Release 包原位安装到 iPhone 13 Pro Max（iOS 27.2.1）。通过 Device Hub 连点两次 `Increment`，屏幕读数依次为 0、1、2。重新启动计数器后，通过 LLDB 在 UIKit 中读到静态文本 `counter-value` 和按钮 `counter-increment`。调用按钮的 `accessibilityActivate()` 返回 `true`，`counter-value` 的标签从 0 更新为 1。

在同一台真机上，Gallery 从后台恢复后仍在原进程的 `Profile settings` 页。返回目录，打开 `Button` 并点击 `Continue`，操作计数从 0 变为 1。设备上免费开发签名的三个应用名额已满，真机 XCUITest 运行器在安装阶段被系统拒绝。

四种宿主功能组合生成的 Swift 文件均通过两个 SDK 的 Swift 6 类型检查。启用两项功能的应用在模拟器上接收了冷启动和运行中的 URL，每个 URL 在同一进程和场景的主线程交付一次。终止应用后点击本地通知，新进程先收到连接事件 1，再收到带原通知标识的事件 5。[宿主功能](https://github.com/scoop-lang/scoop-ios#工程文件)

此前 XCUITest 找不到 `counter-value` 时，SpringBoard 上仍显示打开 URL 的确认框，UIKit 报告应用场景为 `foregroundInactive`。在同一模拟器关闭确认框后，原 Objective-C 应用即通过了读取 0 和点击后读取 1 的断言。同一二进制在新模拟器上也通过了这组断言。计数器测试现在会在找不到标签时报告遮挡它的系统提示。[计数器测试](../../tests/ios-native-app/interaction/InteractionTests.swift)

## Liquid Glass 计数器模板

2026-11-29，在 Apple Silicon Mac 上用开发工具链的 `scoop ios new` 新建项目，通过 `scoop ios run --simulator` 在 iOS 27.2 的 iPhone 17 模拟器运行。XCUITest 在浅色模式点一次 **Increment** 得到 1，切换到深色后再点一次得到 2。测试同时检查了按钮居中，以及状态栏和内容区的背景亮度。该项目的设备 SDK Release 构建通过，内嵌 framework 标记为 iOS，最低版本为 17.0。

## 初版 UIKit 模板与工程工具

2026-11-29，在 Apple Silicon Mac 上用 Xcode 27.2（27B52）和 iOS 27.2 SDK，分别验证了 iPhone 17 模拟器和 iPhone 13 Pro Max 真机。基础用例在仓库外创建，覆盖含空格的路径，使用独立安装目录中的 macOS 命令、目标基础库和公开头文件。

| 场景 | 实测结果 |
| --- | --- |
| 从骨架启动 | `scoop ios new` 创建计数器。通过 macOS 打开新工程，在 Xcode 选择 App 和 iPhone 17，直接按 ⌘R。从空的 DerivedData 构建、安装并启动后，XCUITest 读到 0，点击 Increment 后读到 1。 |
| 增量编辑 | 只把 Scoop 源码中的步长改为 2，再按 ⌘R，XCUITest 读到 0，点击后读到 2。终端的 `scoop ios run --simulator` 同样得到 2。将步长移到本地 Cone，只改该依赖，结果变为 3。无修改时再次构建，产品中 framework 二进制的修改时间相同。 |
| 失败后恢复 | 在 Scoop 文件末尾引入语法错误，Xcode 指向 `app.scoop:27:1`，命令失败并在安装前退出。修复后从 Finder 可使用的 Xcode 应用入口打开工程，执行 Run，默认 DerivedData 中生成应用，模拟器启动了新进程。 |
| 工程更新 | 重复 `generate` 保持生成文件内容和修改时间。自定义 scheme、资源与显示名均保留，构建出的应用包含新增资源和配置后的名称。同名手工工程及非 `native-app` 成员得到对应诊断。 |
| 平台切换 | 用同一工程构建 Debug 模拟器与 Release 设备版本。宿主和内嵌 framework 的 Mach-O 均对应所选平台，最低版本为 17.0，framework 的 install name 为 `@rpath/ScoopApp.framework/ScoopApp`。 |
| 真机签名与交互 | `scoop ios run --device <UDID>` 用 Xcode 开发签名构建并在已配对的 iPhone 13 Pro Max 上安装、启动 `dev.scoop.ios-tool.counter`。手机上点一次 Increment，计数从 0 变为 1。 |
| 现有 Gallery | 用 `--project-dir .` 生成并构建 Release 工程。`scoop ios run --simulator` 从已关机的 iPhone 17 模拟器完成引导、安装和启动。XCUITest 打开 Settings，退到后台再恢复，搜索 Toast 页面，并切换文字方向与减少动态设置。同一工程通过 `--sdk device --no-sign` 构建设备应用。 |

首次安装时，iPhone 报 `MismatchedBundleIDSigningIdentifier`。Xcode 的 Embed & Sign 保留了链接器临时签名中的标识。修复后，在同一 DerivedData 中重新构建，内嵌 framework 的签名标识和 `CFBundleIdentifier` 均为 `dev.scoop.ios-tool.counter.scoop`，真机安装成功。同一工具重新引导 iPhone 17 模拟器并运行计数器，XCUITest 再次验证了 0 → 1。回归测试使用带临时签名的 Mach-O 和 Xcode 的保留元数据参数重签，核对最终标识。[framework 组装](https://github.com/scoop-lang/scoop-ios/blob/main/src/framework.scoop)和[回归测试](https://github.com/scoop-lang/scoop-ios/blob/main/tests/xcode.scoop)

要复验骨架交互，用 `scoop ios new counter --group dev.scoop.ios-tool` 创建测试目标，进入该项目执行 `scoop ios run --simulator "$SIMULATOR_UDID"`。随后从 Scoop 仓库根目录运行以下命令。若修改了步长，在命令前设置 `TEST_RUNNER_SCOOP_IOS_COUNTER_STEP` 为预期值。

```sh
xcodebuild test -project tests/ios-native-app/interaction/Interaction.xcodeproj \
  -scheme Interaction -destination "platform=iOS Simulator,id=$SIMULATOR_UDID" \
  -parallel-testing-enabled NO \
  -only-testing:InteractionTests/InteractionTests/testGeneratedCounter
```

Gallery 使用同一测试工程，启动 Gallery 后将测试选择改为 `-only-testing:InteractionTests/GalleryTests/testGalleryNavigation`。本机原有的模拟器 sysroot 缺少新加的 Liquid Glass 主题库，运行 Gallery 的标准准备命令后构建通过。[Gallery 运行说明](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/README.md#在-iphone-和-ipad-上运行)

## 按功能生成宿主

2026-11-29，在 Xcode 27.2、iOS 27.2 arm64 模拟器上用同一份计数器工程切换配置，构建 Release。分别对 `App.app/App` 和 `App.app/Frameworks/ScoopApp.framework/ScoopApp` 执行 `xcrun otool -L`，与默认计数器比较。

| 成员配置与消费代码 | 主程序新增 framework | 内嵌 ScoopApp 新增 framework |
| --- | --- | --- |
| 单独启用 `open-url`、单独启用 `notification-response`、同时启用两者 | 无 | 无 |
| 同时启用两项，并调用一个声明 UserNotifications 的本地测试 Cone | 无 | UserNotifications |
| 空功能集，调用一个创建 `PHPickerConfiguration` 的本地测试 Cone | 无 | PhotosUI |
| 移除可选功能和测试 Cone 后增量构建 | 无 | 无 |

- iPhone 18 Pro 的冷启动和运行中打开 URL 各向 Scoop 交付了一次准确的 URL。两次回调处于同一进程、同一场景和主线程，窗口已连接。关闭功能并重新安装后，用同一 scheme 打开应用只收到场景连接。
- XCUITest 实际点击了两条本地通知。冷启动先连接场景，再收到事件 5 和正确的 `UNNotificationResponse`。该次点击也进入了测试 Cone 的通知中心代理。应用在后台时点击另一条通知，原进程的通知中心代理收到响应。
- 默认计数器在 iPhone 17 和 iPhone 18 Pro 上通过浅深色和按钮交互测试。Gallery 在 iPhone 17 上使用自定义 Scoop 函数表通过导航、后台恢复测试。
- 命令行验证了两个 workspace 成员各自生成选定功能，非法配置保留已有输出，重复或颠倒功能顺序保留修改时间。独立工具通过 Clippy 和全部 7 项 Rust 测试。[配置和接入步骤](https://github.com/scoop-lang/scoop-ios#工程文件)

### iPhone 18 Pro 的深色截图超时

在受影响的模拟器上，XCTest 经 `testmanagerd`、`simctl ui` 经 `CoreSimulatorBridge` 向同一服务写入外观偏好。出错时两者都能读回深色，但 SpringBoard 没有把变更传给场景。计数器的窗口和视图仍报告浅色，截图背景保持 RGB(242, 242, 247)。先前 `simctl` 成功的那次，日志中有 SpringBoard 切换到深色的记录。复测时也观察到 `simctl` 写入后视图持续 86 秒保持浅色。

单独重启计数器或 `testmanagerd` 后仍能复现。对该模拟器执行 `xcrun simctl spawn "$SIMULATOR_UDID" launchctl stop com.apple.SpringBoard`，系统重新拉起 SpringBoard 后，同一个 `testmanagerd` 的深色请求在约 24 毫秒内传到视图，两个截图取样点均变为 RGB(28, 28, 30)。换回无诊断代码的计数器，使用原来的 8 秒断言，各自启动新的测试进程，从浅色起步连续三次通过，从深色起步再运行一次也通过，并恢复了初始外观。[计数器交互测试](../../tests/ios-native-app/interaction/InteractionTests.swift)
