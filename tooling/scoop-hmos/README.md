# scoop-hmos

独立的 HarmonyOS 工程工具，通过 `scoop hmos` 调用；Windows 使用 `sco hmos`。`new --template counter` 是默认的 ArkTS / NAPI / Scoop 计数器；`new --template ui` 创建使用 Scoop 控件、shadcn 和 XComponent 的自绘 UI 应用。两种模板共用 macOS、Linux、Windows 的生成与构建流程。

## 准备与使用

安装正式 `aarch64-unknown-linux-ohos` target 的 runtime、core、std、test 和 native SDK 资源。源码开发环境按 [准备脚本](../../scripts/README.md) 显式构建这些资源，然后安装外部命令：

```sh
python3 scripts/build_external_command.py scoop-hmos --sysroot "$PWD/sysroot"
export SCOOP_EXECUTABLE="$PWD/target/debug/scoop"
export SCOOP_SYSROOT="$PWD/sysroot"
export SCOOP_HMOS_HOME=/path/to/command-line-tools
scoop --sysroot "$SCOOP_SYSROOT" hmos new hello --group dev.example
cd hello
scoop hmos build --no-sign
scoop hmos run --no-sign --device 127.0.0.1:5555
```

PowerShell 中使用 `$env:SCOOP_HMOS_HOME = 'E:\command-line-tools'` 配置宿主工具，随后调用 `sco hmos …`。已安装工具链不需要设置 `SCOOP_EXECUTABLE` 和 `SCOOP_SYSROOT`。`new` 不要求 SDK 或设备连接；如果目录名称不适合作为 bundleName，可分别传 `--name` 和 `--bundle-id`，工具不会改写非法名称。

工具使用 Command Line Tools 中的 Node、OHPM、Hvigor、JRE，以及所选 SDK 的 CMake、Ninja 和 HDC。`DEVECO_SDK_HOME` 缺省为工具根下的 `sdk`；`JAVA_HOME` 可覆盖配套 JRE。验证基线为 Command Line Tools 26.0.1.290、Hvigor 6.26.21、Native SDK 26.0.1.120 / API 26。工程使用 HarmonyOS `compatibleSdkVersion = "26.0.0"`、`targetSdkVersion = "26.0.1"`。

**当前 Hvigor 不接受中文等非 ASCII 工程路径**，会报 `00306003 Invalid project path`。HAP 工程目录应采用 SDK 接受的 ASCII 字符；已验证路径可包含空格。Scoop 源码目录、命令参数和生成器本身支持 UTF-8，但不能据此推导第三方 SDK 支持同一组路径字符。

`--no-sign` 使用 Hvigor 的 `enableSignTask=false`，只产出 unsigned HAP。普通 build / run 沿用 `hmos/build-profile.json5` 中的签名配置。模拟器上可安装未签名 HAP 不代表真机无需签名；真机使用 DevEco 的正常开发签名流程，工具不管理账号、证书或设备策略。

## 命令与文件

| 命令 | 行为 |
| --- | --- |
| `new <path> --group <group> [--name <name>] [--bundle-id <id>] [--template counter\|ui]` | 创建 native-app Cone 和 `hmos/` 工程，拒绝覆盖已有目录。 |
| `generate [input] [--project-dir path]` | 通过 PM 选择唯一 native-app，更新约定宿主的 `scoop.generated.ts`。相对 project-dir 以成员目录为基准。 |
| `build [input] [--profile debug\|release] [--no-sign]` | 默认 debug，执行 OHPM / Hvigor，打印本次构建报告的 HAP 路径。 |
| `run [input] [--profile debug\|release] [--device id] [--no-sign]` | 构建、检查 HDC 安装结果并启动 bundle / ability。无设备或多个设备且未选择时报告候选。 |

`new` 创建的 Scoop、ArkTS、NAPI、CMake、资源、Hvigor 接入语句和 `build-profile.json5` 均由作者编辑。`generate` 不覆盖这些文件，也不重写签名设置。接入已有项目时，保留标准 `default` product / target 和 `entry` module，并在 `entry/hvigorfile.ts` 中接入插件：

