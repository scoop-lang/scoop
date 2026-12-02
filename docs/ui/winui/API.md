# WinUI 组件使用入口

实际交付与验证见 [PROGRESS.md](PROGRESS.md)，行为合同见 [组件规范](../../specs/SCOOP-UI-COMPONENT-SPEC.md)。

## NumberBox

应用持有数值绑定与 NumberBoxState，NumberBoxState.editor 是唯一编辑文档。界面编辑不会在每个字符时改写数值；Enter、步进和可选失焦提交读取完整草稿。错误与拒绝写入保留草稿，可通过 reset 明确恢复原绑定的显示。

```scoop
import scoop.ui.*
import scoop.ui.component.*

val amount = state<Double?>(Some(1.25))
val editor = NumberBoxState(amount.binding(), NumberBoxOptions(
    minimum = Some(0.0), maximum = Some(100.0), step = 0.25, largeStep = 5.0
))

fun amountField(): View = numberBox(editor) {
    label = "Amount"
    placeholder = "Empty is distinct from zero"
}
```

integers=true 使用没有小数部分的有限 Double，适合数量和 0–255 颜色通道，不改变 Long 的精度合同。parse／format 可接应用的明确格式；解析只在提交或步进中执行。spinButtons=false 隐藏按钮，键盘增减仍可用；enabled／readOnly 限制界面动作，应用仍可通过原绑定更新业务值。

完整运行消费者位于 [Gallery NumberBox 页面](../../../sysroot/src/scoop.ui.component/examples/shadcn/src/number_box.scoop)。Up／Down 调整小步长，PageUp／PageDown 调整大步长，Escape 恢复草稿；composition 期间保持原输入。操作、主题与字体变化使用最新 Props，onValueChange 只报告 Binding 实际采纳的变化。

## TimePicker

`TimePickerState(Binding<LocalTime?>, TimePickerOptions(...))` 保存民用时间和唯一编辑文档。`timePicker(state)` 默认使用选择入口；`editable=true` 开启文字输入，Enter 提交，Alt+Down 打开选择。弹层中的小时、分钟、秒和 AM／PM 只改变待确认值，确认一次写入，取消保留原值。`clock=TimePickerClock.Hour12` 使用 12 小时制；`showSeconds` 与步进选项不会舍入已有时间，也不删去未显示的秒和纳秒。

空值与午夜分别表示 `None` 和 `Some(LocalTime(0, 0))`；required 可拒绝空值。可配置 parse／format 和 AM／PM 标签。外部绑定、关闭 veto、错误、只读和禁用见 [Gallery TimePicker 页面](../../../sysroot/src/scoop.ui.component/examples/shadcn/src/time_picker.scoop)。

## ColorPicker

`ColorPickerState(Binding<Color>, ColorPickerOptions(alphaEnabled=true))` 使用原 sRGB Color；`colorPicker(state)` 提供色谱、Hue／透明度滑块、棋盘预览和 RGB／HSV／Hex 编辑。模型的 RGB 方法使用 0–255 整数，HSV 使用度和百分比，setAlpha 使用百分比。灰色保留 Hue，黑色还保留饱和度；修改亮度可恢复用户选择的颜色。

Hex 输入只在 Enter 或 `commitHex()` 提交；`#RRGGBB` 保留原 alpha，启用透明度后可使用 `#AARRGGBB`。隐藏透明度控件不会改写业务 alpha。无效草稿与拒绝绑定保留错误；`reset()` 恢复绑定的显示。色谱方向键调整饱和度和亮度，拖动 Escape 沿原 Drag 合同撤销，外部更新不会被旧拖动恢复覆盖。回调和禁用／只读演示见 [Gallery ColorPicker 页面](../../../sysroot/src/scoop.ui.component/examples/shadcn/src/color_picker.scoop)。
