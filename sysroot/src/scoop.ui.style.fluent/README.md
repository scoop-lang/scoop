# scoop.ui.style.fluent

普通自绘主题库，提供 `fluentTheme(ThemeMode.Light)` 与 `fluentTheme(ThemeMode.Dark)`，返回实现 Theme 的 scoop.ui.style.ShapeTheme。以 [WinUI 3 控件与主题资源](https://github.com/microsoft/microsoft-ui-xaml/tree/main/controls/dev) 为视觉对照，不依赖控件库，不创建输入区域、State 或任务。资源对照及实际验证见 [WinUI 实施记录](../../../docs/ui/winui/PROGRESS.md)。

正文为 14／20，辅助文字为 12／16，操作字重 400，优先使用 Segoe UI Variable Text、Segoe UI 和通用字体回退。操作面至少高 32、圆角 4、padding 为 11／5／11／6，不强制按钮宽度。明暗模式的预设强调色分别为 #005FB8／#60CDFF，配白／黑文字；hover／press 沿原色的 0.9／0.8 alpha。根背景、文字、控件与边框保留 WinUI 资源的 alpha，普通按钮保持平面，浮动层使用实体底色和两层阴影。

Checkbox 和 Radio 为 20 大小，选中时均填充强调色，Checkbox 的 On／Mixed 分别绘制对比色勾／横线；Radio 的对比色圆点直径 normal／hover／press 为 8／12／4。Switch 使用 40×20 轨道与 12×12／14×14／17×14 滑块，按压增长仍保持端点中心；Slider 使用 4 高轨道和 20 外径滑块，强调内圆直径为 10／12／8。禁用标记、文字、边框沿独立资源。普通焦点外环宽 2；独立 Input 表面在实际聚焦时显示实体输入底色和 2 宽强调底线，局部覆盖最后应用。滚动条保持中性色，默认不带端部按钮，仍可通过 ScrollbarOptions.buttonLength 显式添加。

hover／press 使用 WinUI 的 167／83ms 与 cubic-bezier(0, 0, 0, 1)；Checkbox／Radio 的选择标记即时更新。减少动态沿公共 ThemeMotion 偏好生效。

集合项通过主题 accent 的浅层配色区分悬停、按压与选择；为提高亮色可辨识性，明／暗模式的两级填充 alpha 为 18／12 和 15／10（分母 255）。亮色 hover 比原生的 9／10 黑色状态层更明显。ListView 的选择短条使用圆头，GridView 的选中边框使用强调色及其 hover／press 状态。控件从语义 palette 取得颜色，高对比度与减少透明度保留主题已解析的不透明颜色。

DocumentTabs 通过 `tokens.documentTabs` 使用独立背景：预设页体为 Light #F9F9F9／Dark #282828，未选中按压为 #B3FFFFFF／#733A3A3A，选中标签各指针状态保持与正文相连的实体页体。`tokens.tertiaryText` 保留原生按压文字色；ColorPicker 的 `tokens.colorPickerThumb` 使用原生中性中心，悬停为 Light #171717／Dark #F2F2F2，内部中心保持 10×10，普通 Slider 的强调中心保持原行为。

通过 Theme 查询表面、Checkbox／Radio 标记和 Scrollbar 的 metrics／geometry，再交给主题创建的 ThemePainter 绘制。离屏直接使用普通 Canvas；自绘 Element 通过 ComponentScope 持有 ThemePainterCache，换主题时替换并关闭旧 painter，应用无需逐组件 use。

`fluentTheme(mode, palette = Some(colors))` 可独立覆盖配色来源，系统配色同样通过此参数传入；文字、表面、选择标记、边框和交互状态使用所给语义色，字体、尺寸、轮廓与动效仍属于当前风格。省略 palette 使用风格预设。

`fluentTheme(mode) { ... }` 在所选模式的完整数据上配置 tokens、surfaces、checkbox、radio 和 scrollbar；`theme.copy { ... }` 从当前值继续修改。嵌套块保留未修改字段，完整赋值替换该字段；palette 的修改只修改该配色值，相关部件外观需要同时改变时显式配置。主题工厂返回不可变的普通描述。ThemeSource.current 是整体切换入口；主题及模式变化保留组件身份，实际使用者按新几何布局。公共语义颜色、字体、尺寸、圆角、效果与动画参数通过 tokens 提供。字体使用 family 回退，字体实际存在与 shaping 由 graphics.text 负责。

四类部件共同使用公共 ShapeTheme 算法，各预设显式声明自己的参数，控件不按风格分支。完整 Radio 分组、滚动、动画驱动及点击行为仍属于控件或模型。

用法及资源／效果合同见 [style README](../scoop.ui.style/README.md) 和[主题规范](../../../docs/specs/SCOOP-UI-THEME-SPEC.md)。三组主题的比较、离屏像素、字体、资源和 Metal／GLES 验证位于 [themes 测试 Cone](../scoop.ui.style/tests-cones/themes/Cone.toml)，当前结果见[实施记录](../../../docs/ui/PROGRESS.md)。Linux GNU 使用同一套主题描述及绘图代码。

[组件 Gallery](../scoop.ui.component/examples/shadcn/README.md) 的右上角 Style 下拉框可直接选择 Fluent，并组合 Light／Dark、RTL 和减少动态查看同一组控件。

## Linux GNU

使用已准备的 GNU sysroot，运行共享的主题测试：

```sh
scoop test sysroot/src/scoop.ui.style --test-cone themes --release --sysroot ~/.scoop
```

本主题可用于 Wayland 与 X11 的自绘窗口；名称表示视觉风格，不要求相应操作系统。依赖、测试范围及实际限制见 [Linux GUI 记录](../../../docs/linux-gui/PROGRESS.md)。
