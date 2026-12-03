# WinUI 组件使用入口

## DocumentTabs

应用持有 `DocumentTabsState(DocumentTabsValue(tabs, selected), binding)`。每个 DocumentTab 使用显式唯一 key 和持久 content；状态的 value 是整个文档序列与选中的一次 Binding。select／close／move／insert／replace 回读实际采纳值，拒绝不会只删正文或单独切换选中项。move(key, before) 的 None 表示移至末尾，close 选中项后优先选择其后可用文档，再选择其前文档。

```scoop
import scoop.ui.*
import scoop.ui.component.*

val first = DocumentTab(ViewKey.Number(1L), "Notes", column { this.label("Notes content") })
val second = DocumentTab(ViewKey.Number(2L), "Draft", column { this.label("Draft content") })
val documents = DocumentTabsState(DocumentTabsValue([first, second], Some(first.key)))
fun documentWorkspace(): View = documentTabs(documents) {
    onCloseRequest = { tab -> !tab.dirty }
}
```

KeepMounted 默认保留非活动正文并暂停输入、绘制、语义及动画，Dispose 释放非活动子树。标题、关闭及加号为独立操作；没有 onAdd 时不提供添加入口。onCloseRequest 收到当前文档，可拒绝未保存项；onClosed 只报告实际移除，onReordered 报告实际 key 与新位置。拖放只移动同一个状态中的实际文档，重排仍保留原 key 和正文；Ctrl+Tab／Ctrl+Shift+Tab 切换，Ctrl+W／Ctrl+F4 关闭，Ctrl+T 添加。完整可运行页面及绑定拒绝、正文生命周期示例见 [Gallery DocumentTabs](../../../sysroot/src/scoop.ui.component/examples/shadcn/src/document_tabs.scoop)。

## CommandBar

`commandBar(Array<CommandBarEntry>)` 提供自然宽度的命令栏；`width` 指定包含 padding 的总宽度，最终仍受父视口限制。`CommandAction` 的显式 key 在 primary 与 secondary 间唯一；标签、图标、enabled、priority 和 alwaysOverflow 属于同一个动作，checked 使用应用持有的 Boolean Binding。低优先级先溢出，同优先级从逻辑 End 起；菜单保留原动作顺序并去掉空分隔符。

```scoop
import scoop.ui.*
import scoop.ui.component.*

val marked = state(false)
val saves = state(0)
fun editingCommands(): View = commandBar([
    CommandBarEntry.Action(CommandAction(ViewKey.Text("save"), "Save", { saves.value += 1 }, priority = 10)),
    CommandBarEntry.Action(CommandAction(ViewKey.Text("mark"), "Mark", {}, checked = Some(marked.binding())))
]) {
    width = Some(480.0)
    showLabels = true
}
```

checked 写入被拒绝时不会调用 onInvoke；已经相同的值也不重复写入。菜单和栏内按钮都按 key 调用当前动作，删除和禁用立即生效。onOverflowChange 只在接受帧报告菜单中的动作 key，不包括分隔符；不要用它再维护一份命令状态。open、onCloseRequest 与 onClosed 沿用原非模态菜单合同。Toolbar 的方向键、Home／End 和 Tab 跳过不可用动作，content 内的编辑器保留自己的输入。完整可运行例子见 [Gallery CommandBar](../../../sysroot/src/scoop.ui.component/examples/shadcn/src/command_bar.scoop)。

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
