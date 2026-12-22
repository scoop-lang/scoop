# 鸿蒙 UI 宿主与系统接口探针

本探针使用正式 `aarch64-unknown-linux-ohos` target 和 `scoop-hmos` 模板，验证 UI 移植方案需要的线程与系统接口。它保留模板的 Scoop native-app 计数器，增加 XComponent、单次 NativeVSync、libuv 观察 epoll、字体配置查询、UIContext 转换和 accessibility provider 查询。无需构建 Skia，也不使用早期实验的 musl 身份。

[调研结果与正式移植方案](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PLAN.md)。2026-11-29 在 macOS ARM64、SDK 26.0.1.120 / API 26、ARM64 模拟器 OpenHarmony 7.0.0.105 验证通过。

## 复现

先按[正式 HMOS 准备说明](../../../../docs/harmonyos/EXECUTION-PLAN.md)准备配套 Scoop 命令、LLVM、sysroot 与 SDK。命令从仓库根目录执行，项目输出目录必须尚不存在，使用 ASCII 路径。`SCOOP_TOOLCHAIN_ID` 等配套设置沿当前安装环境，不另造实验 target。

```sh
export SCOOP_HMOS_HOME="$HOME/repos/command-line-tools"
export SCOOP_SYSROOT="$PWD/sysroot"
export SCOOP_EXECUTABLE="$PWD/target/debug/scoop"
"$SCOOP_EXECUTABLE" install scoop:scoop-hmos
SCOOP_UI_RESEARCH="$HOME/scoop-validation/hmos-ui-research"
mkdir -p "$SCOOP_UI_RESEARCH"

python3 spikes/harmonyos/ui/host_loop/prepare.py \
  "$SCOOP_UI_RESEARCH/HostLoop" --scoop "$SCOOP_EXECUTABLE"
"$SCOOP_EXECUTABLE" hmos build "$SCOOP_UI_RESEARCH/HostLoop" --no-sign

SCOOP_UI_HDC="$SCOOP_HMOS_HOME/sdk/default/openharmony/toolchains/hdc"
"$SCOOP_UI_HDC" tconn 127.0.0.1:5555
"$SCOOP_UI_HDC" -t 127.0.0.1:5555 install -r \
  "$SCOOP_UI_RESEARCH/HostLoop/hmos/entry/build/default/outputs/default/entry-default-unsigned.hap"
python3 spikes/harmonyos/ui/host_loop/verify.py \
  --tools-root "$SCOOP_HMOS_HOME" --device 127.0.0.1:5555 \
  --work-dir "$SCOOP_UI_RESEARCH/verification"
```

SDK 接受 unsigned debug HAP 的模拟器可使用以上命令；真机需正常签名安装。本次只执行了 macOS 宿主复现，不据此声明其他宿主已验收 UI。验证脚本会重启专用应用 `dev.scoop.uiresearch`，点击按钮并切换 Surface，原始结果写到指定仓库外目录。

`prepare.py` 在当前模板上叠加探针，不修改工具模板。因为 XComponent SDK 头引用 C++ 标准库，探针宿主设为 `OHOS_STL=c++_shared`。C++ 开启 `-Wall -Wextra -Werror`；仅忽略 SDK CMake 自动添加但当前 Clang 不使用的 `--gcc-toolchain` 参数警告，沿模板保留 NAPI deprecated 声明处理。

成功输出 `scoop-hmos-ui-host-loop-ok`。验证包含：

- VSync 交付一次，经 uv_async 回到 owner；空闲后刷新报告确认没有自动续订，显式请求可再收到一帧。
- epoll 内的 eventfd 触发一次，uv_poll 在 owner 上收到可读通知，停止 watch 并关闭其自有 descriptor。
- XComponent 创建、销毁和重建在 owner；Scoop 计数在重建后保留。
- 字体配置查询成功并有 alias / language 数据；UIContext 与 accessibility provider 返回有效句柄。

日志内的字体数量和线程 ID 是该 SDK / 模拟器的观察值，不是跨系统固定断言。VSync 源回调允许在不同线程，代码总是投递回 owner。探针的 VSync / async 状态保留到进程退出，实际窗口关闭、在途回调退休、EGL 绘制、完整 EventLoopSession、字体匹配、输入法编辑、无障碍节点与动作均不在本探针验收范围。

清理专用应用：

```sh
"$SCOOP_UI_HDC" -t 127.0.0.1:5555 uninstall dev.scoop.uiresearch
```

源码改动后先使用 SDK `clang-format` 格式化并检查 `probe.cpp`，Python 使用仓库固定的 Ruff 0.16.10，再重新生成或同步探针文件、构建 HAP 和执行验证。原始日志、生成工程及二进制不提交仓库。
