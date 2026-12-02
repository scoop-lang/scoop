# WinUI 组件实施记录

范围见 [DESIGN.md](DESIGN.md)。分支：codex/winui-components-fluent。开始日期：2026-12-03。

| 大项 | 状态 |
| --- | --- |
| NumberBox | 已实现并加入 Gallery；Windows release 的含测试语义检查通过，8 项模型测试全部通过；真实 Gallery 交互在整批完成后统一验证 |
| TimePicker、ColorPicker | 模型、输入／选择交互和 Gallery 页面已写入；正在用新工具链检查并重建 |
| CommandBar、DocumentTabs | 待实施 |
| 可选择列表、虚拟卡片网格 | 待实施 |
| Fluent | 已确认当前预设参照 Fluent UI Web，正在核对 WinUI 3 资源 |

WinUI 3 资源参考 microsoft/microsoft-ui-xaml 的 5f128f13297aa01ffbc1e9f6fc5d6692ce0aa4a7；源文件保存在 E:/scoop-dep/downloads/winui3-reference。尚未完成的组件不计入已交付覆盖数，原始日志留在仓库外。

NumberBox 的首批验证使用 0.0.0-dev.20261201；后续已切换到安装的 0.0.0-dev.20261203（2cd422d894d57dba3262feca6f52e7f4d7365a60）和 x86_64-pc-windows-msvc-ucrt，按用户要求从工作源码重建全部 GUI Cone。Skia 开发头复用现有依赖；不与旧 ABI 产物混用。后续按输入、工作区、集合大项组织定向验证，避免每个小改动重新链接整个控件测试。

底层 Lucide 库补齐 clock，独立分支 codex/lucide-clock 的 [PR #304](https://github.com/scoop-lang/scoop/pull/304) 已合并；本地 main 已更新并合回工作分支。生成模板、Ruff 检查与 Windows release 下 32 个图标的解析和像素绘制测试通过。新增资源沿用 lucide-static 1.70.0，不引入另一套图标来源。
