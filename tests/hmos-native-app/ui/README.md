# Harmony UI HAP

使用正式 OHOS window、Surface、UiHost、Label / Button / Lucide 和 shadcn，验证真实控件链及附着的 asyncio。运行参数与[窗口 HAP](../window/README.md)相同，将入口换为本目录的 `verify.py`，日志和生成工程放在仓库外。

`uitest dumpLayout` 经过系统服务查询 XComponent 的语义树，记录 Increment 的实际原生 ID；探针另从外部线程调用系统注册的动作回调，确认点击、辅助动作各恰增加一次。动作探针不代替屏幕朗读服务的完整设备验收。还覆盖实际 pixels、TCP / timer 引发 UI 更新、尺寸变化后的命中、Surface 重绑、前后台保留模型、静止停帧、关闭时异步清理和旧动作拒绝。

HAP 只在 ArkTS 中提供验证按钮、XComponent 与报告。业务 UI、模型和事件处理均为正式 Scoop 控件；原生探针位于测试应用内，不向库增加测试入口。生成工程与安装应用在结束时清理，截图和诊断日志留在指定的工作目录。
