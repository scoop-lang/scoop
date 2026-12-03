# WinUI 组件实施记录

范围见 [DESIGN.md](DESIGN.md)。分支：codex/winui-components-fluent。开始日期：2026-12-03。

| 大项 | 状态 |
| --- | --- |
| NumberBox | 已实现并加入 Gallery；新工具链 Windows release 下 7 项公开模型测试通过，实际 Gallery 步进与变化计数验证通过；标题／错误移到输入框外 |
| TimePicker、ColorPicker | 已实现并加入 Gallery；新工具链下 5／6 项公开模型测试通过；时间分段、确认保留秒值和色谱更新通道值的实际交互通过 |
| CommandBar | 已实现自适应溢出、稳定命令父节点、共享 Toggle／Menu Binding、Toolbar 导航，并加入 Gallery；完整源码及测试检查通过，5 项内部模型运行测试通过；Gallery 构建与交互核验待后续共享样式更新完成 |
| DocumentTabs | 已实现状态、关闭／添加／重排、正文保留、键盘及语义，并加入 Gallery；完整源码、公开消费及 Gallery 检查通过，6 项公开模型测试通过。实际页面发现部分 child order 误用，已修正，等待共享库更新后的交互复核 |
| 可选择列表、虚拟卡片网格 | 待实施 |
| Fluent | 已确认当前预设参照 Fluent UI Web，正在核对 WinUI 3 资源 |

WinUI 3 资源参考 microsoft/microsoft-ui-xaml 的 5f128f13297aa01ffbc1e9f6fc5d6692ce0aa4a7；源文件保存在 E:/scoop-dep/downloads/winui3-reference。尚未完成的组件不计入已交付覆盖数，原始日志留在仓库外。

DocumentTabs 的公开消费测试与此前四个组件一起在新工具链 Windows release 下运行，27 项全部通过。新的 Gallery release 构建完成；实际进入文档页时发现 SceneContext.children 的 order 必须包含全部子项，不能用它过滤未放置项。DocumentTabs 的无添加入口／固定文档分支及 CommandBar 的溢出分支已改用完整子项遍历；原布局只放置可见子项。此项仍需重建后的实际交互确认，不将模型通过视为界面验证完成。

PR #309 已合并到 main 的 886bcb5a186f98513f683da9b056cfaf8058c0d7，并合回工作分支。实际聚焦与焦点提示分开，Slider 提供独立 track／range 状态色；8 项公开消费和 17 项组件回归测试通过。安装工具链的 19 个 GUI 库更新完成；安装后的 27 项组件消费检查与 Gallery 检查通过，Gallery 重新构建成功。实际文档正文切换保留局部计数和一次挂载，未保存关闭 veto 生效；关闭按钮占满标题及 RTL 起始边留白、工具栏内容占满命令空间已定位并修正，完整源码及测试检查通过，等待下一次产物交互复核。

WinUI 3 资源进一步确认开关按压滑块为 17×14。独立分支 codex/winui-switch-thumb-geometry 的 [PR #310](https://github.com/scoop-lang/scoop/pull/310) 已合并到 main 的 ed7416b93d57038048a21b5e34029fc72da83ce8。两轴 Size 缩放与稳定端点中心已补齐；共享／组件源码检查、六个风格相关库及组件库构建、10 项公开状态／几何测试通过。相关工具链更新在合回工作分支后进行。

NumberBox 的首批验证使用 0.0.0-dev.20261201；后续已切换到安装的 0.0.0-dev.20261203（2cd422d894d57dba3262feca6f52e7f4d7365a60）和 x86_64-pc-windows-msvc-ucrt，按用户要求从工作源码重建全部 GUI Cone。Skia 开发头复用现有依赖；不与旧 ABI 产物混用。后续按输入、工作区、集合大项组织定向验证，避免每个小改动重新链接整个控件测试。

底层 Lucide 库补齐 clock，独立分支 codex/lucide-clock 的 [PR #304](https://github.com/scoop-lang/scoop/pull/304) 已合并；本地 main 已更新并合回工作分支。生成模板、Ruff 检查与 Windows release 下 32 个图标的解析和像素绘制测试通过。新增资源沿用 lucide-static 1.70.0，不引入另一套图标来源。

共享样式与工具栏语义的独立分支 codex/winui-ui-foundations 已通过 [PR #307](https://github.com/scoop-lang/scoop/pull/307) 合并，并合回工作分支。SurfaceParts.input、共享 InteractionStyles（含 invalid）、Slider 单独的默认覆盖以及 Toolbar 原生角色已补齐；3 项样式优先级与输入表面测试、3 项 Windows UIA 测试通过。Fluent 预设自身的 WinUI 3 参数调整仍在后续大项中完成。

WinUI 3 开关与单选标记的状态差异需要额外的共享描述。codex/winui-control-states 的 [PR #308](https://github.com/scoop-lang/scoop/pull/308) 已合并，main 更新到 82526b7c58ed72d0cca0453c89bc69764326bdf7 并合回工作分支。SwitchAppearance、平衡帽端几何与 Radio 交互内缩已补齐；6 项公开主题消费测试及 6 项组件接入／基础回归测试通过。已安装工具链的全部 19 个 GUI 库已按合并后的源码重建成功，相关源码已同步；安装后四个组件的 21 项公开消费测试全部通过，其中 CommandBar 为 3 项。

同步 main 的值类型布局与编译优化后，从 ecdfaa264f66336be57ea2e3837ff5524217d629 构建 0.0.0-dev.local.20261203-winui。27 个基础 Cone、四种配套运行时和 19 个 GUI Cone 全部重建成功，复用本机 LLVM／LLDB 22.1.8 与现有 Skia、Windows SDK。公开组件测试集中到独立消费 Cone，18 项 Windows release 测试全部通过；Gallery 检查及构建通过。实际窗口验证 NumberBox 10→11 只通知一次、TimePicker 16:07:11→16:15:11 保留秒值且只通知一次、ColorPicker 色谱更新 RGB 并保留透明度；ColorPicker 的绘制回调已改为在进入子作用域前保存方向，页面进入崩溃已闭合。

新工具链已完整安装到 ~/.scoop/toolchains/0.0.0-dev.local.20261203-winui-x86_64-pc-windows-gnullvm，并设为默认；旧版 sco 启动器已用当前安装器的启动入口更新。默认 sco --version 与工具链目录内的命令均返回上述版本和提交号，UI 库使用新编译器重建的产物。安装后的默认入口消费正式工具链目录，Gallery release 检查通过（41.30 秒）。
