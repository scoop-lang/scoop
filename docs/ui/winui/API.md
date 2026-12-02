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
