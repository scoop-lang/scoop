# scoop-ios · iOS 应用与 Xcode 工程设计

`scoop-ios` 是面向 macOS 的 Scoop 外部命令。`new` 创建 iOS 应用骨架，`generate` 生成或更新 Xcode 工程。在 Xcode 选择 iPhone 模拟器并按 ⌘R，就能运行由 Scoop 驱动的应用。修改 Scoop 代码后，再按一次 ⌘R 即可看到变化。选择已配对的真机后，同一工程使用开发团队的签名运行。终端的 `build` 与 `run` 复用同一工程。[使用说明](https://github.com/scoop-lang/scoop-ios)

使用 `dynamic-library` 的应用须同时嵌入并签名共享 runtime、契约库和各插件。独立打包多个 XCFramework 的步骤见[共享库部署](../dynamic-library/USAGE.md#ios)。

设计沿用 Gallery 已在模拟器和 iPhone 上验证的应用结构。UIKit 宿主管理应用生命周期，Scoop Cone 以 `native-app` 形式提供业务代码。此前开发者需要从仓库手动制作 XCFramework。生成的工程把所选平台的 framework 接入每一次 Xcode Build，编译器和公开头文件取自用户安装的 Scoop 工具链。[Gallery 工程](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui.component/examples/shadcn/ios/App.xcodeproj) · [iOS 移植记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/IOS-PORT.md)

## 1. 命令与首次运行

```sh
scoop ios new counter --group dev.example
cd counter
open ios/App.xcodeproj
```

在 Xcode 选择共享 scheme `App` 和一个 arm64 模拟器，运行后显示计数 0 和一个 Liquid Glass 风格的 **Increment** 按钮。按钮每次点击把 Scoop 组件的计数加 1，标签随状态更新。把 `src/app.scoop` 中的步长改成 2，再按 ⌘R，第一次点击就应显示 2。

| 命令 | 行为 |
| --- | --- |
| `scoop ios new <path> --group <group> [--name <name>] [--bundle-id <id>]` | 在尚不存在的目录创建骨架，并用与 `generate` 相同的模板生成工程。Cone 名默认取目录名，按现有 coordinate 规则验证，版本为 `0.1.0`。Bundle ID 默认取 `<group>.<name>`，例如 `dev.example.counter`，也可显式指定反向域名。成功时打印可打开的工程路径。 |
| `scoop ios generate [<Cone 目录或 Cone.toml>] [--project-dir <目录>]` | 省略输入时从当前目录按现有 PM 成员发现规则选取一个 `native-app`。选中多个成员时提示传具体成员路径。工程目录默认是该成员下的 `ios/`，显式相对路径也以成员目录为基准。首次生成和以后更新使用同一命令。 |

`generate` 用 `scoop pm members --json` 取得已展开的成员位置和种类。已有应用提供下节约定的宿主、公开头和 Xcode 配置后即可接入，沿用自己的 `appInit` 及函数表。编译、目标系统库和签名在 Xcode Build 时才需要。[外部子命令与项目创建约定](../specs/SCOOP-IMPL-SPEC.md) · [PM 成员发现](../specs/SCOOP-PACKAGE-SPEC.md)

## 2. 应用目录和工程更新

```text
counter/
  Cone.toml                    # kind = "native-app"
  src/app.scoop                # counter state and UI
  src/ios.scoop                # appInit and UIKit scene lifecycle
  ios/
    App.xcconfig               # shared app and signing settings
    Info.plist                 # UIKit scene and app metadata
    Host/
      AppDelegate.swift        # UIKit entry and Scoop initialization
      SceneDelegate.swift      # app-specific scene event handling
      Assets.xcassets/
    Bridge/AppApi.h            # app-specific C function table
    Generated/ScoopSceneHost.swift # scene event codes and selected UIKit callbacks
    App.xcodeproj/             # generated project and shared App scheme
```

**应用作者维护** `Cone.toml`、Scoop 源码、`Host/`、`Bridge/AppApi.h`、`Info.plist` 和 `App.xcconfig`。Swift 宿主通过 `import ScoopApp` 使用公开 C 模块，在主线程调用一次 `scoop_app_init`，传入非空的宿主表和输出表。成功后，宿主通过输出表转发场景连接、断开和应用退出事件。初始化失败时按 `ScoopAppError.length` 记录错误。Scoop 的 `UIKitApplication` 连接场景，`UiHost` 为每个窗口挂载计数器。计数标签和按钮共享 `liquidGlassTheme()`，所需的 UI 库和原生绘图库由 `ios` 组件提供。[语言入口 §12.4.4](../specs/SCOOP-SPEC.md) · [运行时启动合同 §2.8.1](../specs/SCOOP-RUNTIME-SPEC.md) · [公开 C 头](../../runtime/include/scoop_app.h) · [iOS 组件清单](../../scripts/release.toml)

**生成器维护** `Generated/ScoopSceneHost.swift`、`App.xcodeproj/project.pbxproj` 和共享 `App.xcscheme`。这些文件可以提交。相同功能集重复生成会保留文件的修改时间。移除功能后重新生成，对应的可选回调从实现中移除。其他 scheme、`xcuserdata` 和作者的文件保留。接入时如果同名工程缺少 Scoop 构建 target，命令报告路径冲突。缺少宿主配置或桥接头时也给出具体路径。

成员清单的 `[tool.ios]` 接受 `host-features` 字符串数组。表或字段省略时使用空集。生成器检查字段名、类型和功能名。UIKit 按 `Info.plist` 中的 `$(PRODUCT_MODULE_NAME).SceneDelegate` 创建场景代理。应用在 `Host/SceneDelegate.swift` 选择自己的 `ScoopSceneEventHandling` 实现作为 `ScoopSceneHost` 的类型参数。生成的基类实现 `UIWindowSceneDelegate`，按 UIKit 的调用时序同步转发，先连接应用窗口，再处理该场景的启动事件。处理函数接收场景、事件编号和本次调用内借用的原生对象。

| 功能 | 事件和对象 |
| --- | --- |
| 默认 | 场景连接（1）、断开（2），负载为空。模板的应用代理另外转发应用退出（3）。 |
| `open-url` | 新场景从 `connectionOptions.urlContexts` 读取，已有场景实现 `scene:openURLContexts:`。每个 `UIOpenURLContext` 产生一次事件 4。URL scheme 由应用在 `Info.plist` 注册。 |
| `notification-response` | 系统因通知响应而连接场景时，将 `connectionOptions.notificationResponse` 作为事件 5 交给应用。通知库在启动时安装 `UNUserNotificationCenterDelegate`，接收通知中心交付的动作。冷启动时两个入口可能收到同一响应。应用可在场景回调定位初始窗口，由通知中心代理统一执行业务动作。 |

生成的代码只使用 UIKit 场景接口。应用在自己的 Cone 中选择 Kit 依赖，解析通知、展示照片选择器等功能所用的 framework 由对应 Cone 的 `native.libraries` 链入 `ScoopApp.framework`。[Apple 场景连接参数](https://developer.apple.com/documentation/uikit/uiscene/connectionoptions) · [Apple 通知响应代理](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate)

`Host/` 使用 Xcode 可构建文件夹，新增或移除宿主源码、图片、资源目录后直接 Build。`Info.plist` 放在该文件夹之外，由 `INFOPLIST_FILE` 引用。Scoop 源码与依赖仍由 `Cone.toml` 选择，修改它们也只需重新 Build。调整宿主功能集或升级工程模板后，在 Xcode Build 前运行 `scoop ios generate`。终端 `build` 和 `run` 自动执行这一步。[Xcode 可构建文件夹](https://developer.apple.com/documentation/xcode-release-notes/xcode-16-release-notes)

`App.xcconfig` 保存 Bundle ID、显示名、发布版本、构建号和最低部署版本，设备签名使用 `CODE_SIGN_STYLE = Automatic`。项目可在这里填写 `DEVELOPMENT_TEAM` 或 `CODE_SIGN_ENTITLEMENTS`。文件末尾用 `#include? "Local.xcconfig"` 接受本机覆盖，骨架的 `.gitignore` 将该文件排除。个人 Team 和工具链路径适合放在这里。通过 Xcode 的 Signing & Capabilities 写入工程的设置，若需跨重新生成保留，应将对应值放入 xcconfig，并把 entitlements 文件保存在项目中。[Xcode 配置文件](https://developer.apple.com/documentation/xcode/adding-a-build-configuration-file-to-your-project)

## 3. 一次 Xcode Build 做什么

生成工程包含应用 target `App` 和一个名为 `Build Scoop` 的 aggregate target。`App` 显式依赖 `Build Scoop`，两者使用相同的 iOS 平台和构建配置。共享 scheme 在 Run 时默认 Debug，在 Archive 时选择 Release。应用 target 支持 iPhone 和 iPad。

| Xcode 构建设置 | 交给 Scoop 的值 |
| --- | --- |
| `PLATFORM_NAME=iphonesimulator` | `--target aarch64-apple-ios-sim` |
| `PLATFORM_NAME=iphoneos` | `--target aarch64-apple-ios` |
| `SDKROOT`、`IPHONEOS_DEPLOYMENT_TARGET` | 分别用 `--native-sysroot` 和 `--ios-deployment-target` 传入本次 Xcode 选中的 SDK 路径和最低部署版本，模板默认 `17.0` |
| `CONFIGURATION=Debug` 或 `Release` | 分别传 `--profile debug` 或 `--profile release` |

两个目标都是 arm64。模板据此设置 `ARCHS`，平台选择以 `PLATFORM_NAME` 为准。每次构建只需所选平台的预编译库和 runtime。目标与配置不同的 framework 落入 Xcode 各自的产品目录。[iOS 目标与动态 framework 合同 §2.8.2](../specs/SCOOP-IMPL-SPEC.md) · [Apple 平台定义](../../compiler/target-data/src/apple.rs)

1. **编译 Scoop。** `Build Scoop` 的 Run Script 通过 `SCOOP_IOS_EXECUTABLE` 或用户命令目录调用内部入口 `scoop-ios xcode-framework <Cone.toml>`。清单路径相对于 `SRCROOT` 生成，SDK、配置及产品目录取自 Xcode 的构建环境。辅助入口以参数数组执行下方等价命令。Scoop 沿用 workspace 或独立 Cone 的 `Cone.lock` 与普通构建缓存，路径依赖也进入同一次构建。
2. **组装当前平台的 framework。** Scoop 先输出到 `TARGET_TEMP_DIR` 下固定的位置，其发布锁和内部记录留在临时目录。成功后在 `$(BUILT_PRODUCTS_DIR)/ScoopApp.framework` 放入 Mach-O、`Headers/scoop_app.h`（来自配套工具链）、`Headers/AppApi.h`（来自项目 `Bridge/`）、`Modules/module.modulemap` 和 `Info.plist`。模块名固定为 `ScoopApp`，宿主可直接 `import ScoopApp`。framework 的 Bundle ID 取应用 ID 加 `.scoop`，plist 使用本次 SDK 平台和最低部署版本。[现有 framework 组装逻辑](../../scripts/package_ios_xcframework.py) · [Scoop 输出发布逻辑](https://github.com/scoop-lang/scoop/blob/f7b2a5f5599b01880c3fc339ad0c8c30b46d0a61/compiler/scoop/src/materialize.rs)
3. **编译、嵌入和签名。** Run Script 将 framework 及上述文件声明为输出。`App` 的 framework 搜索路径包含 `$(BUILT_PRODUCTS_DIR)`，运行搜索路径包含 `@executable_path/Frameworks`。组装时从 framework 中的 Mach-O 副本移除链接器生成的临时签名。Xcode 链接该 framework，通过 Embed & Sign 拷入 `App.app/Frameworks`，并以其 `CFBundleIdentifier` 作为签名标识。首次构建时，宿主模块扫描、链接与嵌入各自等到所需文件生成。显式分发模拟器和设备二进制时，现有打包入口仍可用 `xcodebuild -create-xcframework` 合并两个 framework。[Xcode target 依赖](https://developer.apple.com/documentation/xcode/configuring-a-new-target-in-your-project) · [Xcode 构建阶段](https://developer.apple.com/documentation/xcode/customizing-the-build-phases-of-a-target)

```sh
"$SCOOP_EXECUTABLE" --sysroot "$SCOOP_SYSROOT" build "$cone_manifest" \
  --target "$scoop_target" --profile "$scoop_profile" --native-sysroot "$SDKROOT" \
  --ios-deployment-target "$IPHONEOS_DEPLOYMENT_TARGET" \
  --install-name '@rpath/ScoopApp.framework/ScoopApp' \
  -o "$TARGET_TEMP_DIR/scoop/ScoopApp"
```

每次 Build 都让 Scoop 判断更新。仅将根 `src/` 写成 Xcode 输入清单会漏掉新增源、目标条件和本地依赖的修改。`Build Scoop` 的脚本因此设为每次运行，编译与链接沿用 Scoop 自身的命中判断。framework 在组装输入、配置变化或所需输出缺失时更新。Scoop 构建失败就返回其诊断和失败状态，Xcode 停止本次宿主构建。外部构建需要访问实际的依赖目录、PM 缓存与工具链，只在 `Build Scoop` 上设置 `ENABLE_USER_SCRIPT_SANDBOXING = NO`。[Xcode 脚本输入与输出](https://developer.apple.com/documentation/xcode/running-custom-scripts-during-a-build) · [Xcode 构建设置](https://developer.apple.com/documentation/xcode/build-settings-reference)

## 4. 安装与已有应用接入

[scoop-ios](https://github.com/scoop-lang/scoop-ios) 是独立的 Scoop 可执行 Cone，工程模板内嵌在命令中。通过 `scoop install scoop:scoop-ios` 安装到 `$SCOOP_HOME/commands/scoop-ios`，未设置 `SCOOP_HOME` 时使用 `~/.scoop/commands/scoop-ios`。在 Apple Silicon Mac 上用 `scoopup component add ios` 准备设备和模拟器目标。构建默认计数器需要完整 Xcode，主题和控件由 PM 按应用清单解析。运行模拟器还需安装 Simulator runtime。

`new` 在忽略提交的 `ios/Local.xcconfig` 中记录 `SCOOP_IOS_EXECUTABLE`、`SCOOP_TOOLCHAIN_ROOT`、`SCOOP_EXECUTABLE` 及显式选择的 `SCOOP_SYSROOT`，使从 Finder 打开的 Xcode 也能定位用户命令、驱动和公共头。切换工具链或移动工程后按需更新该文件。开发 LLVM 沿用 `LLVM_SYS_221_PREFIX`。[安装根与目标资源规则](../../scripts/README.md)

终端中的 `generate` 优先使用 `SCOOP_EXECUTABLE`，其次使用驱动传入的 `SCOOP_DRIVER` 查询成员。`scoop --sysroot <目录> ios …` 把该目录传给用户命令作为 `SCOOP_SYSROOT`。直接运行独立工具时可以通过本机 `scoopup show` 定位当前工具链。

Gallery 的移动端 Cone 位于 `shadcn/ios/Cone.toml`，页面和模型由 path 依赖共享。UIKit 代码位于 `Host/`，应用表声明位于 `Bridge/AppApi.h`，宿主导入 `ScoopApp` 并复用 Gallery 的 Bundle ID、部署版本和场景清单。在该成员目录运行 `scoop ios generate . --project-dir .` 即可更新工程。在 Apple Silicon Mac 上通过 `scoopup component add ios` 安装设备和模拟器目标资源。[Gallery 成员](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/ios/Cone.toml) · [Gallery 宿主](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/ios/Host/SceneDelegate.swift) · [本地图形库准备](../../scripts/build_target.py)

## 5. 实施顺序和验收

实现规范 §2.7 记录 macOS 外部命令，§2.8.2 定义从源码直接为 Xcode 当前平台生成 framework 的流程。验收覆盖计数器的 `new → Xcode Run`、工程更新、Gallery 接入与独立安装。应用启动遵循已有语言和 runtime 合同。[本机验收记录](VALIDATION.md) · [编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)

| 验收场景 | 可观察结果 |
| --- | --- |
| 仓库外首次运行 | 使用已安装工具链、iOS 组件、新建项目和空的 DerivedData。从 Finder 打开工程并按 ⌘R，首次编译能导入 `ScoopApp`，按钮从 0 点到 1。 |
| 日常编辑与失败 | 修改 Scoop 步长后按 ⌘R 得到 2。用同一工程修改一个本地 Cone 依赖也能看到新行为。无改动再 Build 时复用编译和链接结果。引入 Scoop 语法错误时 Xcode 显示源码位置，本次 Build 失败，修正后可再次运行。 |
| 工程更新与文件归属 | 连续两次 `generate` 后生成文件无 diff。在 `Host/` 添加资源、修改 `App.xcconfig`、保留用户 scheme，更新后仍能读取资源并使用原配置。对同名手工工程及非 `native-app` 输入验证路径和诊断。 |
| 切换目标与签名 | 同一工程从 Debug 模拟器切到 Release 设备 SDK，核对各自的 Mach-O 平台、部署下限、install name 和最终嵌入路径。用已配对且具备开发签名的 iPhone 单列安装启动结果，设备 SDK 构建与真机运行分别记录。 |
| 已有应用 | 使用同一套 `ios` 组件构建 Gallery。打开已有页面并操作一个控件，确认共享源码和自定义场景回调通过生成的工程工作。 |

## 6. 终端构建和运行

`scoop ios build` 默认构建 Debug 模拟器应用并输出 `.app` 路径。`--sdk device --release --no-sign` 可在 Mac 上检查设备构建。`scoop ios run --simulator <UDID>` 和 `scoop ios run --device <UDID>` 使用同一个共享 scheme，通过 `xcodebuild` 选择 configuration 和 destination。从该次构建设置取得 `TARGET_BUILD_DIR`、`WRAPPER_NAME`、`PRODUCT_BUNDLE_IDENTIFIER`，据此定位实际应用。模拟器用 `xcrun simctl` 引导、安装并启动，真机使用 Xcode 的开发签名和 `xcrun devicectl` 安装并启动。[Apple 命令行工具](https://developer.apple.com/documentation/xcode/xcode-command-line-tool-reference)
