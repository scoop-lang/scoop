# Harmony asyncio 宿主验证

使用正式 `scoop hmos new/run`、`scoop.window.asyncio` 与系统 NAPI libuv 主循环创建普通 HAP。
ArkTS 只提供状态和操作按钮；Scoop 实际执行：

- epoll / eventfd 可读通知、owner 线程回调、就绪和空闲 watch 的非内联注销与借用 fd 保留；非法通知 / fd 的安装失败。
- `attachHarmonyWindow` 内的真实 loopback TCP、timer、WindowDeadline 与根作用域继承。
- 后台线程启动任务后回到 owner 执行；GC 后关闭仍在等待 UDP 的子任务。
- Window 的 native lease 保留到异步清理完成；显式关闭及根取消都等窗口销毁和 watch 注销。
- 重复关闭幂等，之后无业务回调。
- 宿主业务回调抛错后完成同样的异步关闭，并由 onClosed 交付原始错误。

先准备包含 `scoop.window` / `scoop.window.asyncio` 的 HMOS sysroot，设置配套工具链环境，再运行：

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/asyncio/verify.py \
  --scoop target/debug/scoop --sysroot sysroot \
  --tools-root "$HOME/repos/command-line-tools" --device 127.0.0.1:5555 \
  --work-dir /tmp/scoop-hmos-asyncio
```

用例声明 `ohos.permission.INTERNET`。生成工程、安装包及设备布局在完成后清理；
原始日志留在 work-dir，不提交到仓库。此用例验证宿主桥，完整图形 / UI 验证另见相邻目录。

宿主不设置启动报告定时器；HarmonyEventLoopHost 的原生等待线程通过异步 handle 唤醒系统 libuv，退出后才完成注销。无额外 JS 定时器的首屏启动另由[正式 UI 模板](../template/README.md)验证，本用例继续覆盖失败安装、借用 fd、空闲等待线程退休、子任务清理和不同关闭路径。
