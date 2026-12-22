# HarmonyOS 自绘 UI 实验

此目录保留正式 target 建立前的图形实验。基于当前正式 HMOS target 的后续调研见[移植方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PLAN.md)和[宿主主循环探针](host_loop/README.md)。

实验将现有 `scoop.graphics`、`scoop.graphics.text` 和 `scoop.charset` 接入普通 ArkTS / XComponent 应用，验证原生共享库、Skia / GLES、中文、emoji、触摸、GC 与前后台恢复。[实测结果和正式移植范围](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)

画面中的点击区域采用实验命中逻辑，没有使用 `scoop.ui.component.Button`。正式 `scoop.window`、`scoop.surface`、`UiHost`、输入法与无障碍后端尚未实现。Scoop 部分暂借 Linux musl target identity，仅供隔离实验，不得将产物合并到正常 Linux sysroot。

## 前置条件

- macOS ARM64、Python 3.12 或更新版本、Git、ninja、GN。
- 本机 HarmonyOS command-line-tools，以及其 OHOS SDK、Clang、HDC、Node、JRE、OHPM 和 Hvigor。本次使用 SDK 26.0.1.120 / API 26。
- 同 revision 的 `target/release/scoop`、`scoopc` 及配套命令，仓库配套 LLVM 23.1.8；构建方式见[基础实验](../README.md)。
- 先运行基础实验的 `validate.py`，得到其工作目录中的 `sysroot`、`ohos-clang` 和 `unwind`。UI 复用这份实际使用 OHOS 原生资源构建的 core / std。
- Rust 工具链安装 `aarch64-unknown-linux-ohos` 标准库组件。Rust 后端复用仓库锁定的 vendored crates。
- 已连接的 ARM64 鸿蒙模拟器。本次设备为 `127.0.0.1:5555`；应用安装和交互会替换、重启本实验的 `dev.scoop.harmony.probe`。

本例命令从 Scoop 仓库根目录执行。变量指向本机工具及仓库外目录：

```sh
SCOOP_HARMONY_TOOLS="$HOME/repos/command-line-tools"
SCOOP_LLVM_PREFIX="$HOME/repos/scoop-dep/build/package-aarch64-apple-darwin/llvm/installed"
SCOOP_HARMONY_BASE="$HOME/scoop-validation/harmonyos"
SCOOP_HARMONY_UI="$HOME/scoop-validation/harmonyos-ui"
mkdir -p "$SCOOP_HARMONY_UI"
rustup target add aarch64-unknown-linux-ohos
```

`SCOOP_HARMONY_BASE` 必须与基础实验实际使用的 `--work-dir` 一致。更换 SDK、编译选项或源码基线后使用新的实验目录。

## 构建 Skia 与 Scoop 应用

```sh
python3 scripts/checkout_libraries.py
python3 sysroot/libraries/ui/spikes/harmonyos/ui/build_skia.py \
  --sdk-root "$SCOOP_HARMONY_TOOLS/sdk/default/openharmony" \
  --gn "$HOME/repos/scoop-dep/gn/gn" \
  --work-dir "$SCOOP_HARMONY_UI/skia" \
  > "$SCOOP_HARMONY_UI/skia-build.log" 2>&1

python3 spikes/harmonyos/ui/build_probe.py \
  --sdk-root "$SCOOP_HARMONY_TOOLS/sdk/default/openharmony" \
  --llvm-prefix "$SCOOP_LLVM_PREFIX" \
  --base-work "$SCOOP_HARMONY_BASE" \
  --work-dir "$SCOOP_HARMONY_UI" \
  > "$SCOOP_HARMONY_UI/probe-build.log" 2>&1
```

实验脚本使用检出版本随附的 Skia、FreeType 和补丁，启用 GLES / EGL 并禁用 Fontconfig。所有 C、C++ 与汇编使用 SDK 的 OHOS triple、sysroot 和原生 ELF TLS。

`build_probe.py` 在工作目录生成实验 Cone 清单，链接仓库中的实际源码；以移动端需要的文件集合构建 platform、math、graphics 和 graphics.text。它调用 `build_text.py`，用真正的 Rust OHOS target 构建 charset 后端。C++ 通过独立 SDK 编译和静态 C ABI 库接入，绕过当前 musl target 对 `native.cxx` 的限制，未改变正式构建规则。