```ts
import { hapTasks } from '@ohos/hvigor-ohos-plugin';
import { scoopPlugin } from '../scoop.generated';
export default { system: hapTasks, plugins: [scoopPlugin()] };
```

宿主必须具有 `AppScope/app.json5`、`entry/src/main/module.json5`、`entry/src/main/cpp/AppApi.h` 和 CMake 构建配置。当前模板的 AppApi 是业务 C 函数表，不是通用 ArkTS 桥接协议。已有程序自行保持 Scoop C-layout 与 AppApi.h 一致。

`scoop.local.json` 被 Git 忽略，用于把本机工具位置传给 IDE。`new` 保存当前 Scoop 工具和显式环境覆盖；移动安装或换机器时更新本地配置。环境变量优先于对应配置字段：

| 配置字段 | 环境变量 |
| --- | --- |
| `scoopExecutable` | `SCOOP_EXECUTABLE` |
| `scoopSysroot` | `SCOOP_SYSROOT` |
| `scoopHmosExecutable` | `SCOOP_HMOS_EXECUTABLE` |
| `commandLineTools` | `SCOOP_HMOS_HOME` |
| `llvmPrefix` | `LLVM_SYS_221_PREFIX` |

共享的生成文件只保存 Cone 的相对路径。未配置 `scoopHmosExecutable` 时，IDE 从 `SCOOP_HOME/commands` 或 `~/.scoop/commands` 定位工具。Windows 对应 `.exe`，主驱动名为 `sco.exe`。IDE 自己选择的 native SDK 传给隐藏 `hvigor-library` 命令，与桥接侧保持一致。

## 构建与加载

Hvigor 的 `default@BuildScoop` 无独立输入缓存，每次构建都先执行正常 `scoop build`；依赖、本地源码和 manifest 的更新由 Scoop 判断。任务先于 CMake / Ninja 构建和 ProcessLibs，CLI 与 DevEco 共用这一依赖关系。debug / release 的目标输出在 `entry/.scoop/<profile>`，本次成功的共享库写入 `entry/libs/arm64-v8a/libscoop_app.so`。失败终止 Hvigor，不继续打包或安装旧 HAP。

桥接库使用 SDK 的 NAPI 和 C ABI。首次正常 NAPI 调用才执行 `dlopen` / `scoop_app_init`；初始化状态和 AppApi 保留到进程结束。错误使用公共 `scoop_app.h` 的字节长度，初始化和同步调用失败交给 NAPI。前后台切换和 Ability 重建不卸载模块。默认计数器不依赖 libc++；UI 模板使用 SDK 的 `c++_shared`，HAP 包含 `libscoop_bridge.so`、`libscoop_app.so` 和 `libc++_shared.so`。

## Scoop UI 模板

先安装同目标的 `lib-base`、`lib-gui` 和 native 资源，再创建项目：

```sh
scoop hmos new hello-ui --group dev.example --bundle-id dev.example.hello --template ui
scoop hmos run hello-ui --profile release --no-sign --device 127.0.0.1:5555
```

`src/app.scoop` 是普通 Scoop 组件和状态；`src/host.scoop` 创建 FontCollection、UiHost 和 attachHarmonyWindow，并管理可替换的 Surface 与窗口连接。ArkTS 的 `HostWindow.ets` 转发配置、焦点、实际 viewport、安全区与键盘遮挡，`Index.ets` 提供 XComponent、原生焦点和未消费的按键。应用可直接编辑这些文件；生成器只更新集成文件。

UI 模板声明 `ohos.permission.VIBRATE`，供文字长按选择等默认触觉使用。已有工程可在 `entry/src/main/module.json5` 的 `requestPermissions` 中添加该权限；没有权限时，窗口触觉返回 `Unavailable`，正常交互仍可继续。

