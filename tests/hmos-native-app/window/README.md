# HMOS 窗口与 Surface 验证

普通 HAP 连接正式 `HarmonyApplication`、`SurfaceHost` 和 `SurfaceContent`，验证窗口与绘制生命周期。ArkTS 只提供 XComponent 和测试控制按钮。此阶段没有运行 `UiHost` 或现有 UI 控件；后续组件、输入法与无障碍验证见[实施方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PLAN.md)。

先按[准备说明](../../../scripts/README.md)构建 OHOS runtime、graphics、window、surface 及其依赖，并选用同一套 Scoop 工具。脚本需要 Python 3 和 Pillow，工作目录放在仓库外。

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/window/verify.py \
  --scoop "$PWD/target/debug/scoop" --sysroot "$PWD/sysroot" \
  --tools-root /path/to/command-line-tools \
  --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-window
```

开发环境沿用 `LLVM_SYS_231_PREFIX`、`SCOOP_TOOLCHAIN_ID`、`SCOOP_SYSROOT`，设置配套的 `SCOOP_EXECUTABLE`、`SCOOP_HMOS_EXECUTABLE` 和 `SCOOP_HMOS_HOME`。测试安装未签名 HAP，要求已连接且允许该安装方式的模拟器。脚本不隐式准备系统库。

宿主先用静态回调保留首次 SurfaceCreated 的 OHNativeWindow，XComponent onLoad 中取得 ArkUI context、初始化 Scoop 并绑定实际 Surface。每个长期保存的 native window 都持有自己的引用。Ability 前后台通过 `HarmonyViewState` 更新，onAreaChange 提供实际像素视口以处理零尺寸；XComponent 重建只 unbind / bind，模型与窗口一直存活。

检查覆盖：后台线程 post、非 owner 调用拒绝、关闭后拒绝 post、单次与取消 deadline、实际 NativeVSync 请求 / 回调计数、空闲停帧、动画、尺寸与 density 变化、零尺寸主动重绘、绘制期间配置失效产生 Discarded 且保留已接受的输入几何、Surface 重建、触摸、前后台、存在待处理帧通知时关闭。屏幕像素检查确认红色区域的方向与三角形路径裁剪。测试的 VSync 计数包装继续调用系统服务，不用模拟时钟代替真实回调。窗口业务异常保留为崩溃报告的 fatal message。

日志、布局与截图保存在显式工作目录；正常或失败退出都会卸载 `dev.scoop.hmoswindow`、删除设备布局和临时生成工程。正式依赖与共享缓存保留。真机与其他宿主的运行结果单独登记。