主要输出为 `libscoop_probe.so`、`libscoop_callback.so`、`check-callback`。前者为普通 GC 的图形应用；后两者只用于 8 次回调的定向移动 GC 检查。不要给完整图形应用设置 `SCOOP_GC_STRESS_MOVE=1`，该分配压力模式与大字体初始化的组合曾导致模拟器 OOM，详见验收记录。

## 生成和打包 HAP

```sh
python3 spikes/harmonyos/ui/prepare_hap.py \
  --tools-root "$SCOOP_HARMONY_TOOLS" \
  --work-dir "$SCOOP_HARMONY_UI"

(
  cd "$SCOOP_HARMONY_UI/hap"
  "$SCOOP_HARMONY_TOOLS/bin/ohpm" install
  JAVA_HOME="$SCOOP_HARMONY_TOOLS/tool/jre.app/Contents/Home" \
    "$SCOOP_HARMONY_TOOLS/bin/hvigorw" \
    --mode module -p product=default -p module=entry@default -p buildMode=debug \
    assembleHap --no-daemon \
    > "$SCOOP_HARMONY_UI/logs/hvigor.log" 2>&1
)
```

`prepare_hap.py` 在外部目录生成普通 ArkTS 项目，编译 NAPI / XComponent C++ 宿主，并复制 Scoop 共享库和 SDK libc++ 共享库。修改 Scoop 应用或 C ABI 后，应重新执行本步骤，确保 HAP 使用最新模块。

兼容下限采用 `26.0.0`，目标为 `26.0.1`；本次模拟器的 distribution API 版本为 `260000`，把兼容下限写成 `26.0.1` 会导致安装拒绝。输出位于 `hap/entry/build/default/outputs/default/entry-default-unsigned.hap`。当前模拟器允许安装该 debug 包，真机应按工具的正常开发签名流程部署，尚未验收。

## 设备验证

```sh
python3 spikes/harmonyos/ui/verify_ui.py \
  --tools-root "$SCOOP_HARMONY_TOOLS" \
  --work-dir "$SCOOP_HARMONY_UI" \
  --device 127.0.0.1:5555
```

脚本先上传并运行小型 callback 用例，再安装、重启图形 HAP。它检查图形/文字/charset 初始化结果，从系统布局取得 XComponent 的实际位置后注入触摸，验证三次点击、区域外点击、拖出取消、静止停帧、后台停帧、同进程恢复以及恢复后点击。最终计数为 4，应用保留在前台。

成功结果写入 `logs/ui-verification.json`；`logs/ui-app.log`、`logs/ui-layout.json`、`logs/ui-device.log` 与 `ui-probe.png` 分别保存应用日志、系统节点、设备命令和截图。移动 GC 宿主带 10 秒终止保护，远程命令还设 12 秒超时；这只用于小型定向用例。HDC 自身返回 0 不代表安装或远程测试成功，脚本另外检查实际成功标记与应用结果。

## 源码分工与限制

| 文件 | 作用 |
| --- | --- |
| `cone/src/app.scoop` | 普通 native-app 初始化、绘制、触摸与 GC 后计数检查 |
| `cone/src/checks.scoop` | 实际 RasterSurface、文字像素、UTF-8 命中、GBK 与 Unicode 检查 |
| `graphics/gles.*` | 借用宿主持有的当前 EGL 上下文，将默认 framebuffer 包装为现有 RenderTarget |
| `graphics/fonts.cpp` | 目录字体加载及明确注册的字体读取；未实现系统语言回退 |
| `host/entry.cpp` | NAPI 注册、XComponent、动态加载、EGL、触摸和前后台回调 |
| `host/*.ets` | UIAbility 与 XComponent 页面，传递显示比例 |
| `callback/`、`host/check_callback.c` | 独立 native-app 的移动 GC 与回调释放检查 |

应用明确读取 `/system/fonts` 下的 HarmonyOS Sans、简体中文和 emoji 三个文件；这些文件在本次模拟器中可由普通应用读取，但不是跨设备的正式字体路径契约。场景只有一个窗口、一个 EGL 上下文，没有实现正式 VSync 调度、输入法、剪贴板和无障碍节点。完整 UI 可用性应按移植记录中的窗口 / Surface / 系统服务边界继续实现和验收。