宿主以 px 传 viewport / 屏幕原点，以逻辑单位传安全区与键盘交集；系统栏已经被 ArkTS 避开时不重复扣除。Configuration 回调参数决定字体比例、颜色模式和语言；显示比例与字号独立。减少动态来自公开 accessibility API，未知的高对比度 / 减少透明度不由主题推测。固定键盘转为浮动时仅清除已失效的遮挡矩形，可见性继续由实际 TextEditorProxy 通知；真实浮动模式仍需单独设备验收。 返回请求先根据原生编辑器的当前状态收起键盘，其余情况交给 ArkUI 页面；这一路不会重复向 Scoop 注入字符。

进程持有应用模型和一次初始化的 Scoop 函数表，窗口断开则关闭 UiHost、字体与异步连接；onClosed 等待资源与 watch 退休。Surface 单独重建保留当前窗口及模型。异步根错误通过宿主 reportError 报告并关闭连接；示例默认写标准错误，鸿蒙系统日志后端另行处理。UI 模板不默认请求剪贴板读取、网络或振动权限；添加相关功能时按平台要求在 module.json5 声明，并在实际用户操作中取得需要的授权。

[HMOS Gallery](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui.component/examples/shadcn/hmos/README.md)复用同一宿主和公共 Gallery Cone，提供现有组件、五套主题及应用组合。模板交互、重建和安装目录迁移的验证入口见 [UI 模板 HAP](../../tests/hmos-native-app/template/README.md)。

## 验证

```sh
cargo fmt --manifest-path tooling/scoop-hmos/Cargo.toml
cargo clippy --manifest-path tooling/scoop-hmos/Cargo.toml --all-targets
SCOOP_TEST_DRIVER="$PWD/target/debug/scoop" \
  cargo test --manifest-path tooling/scoop-hmos/Cargo.toml -- --include-ignored
```

单元与 CLI 测试覆盖 bundleName、无 SDK 创建、已有目录拒绝覆盖、真实 PM 成员选择、生成器保留作者文件和 mtime，以及 HDC 退出 0 但文本报告失败的情况。设备端完整验证脚本和宿主结果见 [执行方案](../../docs/harmonyos/EXECUTION-PLAN.md)。原始日志和 HAP 放在仓库外。

```sh
python3 tooling/scoop-hmos/tests/verify_device.py \
  --tool tooling/scoop-hmos/target/debug/scoop-hmos \
  --scoop target/debug/scoop --sysroot sysroot \
  --tools-root /path/to/command-line-tools --device <hdc-id> \
  --work-dir ../scoop-validation/hmos-hap
```

脚本创建临时工程并在退出时清理，日志保存在显式工作目录。2026-11-29 在 macOS ARM64、Linux x86-64 GNU、Windows x86-64 分别使用本机 Scoop、LLVM 22.1.8 与对应 Command Line Tools，全部通过：debug / release 页面与按钮、前后台恢复、修改应用源码 / manifest / 本地依赖后直接执行 Hvigor 更新 HAP、未变化共享库 mtime 保持、编译失败不打包或安装旧 HAP、初始化异常显示。6 项 Rust / CLI 测试也在三个宿主通过。

设备为同一 HarmonyOS 7 / API 26 ARM64 模拟器，Linux / Windows 通过 HDC 端口转发连接；每次验证只保留一个宿主的连接。三平台各自在本机构建 HAP，消费同一份 HMOS base / native 资源。Windows 的深层 native 缓存和 debug 构建另有[原生产物验证](../../tests/hmos-native-app/README.md)。

上述结果不代替新版整包发行、DevEco GUI 操作或真机签名验收。macOS x86-64、Linux ARM64 GNU、Linux x86-64 musl 已接入工具与公共资源的打包配置，尚未完成这些宿主上的实际 HAP 验收。base 已提供异步与首批低依赖库，当前集合和验收见[基础库接入记录](../../docs/harmonyos/BASE-LIBRARIES.md)及 [HMOS asyncio](../../docs/harmonyos/ASYNCIO.md)。UI 模板及 Gallery 的本轮设备验收在 macOS ARM64 进行，不能据旧计数器结果宣称新的 UI 宿主已在 Linux / Windows 实测。默认计数器模板仍不增加 UI 依赖。
