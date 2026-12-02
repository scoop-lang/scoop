# WinUI 组件实施记录

范围见 [DESIGN.md](DESIGN.md)。分支：codex/winui-components-fluent。开始日期：2026-12-03。

| 大项 | 状态 |
| --- | --- |
| NumberBox | 已实现并加入 Gallery；Windows release 的含测试语义检查通过，8 项模型测试全部通过；真实 Gallery 交互在整批完成后统一验证 |
| TimePicker、CommandBar、DocumentTabs | 待实施 |
| 可选择列表、ColorPicker、虚拟卡片网格 | 待实施 |
| Fluent | 已确认当前预设参照 Fluent UI Web，正在核对 WinUI 3 资源 |

WinUI 3 资源参考 microsoft/microsoft-ui-xaml 的 5f128f13297aa01ffbc1e9f6fc5d6692ce0aa4a7；源文件保存在 E:/scoop-dep/downloads/winui3-reference。尚未完成的组件不计入已交付覆盖数，原始日志留在仓库外。

验证使用已安装的 0.0.0-dev.20261201 工具链和 x86_64-pc-windows-msvc-ucrt。开发 sysroot 的旧 ABI 产物未与新工具混用；已从主线源码更新配套 style 和五套主题产物，Skia 开发头复用现有依赖。后续按输入、工作区、集合大项组织定向验证，避免每个小改动重新链接整个控件测试。
