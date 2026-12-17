# 生成的 Harmony UI 模板

通过正式 `new --template ui` 创建工程，并调用 `run --profile release --no-sign` 构建、安装和启动。测试只向 ArkTS 增加外部命令触发器，用于调用真实窗口 / 配置 API 和切换 XComponent；Scoop 组件、C++ 桥接及生命周期直接使用交付模板。

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/template/verify.py \
  --scoop "$PWD/target/release/scoop" --sysroot /path/to/installed-sysroot \
  --tools-root /path/to/command-line-tools --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-template
```

首帧不依赖 ArkTS 定时刷新；重建用例中的一次性延时只负责重新挂载 XComponent。覆盖首屏与中文像素、实际语义节点和按钮计数、前后台、Surface 重建、完整窗口关闭后重连、窄视口、横竖屏、系统字体放大后的触摸、明暗 / RTL 配置，以及 HAP 中实际动态库集合。未修改输入的再次构建应复用原 Scoop 动态库；作者源码和工具保持存在。用移动后的打包 sysroot 执行，可同时验证目标预编译资源在安装后的实际消费。

正常或失败退出均卸载测试应用并删除临时工程与设备布局；仓库外保留日志和截图。完整编辑、无障碍动作和 I/O 生命周期分别复用相邻阶段的 HAP 验证，不为每种模板重复全部基础库验收。
