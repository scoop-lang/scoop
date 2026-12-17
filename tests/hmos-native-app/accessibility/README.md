# Harmony 语义与系统配置 HAP

使用正式 Input、Button、ScrollArea 和五套主题，在普通 HAP 中验证系统语义查询、编辑动作及实际配置变化。它复用[输入 HAP](../input/README.md)的宿主，在已准备的 API 26 OHOS GUI sysroot 上运行：

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/accessibility/verify.py \
  --scoop "$PWD/target/release/scoop" --sysroot "$PWD/sysroot" \
  --tools-root /path/to/command-line-tools \
  --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-accessibility
```

系统 `uitest dumpLayout` 必须查询到多个编辑器、滚动容器及其按钮。递归批量查询按广度优先返回，使相邻兄弟元素保持连续；控件内部的语义身份与焦点导航顺序不变。测试原生探针观察 SDK 实际收到的节点 ID，验证重排前后身份稳定；系统为 provider 加上的高位树 ID 不属于 Scoop 的节点身份。

动作从独立原生线程调用实际注册的 SDK provider 回调，覆盖辅助焦点及清除、输入焦点、按钮恰一次激活、向前／向后滚动、设置文字、反向 UTF-16 选择、光标查询与移动、拒绝代理对分割，以及关闭后拒绝旧动作。受保护编辑器不通过语义树或光标查询泄露正文。SDK 没有公开 ActionArguments 构造函数，因此带参数用例仅对测试自有参数对象拦截 GetArgument；真实 SDK 对象仍交给原函数。该部分是实际适配器回调验证，不冒充完整屏幕朗读服务操作。

配置测试调用 ApplicationContext 的正式字体比例、颜色模式和语言 API；宿主使用 onConfigurationUpdate 携带的 Configuration，避免在同步通知中读到旧 context.config。字体从 1.0 放大到 1.6 后，文字、按钮和语义边界一起变化，按新边界触摸仍恰好激活一次。随后验证深色模式、阿拉伯语 RTL／locale、恢复配置、shadcn／macOS／Material／Fluent／Liquid Glass 五套主题的实际不同像素、Surface 重建和关闭。减少动态读取系统当前值；真实设置切换、其他系统版本及真机屏幕朗读另行验收。

外层 ArkTS 已避开的系统栏不再重复计入 Scoop 安全区。旋转、显示比例变化和被放弃帧的几何一致性沿用[窗口](../window/README.md)与 [UI](../ui/README.md)的实际验收，本用例集中覆盖新增语义与配置组合。验证结束卸载应用并删除生成工程和设备布局，截图与日志留在指定的仓库外目录。
