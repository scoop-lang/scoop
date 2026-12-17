# Harmony 输入与编辑 HAP

普通 HAP 使用正式 Input、ScrollArea、TextEditorState、移动拖放和原生编辑菜单。宿主在主线程把 `napi_env` 与 UIContext 交给 `HarmonyApplication.bind`；系统输入法仍调用真实 TextEditorProxy，完整文本通过公开 `inputMethod` JS API 通知。原生探针只在本测试应用中包装 SDK 回调，不向生产库增加测试入口。

运行环境与[窗口 HAP](../window/README.md)相同，使用已经准备好的 OHOS GUI 系统库和配套 release 工具：

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/input/verify.py \
  --scoop "$PWD/target/release/scoop" --sysroot "$PWD/sysroot" \
  --tools-root /path/to/command-line-tools \
  --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-input
```

完整交互用例采用本轮验证的固定模拟器配置：API 26、系统 `7.0.0.107(SP8DEVC00E999R4P11)`、1280×2832 竖屏、3.5 px/vp、小艺输入法中文 QWERTY。先由操作者完成输入法首次服务协议确认，脚本不会代替操作者同意协议。真实键盘与候选词使用该配置下的屏幕位置；改变键盘布局、字号或模拟器尺寸后需重新校准这些交互位置，不能把坐标误点算作库失败。应用声明 READ_PASTEBOARD 与 VIBRATE，剪贴板按钮请求系统读取权限；验证读取的都是本用例先写入的内容。

两种输入证据分开记录：真实触摸 `n`、`i` 和候选“你”，确认候选状态没有提前插入正文且提交只调用一次 InsertText；本版小艺将拼音组合保存在自己的候选栏，没有发出 SetPreviewText。原生回调用例单独验证 `n → ni → 你 → FinishTextPreview` 的连续事务、字素删除、反向 UTF-16 选区、代理对边界和完整 10,000 字符查询。随后在真实输入法中向长正文末尾插入“你”，确认选区与查询仍使用全局坐标。

还覆盖系统注入的 Shift+Left / Backspace、带 Unicode 的公共按键接口和 Ctrl+A / repeat、失焦时的 synthetic release、授权后的空文本与中文 emoji 剪贴板、原生菜单禁用动作与滚动、实际多指 / 滚动 / 后台取消、底部编辑器随真实键盘遮挡滚动、窄浮动遮挡矩形的保留、同窗文字移动、Surface 重建及关闭时输入代理全部退休。HDC 按键注入未提供 Unicode，所以接口测试不冒充真实外接键盘布局验收；窄矩形测试也不冒充切换了真实输入法的浮动模式。

同窗文字移动连续执行三次，检查每次完整开始、落下和源正文删除。最后移除 VIBRATE 声明并重新安装同一应用，验证连续触觉请求返回 Unavailable、编辑会话仍响应输入，并能正常关闭。

正常或失败退出都会卸载应用并删除临时工程和设备布局。生成 HAP、截图与逐次日志均在指定的仓库外目录，正式依赖和共享缓存保留。完整无障碍编辑 / 滚动与屏幕朗读分别见后续语义验证及真机验收记录。
