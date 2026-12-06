# scoop.ui

文本宿主的 `primarySelection = TextPrimarySelectionOptions(publish = true, paste = None)` 控制原生 PRIMARY 与中键粘贴。导出遵守复制／保护规则；中键先读取原 PRIMARY，再按 Accepted 落点执行同一粘贴策略和 undo。`contextMenu { systemServices = false }` 可关闭 PreferSystem 菜单的系统文本服务，标准编辑项不受影响；建议和服务返回均绑定打开时的文档与修订。`TextEditOptions.automaticTextReplacement` 默认 false，显式启用后只处理原生输入完成的提交，并在应用 policy 前合并为一次编辑。`TextTouchOptions.hapticFeedback` 控制长按成功后的单次反馈。平台可用范围见[核查记录](../../../docs/ui/interaction-polish/TEXT-SERVICES.md)。

macOS 的 Services 子菜单直接由 AppKit 填充，保留系统名称、分组和适用性判断。返回文本通过同一 Paste policy 与撤销事务替换原选区；只读字段只导出，保护、遮蔽或禁止复制的字段不提供服务。打开期间变更正文、选择或读写状态会停止旧服务请求。

独立文本控件可用 `scoop.ui.text.drawTextLayout` 在 SceneContext 绘制自己持有的 TextLayout，复用普通 ParagraphHost 的文字记录和缓存路径；布局所有权仍由调用方管理。

普通 Scoop Cone 实现的声明式自绘框架。Component 是保留身份的 class，以成员 State 保存状态，通过 render 返回不可变 View 描述。Element 使用公开的约束、子项测量／放置、Canvas、InputArea 和 Surface 动画绘制自身。框架不提供 Label、Button、默认样式或容器布局策略。

当前提供 macOS aarch64／x86_64 与 Linux GNU x86_64 实现，包含独立自绘闭环及公共文本子包；基础控件由独立的 `scoop.ui.component` 提供。公开合同见 [UI 规范](../../../docs/specs/SCOOP-UI-SPEC.md)，macOS 验证见 [实施记录](../../../docs/ui/PROGRESS.md)，Linux 验证见 [Linux GUI 记录](../../../docs/linux-gui/PROGRESS.md)。

HMOS 原生 HAP 使用同一 `UiHost`：将它传给 `scoop.window.asyncio.attachHarmonyWindow`，在 `SceneConnected` 中调用 `host.attach(window, create, fonts = Some(fonts))`，在 onConnected 中绑定实际 XComponent / UIContext。Label、Button、Lucide、样式和状态更新仍使用公共 API。业务 scope、UiHost 和字体集合的关闭顺序见[完整 HAP 用例](../../../tests/hmos-native-app/ui/app.scoop)；系统输入、无障碍和配置的具体通过范围见[鸿蒙实施记录](../../../docs/harmonyos/UI-IMPLEMENTATION.md)。

## 内容缩放与旋转

`scope.transformGesture(area, TransformGestureOptions()) { event -> ... }` 将原生缩放／旋转和直接接触的双指变换沿同一 InputArea 组合，返回随挂载关闭的行为。`enabled`、`magnify`、`rotate`、`contacts` 可分别配置；`contactThreshold` 默认 8，只影响直接接触的局部移动阈值，必须有限非负。`update` 替换配置和回调，`cancel` 结束当前会话，`isTransforming` 查询是否仍活动。Started／Changed／Ended／Cancelled／Discrete 提供局部位置、累计 scale／rotation、本次 scaleDelta／rotationDelta 与 input；倍率相乘，旋转为顺时针弧度相加。input 为 Native 或带两个 ContactId／ContactKind 的 Contacts，保留真实来源。

双指达到启用变换的阈值后，一次取得两个接触的归属；完整初始变换只计入一次，跨半圈的旋转继续累计。一指结束会完成当前变换并取消另一指的归属；第三触点、被阻止的移动／结束、失效几何、配置变化和关闭都会收尾，晚到更新不会重启。行为只报告变化，由应用更新实际内容。窗口滚轮不会自动缩放应用，离散 swipe 使用下述公共 SwipeGesture。[可运行手势示例](examples/gestures/README.md)同时提供按钮、Tab／Enter／Space 和语义 Invoke，复用同一业务操作。真实触屏／笔与各平台输入仍单独验收，见[双指窗口测试](tests-cones/transform-gesture/README.md)。

## 直接触摸与笔尖

`scope.press` 从 Surface 的 Contact 路由处理单接触 tap，`PressOptions.touchThreshold` 默认 8 个窗口逻辑单位，可配置为有限非负值。接触不产生 hover；移动超阈值后移回不会恢复点击，第二触点、取消或被拦截的结束也不会补触发。鼠标、触点和键盘候选互斥，原来的键盘及语义动作继续使用相同业务入口。

`scope.longPress(area, LongPressOptions()) { sample -> ... }` 提供单次长按，enabled 默认 true，delay 默认 500 ms，threshold 默认 8 个窗口逻辑单位；可独立配置。sample 保留真实 ContactState 与 Accepted 局部 position。update 替换配置及动作，cancel 取消候选／归属，scope 卸载自动关闭。普通短按不被消费，达到期限并取得原接触归属才执行一次；零延迟也经一次性 deadline，移动超限、第二触点、失焦、配置变化及关闭都会收尾。行为与文本触摸共用识别逻辑，实际菜单消费者与窗口覆盖见 [Press／Drag／LongPress 测试](tests-cones/press-drag/README.md)。

`scope.drag` 默认接受鼠标、直接触摸／笔尖；`DragOptions.mouse` 与 `contacts` 分别开关，`button` 只选择鼠标按钮。达到轴向阈值后接管原触点路径，取消后代点击候选；`DragSample.input` 保留 `DragInput.Mouse(button)` 或 `Contact(id, kind)`，`startTime` 是原始按下时间。第二触点使单接触拖动以 AdditionalContact 取消；被阻止的移动以 PreventedMovement 取消，不在后续释放时继续提交。已有 Slider、滚动条 thumb 等消费者使用同一路径。

`scope.swipeGesture(area, SwipeGestureOptions()) { sample -> ... }` 组合原生离散 swipe 与直接接触的快速轴向滑动。axis 默认 Horizontal，enabled、native、contacts 默认 true，mouse 默认 false；distance 默认 48 个 Accepted 局部逻辑单位，maxDuration 默认 500 ms，均须为正，距离须有限。直接来源复用 Drag，在阈值后接管，正常释放仍满足距离、时长及主轴方向才动作一次；取消或超时不补点击。原生来源使用系统交付的方向，不套用直接输入的距离／时长门槛。sample.direction 为局部 Left／Right／Up／Down，position、time 与 Native／Mouse／Contact 来源保留真实值。

可选 `accepts: (Point) -> Boolean` 按起点的 Accepted 局部坐标准入。`update` 替换配置和动作，实际配置变化取消直接候选，单独替换动作保留它；`cancel` 取消当前候选，卸载自动关闭。原生 swipe 接替本行为的直接候选后，迟到释放不会重复动作。区域变换影响方向，普通滚轮不转成 swipe；应用继续提供按钮、键盘或语义等价命令。组合回归见 [Press／Drag／LongPress／Swipe 测试](tests-cones/press-drag/README.md)。

应用需要自己的识别逻辑时，可从 `InputEvent.Contact` 读取原始触点，沿 `scope.claimContacts(ids)` 成组接管，并处理不可取消的 Cancelled 和事件完成通知；不需要向 Window 增加手势枚举。`InputActivity.hasContact` 让活动触点所属的虚拟条目保持。真实触屏与其他平台仍按设备矩阵验收；受控队列组合验证见 [Press／Drag 测试](tests-cones/press-drag/tests/contact.scoop)。

## 组合与状态

- `component(create, key)`／`component(props, create, key)` 在挂载时创建组件；`element` 以相同方式创建自绘元素，并接收显式 children。
- `lazyElement(source, create, retention, key)` 及带 props 的重载创建按需容器，由 LazyElement 选择实际准备、测量和放置的条目；retention 缺省为 ItemRetention.Dispose。
- `state(initial)` 支持成员属性委托，也可以由普通业务 Store 持有并供多个组件共享。render 中读取的 State 建立依赖；写入通知在 owner 上合并，条件读取改变时替换订阅。
- 独立 Store 或控件在修改借用的文档模型之前，可用 `State.checkMutation()` 检查 owner 和 UI 阶段。它不读写值、不登记依赖或通知；正常 `value` setter 继续检查实际修改时机。
- `Props<P>.value` 提供最新父级输入；`State.binding()` 或 `binding(get, set)` 读写原状态，不创建另一份值。
- key 在直接父级内生效，节点类别及组件和 Props 的完整类型参与匹配。新挂载必须返回新的 class 实例；普通更新保留实例与本地状态。
- 业务依赖可通过语言 Context 在实际运行／挂载入口安装。临时创建 View 不捕获 Context，属性委托在组件初始化时绑定一次。

State 在创建它的线程读写；render／measure／scene／draw 不允许写入 State。后台结果通过窗口 ApplicationProxy 或现有 EventLoopSession 投递到 owner，再修改状态。逻辑更新不依赖 drawable，隐藏窗口仍可更新 Props、卸载子树及关闭资源。

## 应用根与原生资源

`UiHost.attachApplication(active) { scope -> MyApplication(scope) }` 挂载 `ApplicationComponent`，返回 `UiApplication?`。每个宿主至多一个应用根，可同时保留多个窗口根；应用根自身没有 Window、Surface、默认字体或 GPU context。其 render 返回 `ApplicationContent`，用 `applicationElement(props, create, key)` 描述具有 Props、onMount、update、onUnmount 的 `ApplicationElement`。菜单等原生资源在挂载或 update 中创建和修改，Binding 的显示值在 render 中读取。它与窗口树共用 State 依赖、key 匹配和按需更新队列。

ApplicationScope 和 ComponentScope 均提供 application、uiHost、resource、onDispose、dispatch，以及 observeMenu、observePopup、observeModal、observeFileDialog。事件按实际资源身份交付，登记可提前关闭，卸载自动注销；已完成的 session 在登记时交付一次已有结果。`dispatch` 把库自己的回调放回所属错误边界。应用根失败先清理，再调用 `onApplicationError`；窗口根失败仍调用 `onRootError`。处理器正常返回时其他根可继续工作，默认重新抛出并关闭宿主。

`UiApplication.close()` 只卸载应用根。窗口全部关闭后是否继续运行由 ApplicationOptions.lastWindowPolicy 决定；托盘应用应使用显式 Application 和 UiHost，而非默认关闭最后窗口即退出的 `runUiApplication`。独立托盘组件通过普通 ApplicationElement 协议接入，UI 核心不依赖托盘 Cone。

`ComponentScope.observeFrameMetrics` 立即交付当前窗框快照，随后由真实 FrameChanged／GeometryChanged 通知更新。`scope.createWindowRegion(WindowRegionKind.Hit(...))` 随挂载管理原生命中区域；在 `SceneContext.place(handle, rect或path)` 中放置，只有真实 Accepted 帧才发布最终 transform／clip。Shape／Input 每个窗口各允许一个登记，按后端能力检查；禁用、输入边界和卸载可立即撤销命中资格。细节见[应用挂载规范](../../../docs/specs/SCOOP-UI-DESKTOP-SPEC.md)和[Surface 区域规范](../../../docs/specs/SCOOP-SURFACE-FRAME-SPEC.md)。

无窗口生命周期验证见 [application](tests-cones/application/README.md)，共享状态、错误隔离与 Accepted 区域组合见 [desktop](tests-cones/desktop/README.md)。

## 系统交互偏好

`UiHost.attach(..., preferences = uiPreferences { ... })` 和 `runUiApplication` 为每个根设置独立覆盖。默认各项为 None，跟随系统；例如 `reduceMotion = Some(true)` 请求减少动画，`caretBlinkInterval = Some(Duration.ZERO)` 请求光标常显。`UiWindow.preferences` 可以整体替换，字段恢复 None 后重新跟随当前系统值。

`scope.interactionPreferences` 读取有效快照，render／update／measure／scene／draw 的读取会随变化失效；`scope.observeInteractionPreferences { ... }` 接收后续变化，随挂载自动注销。系统无法查询的字段仍为 None，不通过每帧查询或轮询补值。TextEditHost 的闪烁与宽度默认继承根；`TextEditOptions(caretBlink = Some(duration))` 和 `TextEditAppearance(..., caretWidth = Some(width))` 可局部覆盖，后者以逻辑像素计。系统物理宽度会按窗口缩放换算，宽高比使用实际排版高度；对外 caret 查询保留最后 Accepted 帧的宽度。

## 语义资源与原生 accessibility

LazyElement 可为自己的 List 节点调用 `updateCollection(source, items, viewport)`，其中可选 `ItemSemantics(source, describe, search)` 必须绑定同一 ItemSource 快照。数据描述在只读 evaluation 内查询，不执行 build 或写入 UI State；未提供描述时名称未知，只公布实际身份与集合位置。框架只给已挂载行建立具体语义子树，行回收不删除数据级条目；实际几何沿同一 Accepted 场景发布。Realize 经原挂载流程仅准备请求行，在原生返回边界前保留真实子树，随后恢复回收。可选 viewport 必须是本 Lazy 挂载实际拥有的 ScrollViewport；显露通过原 pinnedItems 测量／放置，并复用 Accepted 滚动路径，完成或取消后释放保留。数据声明 focusable 且已绑定 LazyFocus 时，条目聚焦沿真实按 key 焦点路径。Component 的 VirtualList 自动绑定这些控制器。混合集合的总计、说明等项使用 `SemanticItemProperties(selectable = false)`，选择模型不会为其补上 selected 状态，原生选择列表与动作也排除该项；它仍可阅读和聚焦。


表格中的详情、说明等整行内容用 `SemanticGrid(hasCells = Some { rowKey -> ... })` 区分。返回 false 的行没有列单元格，原生查询暴露它已经挂载的真实控件子树；不要为其声明 `SemanticTableCell` 或绑定列 ItemSource。未挂载内容只提供行元数据，查询不创建 View，嵌套表格保留自己的行列与操作。普通表格省略该参数即可。

`ComponentScope.semantics` 在构造／挂载时登记 `SemanticsHandle`；角色、属性与动作从 `scoop.window.accessibility` 导入，三个桌面平台使用同一声明。一个挂载可以有多个节点，普通布局默认透明，`routeSemanticsChildren` 指定子挂载的语义父级。下面的包装不改变子项布局，也不为语义登记创建 InputArea：

Portal 内容默认从窗口语义根独立发布，不继承触发器所在的行、单元格或文本容器路由。虚拟网格单元格旁声明的菜单因此可以由原生客户端读取和执行。层内普通路由、显式 parent、模态输入限制与焦点恢复仍沿原合同；这不改变逻辑挂载或生命周期。

```scoop
import scoop.graphics.*
import scoop.ui.*
import scoop.window.accessibility.*

fun namedRegion(name: String, content: View): View =
    element(name, { props, scope -> NamedRegion(props, scope) }, [content])

private class NamedRegion(private val props: Props<String>, scope: ComponentScope): Element<Unit>(scope) {
    private val semantic = scope.semantics(SemanticRole.Group)
    init { scope.routeSemanticsChildren(Some(semantic)) }
    public override fun update(): UiInvalidation {
        semantic.update(SemanticProperties(name = Some(props.value)))
        return UiInvalidation.None
    }
    public override fun measure(context: MeasureContext, constraints: Constraints): LayoutResult<Unit> {
        val child = context.measureChild(0L, constraints)
        context.placeChild(0L, Point(0.0, 0.0))
        return LayoutResult(child, Unit)
    }
    public override fun scene(context: SceneContext, layout: Unit) {
        context.semantics(semantic, Rect(0.0, 0.0, context.size.width, context.size.height))
        context.children()
    }
}
```

属性与结构在普通逻辑更新结束后发布，直接更新 handle 也沿现有宿主队列生效，不要求 drawable。场景登记参与缓存重放，仅在 Accepted 后发布当前 transform／clip 的几何；Discarded 保留仍匹配的旧几何。名字或值改变会使旧几何不可用，后续匹配场景恢复它。`geometry=None` 与已布局但被裁剪的 `visibleBounds=None` 分开。

paint 内新增虚拟项时，布局收尾仍先落实标签、内容合并关系和内容修订，再捕获几何；平台快照与激活点合并到帧完成时发布。Discarded 也会发布逻辑变化，但不会采用本帧候选几何。帧外更新及隐藏窗口的逻辑发布继续沿原宿主队列执行。

负责绘制的后代 Element 也可登记逻辑祖先持有的 handle，供组合控件沿用原 Component 的资源与实际 FocusTarget。兄弟、后代或跨根资源不允许登记；同一节点每帧仍只登记一次，几何登记不会移动它的语义父节点或资源归属。

`context.semantics(handle, shape: Path)` 可登记非矩形语义区域；它和 Path 输入登记一样使当前场景不缓存，调用后可以关闭 Path。Rect 登记保持可缓存。两者都捕获原生只读命中快照，Accepted 后按实际场景层叠顺序查询，路径孔洞、祖先裁剪和窗口视口共同生效；阅读顺序不随层叠变化。位置失效时同时撤下命中，丢弃帧与关闭释放候选引用。按点定位不提供未经实际输入验证的激活点。

动作使用 `SemanticActions` 的实际回调和结果，经过当前输入边界及 Surface 错误处理；状态更新先完成普通 UI 更新再返回。`bindFocus` 借用本挂载的 FocusTarget，发布实际焦点，并在没有自定义 focus handler 时提供现有 FocusHandle 的入口；尚待显露的焦点请求返回 Busy。关闭父语义 handle 保留独立拥有的子节点，作用域卸载或根关闭退休对应资源；角色替换与根重新附着使用新身份。

普通语义节点自动提供 reveal，静态 Text 无需额外创建 InputArea 或绑定焦点。Scene 登记保存真实滚动路径；显露沿同一 ScrollReveal 和 ScrollPadding 从内向外推进，保持编辑焦点、选区与标签合并规则。等待后续 Accepted 时返回 Busy，只有当前场景确已可见才返回 Completed；更新内容、换绑视口或新的滚动意图结束旧请求。未放置、无法滚出的自有裁剪及失效几何不会假报成功。需要业务实现时可显式提供 `SemanticActions(reveal = Some { ... })`；该回调同样遵守真实完成条件。AppKit 入口是公开的“Scroll to Visible”自定义动作，定向实窗消费者见[语义显露测试](tests-cones/accessibility-reveal/README.md)。

`handle.update(properties, actions, relations = SemanticRelations(labelledBy = [label.id]))` 可引用同一活动根内的标签；同一值还提供 describedBy、errorMessages 和 controls。显式名称／说明／错误（包括空串）优先于关系，标签修改只更新实际依赖者，不必重新 render 控件。handle.relations 返回清理后的当前引用，目标关闭不会将关系转接到相同位置的新节点；update 的关系声明未变化时沿用已清理的当前值，bindFocus 也不重新提交旧引用。更换关系声明仍要求目标活动且属于同根。标签名称变化也使旧几何失效，Accepted 场景使用底层内容版本核对，避免迟到场景恢复不匹配的位置。

`handle.mergeLabels = true` 按语义阅读顺序合并容器内的纯 Text 叶子，默认 false。只有无动作、无焦点绑定、无公开选区、无语义子项且非受保护的文本参与合并；普通分组、链接、可聚焦或可选择文本与嵌套合并容器保持独立。显式 ignored 包装允许继续合并后代，hidden 子树不参与。名称按显式 name、labelledBy、内容文字依次回退；显式空串也保留优先级，合并引用不混入 handle.relations。动态增添动作、焦点或选区后，同一次逻辑发布恢复文本自身的导航和操作，重排／合并／恢复不更换身份，也不要求 drawable。

自定义编辑 Element 可在正常 update 中调用 `semantic.updateTextEditor(host, properties, relations)`，扩展函数从 `scoop.ui.text` 导入。semantic 必须是同一挂载的 TextField；host 仍由原作用域管理。名称、说明、错误、required 和关系来自参数，正文、方向选区与实际焦点来自现有 TextEditHost。required 描述实际表单要求，不通过祖先自动继承，也不执行校验；两个文本投影与静态标签合并均保留它。禁用、只读和 protectedText 使用两者共同施加的限制；受保护用途即使明文显示或显式允许复制，也不向原生查询发布正文／长度／选区。调用方沿原 State 依赖更新控件；仅修改选区不要求新的几何。

原生写入使用 `TextEditSource.Accessibility`，先执行与 Paste 相同的外来文本清洗，再应用统一的 transform、字符／长度策略和撤销事务；只读、拒绝、模型换绑或尚未发布的版本变化不会写入旧目标。只读文本仍可选择；选择不会抢键盘焦点。选择结束 composition 使用 EditCommand，不作为外来文本再次清洗。AppKit 的 UTF-16 单范围与公共 UTF-8 选区相互转换，范围读取不会切断 surrogate。匹配 Accepted 排版的正文几何和按点／词行查询沿同一宿主提供；保留范围由 SemanticTextDocument 追踪编辑端点，换绑、保护或关闭后失效，不保存全文历史。

只读富文本 Element 使用 `semantic.updateSelectableText(host, properties, relations)`，semantic 为同一挂载的 Text 角色。正文包含 StyledText 的 alternateText，选区沿既有区间映射转换；选择替代文字的一部分时，宿主选择完整行内对象，caret 落到对象下游。它不改写宿主的选择通知；在正常 update 和 onSelectionChanged 中刷新语义，业务通知继续由调用方执行。同一不可变内容的正文／映射会复用，单纯拖选不重新复制全文；内容换绑、受保护发布与关闭清理该投影。标记为受保护时不公布正文或选区，也不提供写入动作。

两个宿主都会在菜单模式未禁用时提供 ShowContextMenu。该明确动作可先请求真实焦点，再使用已经提交的 caret／选区锚点打开同一个菜单会话；等待焦点或已有会话结束返回 Busy，无有效锚点或当前资格时拒绝。读取或选择仍不抢焦点。菜单项目、复制策略、文档换绑和迟到动作沿原宿主规则；原生菜单继续提供自己的 accessibility 树。用例见[只读语义文本](tests-cones/accessibility-selectable/README.md)与[文本编辑实窗](tests-cones/editing/README.md)。

`SemanticsReference` 持有实际挂载节点的可观察 id，可通过 `handle.bindReference` 或 `bindReferences` 绑定；重复绑定同一节点不会通知读取者，真实绑定、解绑或关闭会更新其身份。把这些 id 用于 `SemanticRelations`，即可让标签、说明、错误、controls、activeDescendant 和表头随真实目标更新。文本宿主沿同一文档维护保留范围，并把行内动作与替代文字对应到实际语义子对象；显露文字使用 Accepted 文本布局与原滚动视口，不另设编辑模型。

树的 LazyElement 使用 `scope.semantics(SemanticRole.Tree)` 与 `updateCollection(source, Some(ItemSemantics(...)))`。在 describe 中发布 parentKey、hierarchyLevel、siblings、checked 和 busy；用 setExpanded／setChecked 回调写入原数据模型。多列 Tree 直接使用同一 ItemSemantics.grid，行、单元格和表头不另建一棵语义树。无实际 View 的模型集合使用 updateDataCollection 的对应入口；本地用例见[树语义测试](tests-cones/tree-accessibility/README.md)。

登记工厂共用于 AppKit、Windows UIA 和 Linux AT-SPI。三平台构建、外部客户端与读屏器的验证范围分别记录于[实施记录](../../../docs/ui/interaction-polish/PROGRESS.md)，实现存在不等于已完成平台验收。接口见 [UI 无障碍规范](../../../docs/specs/SCOOP-UI-ACCESSIBILITY-SPEC.md)，定向用例见 [逻辑更新与原生动作](tests-cones/accessibility/README.md)、[内容合并](tests-cones/accessibility-content/README.md)、[文本读取与编辑](tests-cones/accessibility-text/README.md)和[实窗场景](tests-cones/accessibility-scene/README.md)。

自定义滚动条可在同一挂载创建 ScrollBar 节点，并在正常 update 以及视口 Accepted 完成回调之后调用 `semantic.updateScrollBar(viewport, SemanticOrientation.Vertical, lineStep = 40.0)`；方向从 `scoop.window.accessibility` 导入，扩展函数位于 scoop.ui。文本编辑器的同名重载从 scoop.ui.text 导入，首参数为 TextEditHost，继续借用其原视口。范围来自真实 Accepted 快照，尚无范围或零范围时忽略条节点。动作沿原 ScrollState 的 User 请求，连续写入保留另一轴的待处理位置；换绑后旧回调不可操作新状态。滚动请求登记与位置呈现分别处理，视觉自动隐藏不移除逻辑能力。

两个专用 update 入口同时绑定真实文本宿主。Scene 仍登记 `context.semantics(handle, bounds)` 并调用原 `host.scene`；宿主在自己的文字坐标、视口和 clip 下捕获文本查询，根仅在匹配内容的 Accepted 帧一起发布。滚动与变换复用同一排版，编辑投影、OTP 的 cell／caret 和行内替代文字采用原映射。AppKit 可查询字符范围、按点范围、屏幕矩形、视觉行与可见范围，查询不请求焦点或重新排版。正文改变、缺少节点／文字登记、解除绑定或关闭撤下旧坐标；普通 `handle.update` 解除专用绑定，恢复时再调用对应宿主入口。仅选区变化保留匹配排版，实际 cursor 的上下游偏向也会发布，软换行前后的光标行号不会混淆。详见[文本测试](tests-cones/accessibility-text/README.md)和[只读文本测试](tests-cones/accessibility-selectable/README.md)。

## 数据拖放

本节公共接口适用于 macOS、Windows 和 Linux GNU，分别接入 AppKit、OLE 与 GTK。`DragSourceOptions(mouse = true, contacts = true)` 独立控制鼠标和 Touch／Pen；`DragSourceStart.press`／`pointer` 为原始与当前 PointerState，`input` 保留 Mouse 或 Contact 的真实身份。直接接触达到阈值才准备数据，第二触点或其他行为接管会取消候选。文本的选区拖出复用这一入口，端点把手、短按与滚动保持自己的归属。

`scope.dropTarget(area, DropAreaHandlers(offer, drop, leave), enabled = true)` 在当前挂载借用已有 InputArea，返回随 scope 关闭的 DropArea；同一区域同时只登记一个。offer／drop 的首参数复用 Window 的元数据／自有内容，第二参数为区域局部坐标。offer 只选择实际提供的格式与操作；drop 的 Boolean 表示已经实际接收，不能先排队再返回 true。

每个 UI 根只有一个原生接收资源，沿自己的 Accepted 命中路径由子目标向逻辑父目标协商；拒绝不穿透无关兄弟。Drop 再确认目标、处理器、格式和局部落点，只调用选中的一个处理器，拒收不再向父目标转交。`DropArea.update` 替换处理器和 enabled，读取期间变化使旧提案失效。关闭 DropArea 不关闭所借区域，卸载自动清理，退休处理器不再接收 leave。

`hover: DropHover?` 提供当前接收格式、操作与局部位置，可以在 render 或 scene 读取来绘制反馈。目标变化和正常结束清除旧值并通知仍存活目标；禁用后的 leave 在正常 UI 收尾时执行。UI 使用 AppKit 的活动拖放更新重新查询几何；无活动会话时不为拖放建立 timer 或持续请求帧。

`scope.dragSource(area, DragSourceOptions(threshold = 4.0)) { start -> ... }` 为本挂载登记来源。窗口逻辑距离达到阈值后调用 prepare，返回 `Some(DragSourceData(content, effects, localData = None, onCompleted = ...))` 才接管原按下路径；None 保留普通点击并允许祖先继续尝试。localData 沿 Window 的真实来源关联供本进程接收者使用。仅处理非上下文菜单的左键单击，局部位置来自 Accepted 几何，原始及当前 PointerState 保留修饰键和窗口坐标。不要在每次移动时读取全文或文件。需要自定义预览时，在 prepare 中用 `start.renderPreview(bounds) { canvas -> ... }` 绘制一次，再传 `preview = Some(image)`。文本宿主用 `start.renderSelectionPreview(rectangles, area, draw)` 从当前排版绘制透明的可见选区。选区超出视口或预览尺寸时，被裁切的边缘会逐渐淡出。

DragSource.update 替换下一次准备的配置／函数；每份数据的 onCompleted 保留自己的来源，先清除 isDragging 再回到本根业务派发。默认只提供 Copy；需要 Move 时在准备中捕获原模型及修订，收到 Dropped(Move) 后核对原内容仍可删除。库不替业务删除数据。isDragging 包含尚未启动的准备状态，cancelPending 只撤销候选或未启动请求；关闭行为撤销完成回调，AppKit 活动会话的数据按系统生命周期保留。

接口及边界见[UI 数据拖放规范](../../../docs/specs/SCOOP-UI-DRAG-DROP-SPEC.md)，完整消费者见[双窗口拖放示例](examples/drop-target/README.md)。示例把文本／URL 拖出、复制／粘贴、键盘／语义 Press 和接收写入同一状态。逻辑测试见 [drop_routing.scoop](tests/drop_routing.scoop) 和 [drag_source.scoop](tests/drag_source.scoop)，Accepted 来源接入见 [drag-source 测试](tests-cones/drag-source/README.md)。三个范围的真实系统会话与目标平台验收继续按 S6 推进，分层测试不能替代实窗验收。

## 自绘与资源

自绘容器在 measure 中调用 `context.skipChild(index)` 可保留子项并跳过本轮测量。对随可用空间收起的面板使用 `context.skipChild(index, hidden = true)`，最后提交的布局也会将它移出输入和无障碍浏览。恢复后沿用同一子项、编辑模型与声明顺序。

`TextEditOptions.inputPurpose` 使用 Window 的 Normal／Digits／Decimal／Email／Url／Telephone／Password／Search 提示；它不校验文本，受保护宿主始终发布 Password。`softwareKeyboard` 默认 true，成功触摸定位只请求一次键盘；`host.requestSoftwareKeyboard()` 可显式请求并区分 Requested／Unavailable／Unsupported。外侧命中区可用 `host.requestFocus(FocusOrigin.Pointer, softwareKeyboard = true)`，连接尚未就绪时保留一次自动请求。Windows 的实际键盘遮挡沿原 Accepted 滚动路径显露 caret，浮动键盘选择最近可用侧；不猜测其他平台的遮挡。

`HoverOptions.longPress` 默认关闭；启用后触摸／笔长按打开同一 Binding，释放后保持，组外按下或原关闭路径收束。Tooltip／HoverCard 默认启用此入口。它复用 LongPress 的取消与子内容优先规则，短按仍由原控件处理。完整消费者见[触摸输入示例](../scoop.ui.component/examples/touch-input/README.md)。

窗口隐藏或遮挡会立即撤销 Hover 的延迟开关、Typeahead 的短期查询，以及文本编辑器的 caret 和边缘拖选预约；恢复后不会补发旧交互。caret 在下一次有效呈现后从可见阶段重新计时。文本拖放目标的边缘滚动只按显示状态取消，未聚焦的窗口仍可接收跨程序拖入。

Element.measure 返回 LayoutResult，包含满足 Constraints 的 LayoutMetrics、类型化数据与释放回调。每个直接子项放置前可重新测量，同约束相邻调用复用最后结果，然后放置零次或一次；未放置子项保留挂载与状态，本帧不绘制。Element.scene 使用 SceneContext 声明变换、clip 和 InputArea，在背景与前景的 draw 块之间调用 children。draw 只接收带 Canvas／size／time 的 PaintContext；绘图块的局部变换不会改变随后登记的命中几何，成功提交后才发布区域。

玻璃等需要与下层共同合成的组件可在 `context.withState { group -> ... }` 内调用 `group.saveBackdropLayer(opacity = 1.0, backdrop = None, bounds = None)`，然后绘制前景并调用 group.children。backdrop 可借用模糊或 SkSL 图像滤镜，在进入组时处理下层；前景继续保持清晰。省略滤镜时子项可自行调用 drawBackdrop 或 StylePainter.scene，整个组恢复时仍按 opacity 在原下层与完成结果之间插值。该能力读取当前层已有的背景，透明隔离的 saveLayer 祖先仍限定可见范围。opacity 不改变输入区域或焦点资格。

`cachedScene` 可复用没有入口滤镜的 saveBackdropLayer 命令，每次重放读取当前帧背景。借用入口滤镜的 scene 每帧执行；图像内容不能缓存为包含旧背景的瓦片。示例[Glass studies](../scoop.ui.component/examples/glass/README.md)组合了缓存场景、滚动下层和玻璃组透明度；完整合同见[graphics 规范](../../../docs/specs/SCOOP-GRAPHICS-EFFECTS-SPEC.md#21-与下层共同合成)。

有限且有可靠内容版本的绘图使用 `context.drawLayer(key, bounds, revision, samplingOutset = 1.0) { paint -> ... }`。PaintKey 由元素持有；回调使用独立局部坐标，结果以 SrcOver 合成。ScrollViewport.paintCache 默认 None，Tiles 按设备像素块复用实际图像；场景、输入和 children 每帧照常装配。版本必须覆盖 State、时间、动画与资源变化，普通 draw 仍直接执行。ParagraphHost 的正文已接入此协议。

已经由元素或绘图宿主持有完整不可变 Drawing 时，可用 `context.drawRetained { paint -> ... }` 返回记录，由框架在当前变换和 clip 下重放；返回 None 时结果为 false，调用方继续使用 draw。provider 只取得或生成记录，不直接绘制目标；Drawing 的关闭责任保留在其所有者。启用 cachedScene 后，稳定记录、不可变 Path 裁剪和版本未变化的动画读取可以复用局部场景；滚动平移继续使用当前帧的输入及语义几何。读取当前时间、任意 draw 与帧完成回调仍按帧执行。

块采用与局部原点对齐的设备像素网格；纯平移复用重叠块，改变内容版本、尺寸、缩放或后端时重建。离开范围、未放置或卸载时及时释放。记录内的 ImageFilter 和未声明可独立裁剪的原生命令按 Drawing.canRasterizeTiles 结果直接重放；可把滤镜放到 SceneContext.saveLayer 的完整内容合成阶段，使其输入仍可缓存。

`context.onFrameComplete { result -> ... }` 登记当前帧的一次性完成通知。Accepted 后可以使用已发布区域请求焦点，也可以写 State 或请求后续帧；Discarded 保留旧几何。通知执行前若节点卸载或根关闭则取消，不能把资源清理依赖在通知上；场景与绘图 context 的借用仍在同步回调结束时失效。

在 onMount 中使用 ComponentScope.resource 登记 Path、Image 或缓存，使用 createArea 和 animation 登记稳定的输入区域与 Surface Animatable。应用不为每个组件 use；作用域按子先父的顺序退休输入／动画、调用 onUnmount，再逆序关闭资源。可替换缓存应自行及时关闭旧值，不能每帧登记一个新资源。

自绘 Element 可用 `scope.focusTarget(area, FocusOptions(Some(handle)))` 登记可聚焦区域。FocusHandle 提供 hasFocus、isFocusActive、isAttached、isPending 和 requestFocus；它查询 Surface 的现有焦点状态。已经显露的目标立即聚焦，滚动内容中的目标先逐层显露，等待首次或恢复放置的目标在 Accepted 后兑现；新的焦点请求会取消旧请求。关闭或更换外部 handle 会解除登记，不能在 render／measure／scene／draw 中请求焦点。

`withScrollReveal` 的单轴边界只在自己负责的方向上收窄向外传播的目标范围，另一方向由外层视口继续显露。固定纵向正文与共享水平滚动组合时，FocusScope、Tab 和直接聚焦都能到达横向离屏控件；完成仍取决于实际 Accepted 可见区域。实窗覆盖见[正交视口测试](tests-cones/orthogonal-reveal/README.md)。

FocusOptions 的 order 默认 0，同值使用当前逻辑挂载顺序，tabStop=false 才退出 Tab。`scope.focusScope(FocusScopeOptions(loop = true))` 建立组内循环；普通 scope 在边界让父继续，窗口根循环。FocusScope.requestFocus 按 defaultFocus、首个 Tab 目标、fallback 选择。Tab 和 KeyNavigation 可以选择滚动内容内尚需显露的已放置目标；禁用、未放置或不能显露的目标被跳过，Tab 的异步显露失败会继续本次有限遍历。已聚焦目标仅被滚动裁剪时保持当前会话。

FocusTarget 和 FocusScope 先检查当前 Surface InputBoundary 的准入，域外请求立即失败，也不会作为等待首次放置的 pending 留到边界关闭后执行。已知窗口的 pending 和被拒绝的显式请求同样推进 Surface.focusRevision，新的请求会取消旧的自动聚焦或恢复意图。

`portal(openBinding, content) { ... }` 把一个子 View 放到当前窗口的层出口。原位置只返回约束下限的占位尺寸，内容在层约束下测量一次；它越过原祖先的 transform／clip，继续沿原挂载树路由输入并参与 Tab。相同 key 保留会话，逻辑重排不改变层的打开顺序，子 portal 位于父层之后。层先按逻辑所属模态域排列，因此背景 Tooltip 即使后来打开，也位于模态之下。

`portal(openBinding, content) { modal { initialFocus = Some(handle) } }` 启用同窗口模态。初始 false 不挂载内容或安装屏障；打开时保存原焦点并安装 InputBoundary，首次成功呈现后按 initialFocus、首个 Tab 目标、根代理聚焦。Tab 在当前域循环。关闭立即停止该层交互，退出呈现期间保留屏障，直到成功提交移除帧才释放并尝试恢复原焦点。新的显式聚焦意图优先，原目标不可用时选择当前域的回退目标；restoreFocus=false 可禁用恢复。普通／模态互相切换会重新挂载会话。

`OverlayDismiss(escape = true, outsidePress = OutsidePress.CloseAndConsume)` 配置一次只关闭最上层适用弹层，默认两项均不关闭。外部点击按逻辑子树判断，子菜单不因画在父面板外就被视作外部；面板需用普通 InputArea 声明内部空白区域。非模态还可用 CloseAndContinue 让原目标继续收到同一次按下，模态不能使用该策略。遮罩颜色、面板和侧边布局由内容组合，不自动修改背景滚动状态。

相对定位时，在触发元素的 `onMount` 中调用 `scope.layoutAnchor(handle)`，在其 `scene` 中调用 `context.anchor(handle, rect)`，再把同一 LayoutAnchor 交给 `OverlayPlacement.Anchored`。锚点用当前变换和 clip 取得窗口位置，不需要 InputArea。定位先给内容有界约束，再按实际尺寸 flip／shift；`context.overlayLayout` 可读取本帧最终 bounds、available、anchor 和 side 来绘制箭头。Viewport 形状提供窗口内的横纵对齐；AtPoint 使用窗口逻辑坐标和同一定位算法，适用于上下文菜单，无须创建占位锚点。

open Binding 是打开状态的唯一来源。Escape、外部按下和 OverlayHandle.requestClose 先调用 onCloseRequest；接受后写 false，setter 未采纳时继续打开。外部直接写 false 不经过 veto。transition 使用 PresenceOptions 的有限进入／退出动画；退出保留绘制子树并关闭输入，Absent 后卸载。可绘制窗口等待 Accepted 移除后调用一次 onClosed；隐藏、遮挡／暂停呈现或没有可绘制尺寸时，已经结束退出并卸载内容的层在逻辑更新中释放模态屏障并通知，不依赖未来帧。退出中重新打开保留同一子树、从当前进度反向，并等待新 Accepted 几何恢复输入。

锚点不可见时默认在成功帧后强制关闭，也可以选择 Hide 保留实例等待恢复，或 KeepVisible 使用有效坐标留在视口内；解绑或 owner 退休会结束从属层。强制关闭不经过 veto；AnchorUnavailable 尝试写 Binding=false，即使未采纳也结束当前呈现，直到绑定实际 false→true 才重开。OverlayHandle 可查询 isOpen／lastCloseReason。

`scope.presence` 管理呈现阶段与 0–1 进度，使用已有 Surface 时间轴；`scope.hover` 借用触发区域和逻辑后代的弹层区域，以一次性 deadline 和有限通过区域协调悬浮打开与关闭。只有打开或等待期间才观察当前窗口指针，离开窗口、失焦或卸载撤销等待。

`scope.activeItems` 按 NavigationSource 的稳定 key 更新活动项 Binding，可把 reveal 接到 VirtualListHandle.scrollToItem，输入框的真实焦点和 IME 连接保持原位。`scope.typeahead` 为非编辑列表提供短期 Unicode 缓冲与可替换匹配规则，数据替换／失焦／超时清空；编辑组合关闭其 keyboard 模式，直接使用编辑模型的已提交查询。

最外层用 `UiHost.use` 包住 Application.run，或使用 `runUiApplication(title, create)`。SurfaceContent 拥有 UI 根，原生窗口关闭、异常和显式关闭都释放挂载树。UiWindow.close 只关闭所附着的 UI／Surface 内容，原生 Window 的归属仍由调用者决定。绘制或逻辑回调内请求关闭时，先停止新工作，回调结束后再释放资源。

`UiHost.shortcutScope(bindings)` 返回宿主拥有的 Surface HostShortcutScope，可在窗口创建前登记应用绑定；窗口内的控件行为及 ShortcutScope 优先，模态会截断宿主回退。每个 UiHost 至多一个活动登记，关闭单个 UiWindow 不会取消共享绑定，关闭 UiHost 立即停用当前登记。

无状态失效、显式帧请求或活动动画时，框架不遍历树、不投递空任务；Surface 停止请求原生帧。动画通过 Surface 同一时间轴采样，直接参与本帧测量与绘制，不逐帧重跑未失效的 render。

`ScrollState` 保存最近 Accepted 的 offset、viewport、content 和 maximum，hasSnapshot 区分首个成功帧前的零值。scrollTo／scrollBy／reveal 立即登记请求，画面快照等成功呈现后更新；scrollBy 返回按最近范围收敛的请求位移，供嵌套 wheel 计算残量，连续请求在尚未呈现的目标上累积。自绘容器在 onMount 登记 `scope.scrollViewport(state)`，在 measure 调用其 `layout(viewport, content)` 取得本帧快照，在自己的 scene 调用 `present(context, layout)`。被丢弃帧不覆盖旧结果，成功帧也不会吞掉期间发出的新请求。一个 State 同时只能绑定一个视口，关闭立即解绑，业务 State 保留最后位置。

定位方法的 origin 默认为 `ScrollOrigin.Programmatic`，输入行为使用 User。`scope.resource { scroll.observeIntent { event -> ... } }` 观察带 requestRevision 的 User／Programmatic／LayoutCorrection：用户在边界滚动仍有意图通知，自动保持阅读位置只在 Accepted 后通知修正。订阅可独立关闭，回调内新请求优先；不用全局事件总线。

自绘容器可在 onMount 调用 `scope.scrollPan(area, viewport, axes = ScrollAxes.Vertical)`，为同一挂载的 InputArea 和 ScrollViewport 接入直接触摸／笔尖滚动。`TouchScrollOptions(enabled = true, threshold = 8.0, lockAxis = true)` 控制开关、局部逻辑距离阈值和方向锁定；阈值必须有限且非负，关闭锁轴后使用所有启用轴。短距离 tap 保持点击，首个过阈值的 Moved 才接管，首次滚动计入完整距离。`ScrollChain.Chain` 让父容器消费边界残量，Contain 停止交接；ScrollChain 与上述类型均从 `scoop.ui` 导入。子级普通 Drag 仍保持独占。

`TouchScrollOptions(claimAtBoundary = false)` 让首个过阈值的移动在当前方向无可滚余量时放弃候选，允许祖先拖动接管；默认 true 保持边界处认领。让出后本次序列不会重新开始本层滚动，已开始滚动仍按 Chain／Contain 处理残量。Drawer 正文使用此选项组合自身拖动，不需要伪造滚动请求或改变鼠标 hover。

`ScrollPan.update(axes, chain, options)` 同步配置和视口换绑，`isPanning` 查询当前是否已经接管或参与嵌套滚动；cancel／close 结束本行为及其释放运动，close 不关闭借用的区域或视口。第二触点、新的外部定位、被阻止的移动／结束、禁用、换绑和卸载会终止旧候选，已经滚动的合法位置保留。滚动自己的 User 通知不取消自己，LayoutCorrection 继续保持阅读位置；回调内新的定位优先。正常释放按 viewport.physics.inertia 决定是否沿 Surface 时间轴继续运动，释放后不再持有 contact。原生 wheel／触控板 momentum 保持原行为。嵌套、变换、归属与收尾的窗口验证见 [scroll-pan](tests-cones/scroll-pan/README.md)。

呈现滚动内容时使用 `viewport.present(context, layout, Some { content -> content.children() })`。内容回调自动获得统一的视口 clip 和负 presentationOffset 平移，也登记实际滚动路径；滚动条或固定装饰在回调外绘制。省略回调只发布布局。焦点显露按同一成功帧的几何从内向外进行，每次只调整一层并等待提交；Portal 在层出口建立自己的场景路径。更新的焦点或已调整视口上的滚动请求会取消旧显露，隐藏时等待正常恢复。

`state.animateTo(offset, spec)` 使用视口所属 Surface 的时间轴，要求已绑定，可在首布局前排队；`cancelAnimation()` 在最后发布的位置停止。直接定位和 reveal 同样停止旧动画。实际 ScrollArea 和滚动条属于独立控件库，自绘容器可通过这组公开接口实现自己的布局，不需观察 offset 来重建内容树。滚动纯状态测试在本 Cone，成功／丢弃帧、动画、绑定替换和停帧在 `tests-cones/scroll` 验证。

`state.hasPositionAnimation` 仅表示显式 animateTo 正在等待首布局或播放，`state.isAnimating` 还包含惯性与回弹。自定义可变内容容器可用前者维护主动定位的优先级，避免因回弹或续滑关闭自动阅读锚点。两项都是可观察查询。

`viewport.physics = ScrollPhysicsOptions(...)` 配置边界效果，相关类型从 `scoop.ui` 导入：

```scoop
viewport.physics = ScrollPhysicsOptions(
    boundary = ScrollBoundary.Elastic,
    resistance = 0.55,
    maxOverscroll = 64.0,
    shortContent = false,
    stiffness = 200.0,
    dampingRatio = 1.0,
    inertia = ScrollInertiaOptions(
        enabled = true,
        deceleration = 2400.0,
        minVelocity = 50.0,
        maxVelocity = 8000.0
    )
)
```

默认 `ScrollBoundary.Platform` 在 Darwin 使用弹性边界，在 Windows／Linux 使用硬边界；显式 Hard 关闭回弹，Elastic 可用于任一平台。它是 UI 的平台默认策略，不代表额外探测了系统回弹设置。resistance 为有限的 (0,1] 系数，maxOverscroll、stiffness 和 dampingRatio 为有限正值，maxOverscroll 使用局部逻辑单位；短内容默认不回弹。直接 ScrollPan 与带原生连续相位的像素滚动共用这些选项，离散滚轮不附加边界动画。

自绘容器的 Wheel 默认处理应调用 `viewport.consumeScroll(context, lineStep, axes, chain, phase, momentumPhase)`，末两项取自 InputPointerEvent.Wheel。Surface 先完成整条普通残量链，UI 才吸收最终余量；同次输入只有一个视口保持拉伸，反向输入先收回已有拉伸。传统滚轮与 OS momentum 原样消费，不重复添加模拟惯性。`ScrollLayout.snapshot` 始终保存合法范围；`overscroll` 是内容呈现位移，`presentationOffset = snapshot.offset - overscroll`，present 的绘制、命中、caret、anchor 与语义几何共同使用它。虚拟索引、阅读锚点和滚动条范围继续使用 snapshot。

`ScrollInertiaOptions` 配置 Touch／Pen 释放后的减速，与边界种类独立：Hard 保留惯性，`inertia = ScrollInertiaOptions(enabled = false)` 单独关闭惯性。deceleration 使用窗口逻辑单位每秒平方，两个速度使用窗口逻辑单位每秒；数值须有限，减速度和最大速度为正，最小速度在零与最大速度之间，最大停止时间和距离须可表示。滚动使用最近 100 ms 的真实接触样本估计速度，停住再松手不会沿用旧速度。

一次释放沿实际参与的嵌套路径共用一段轨迹，最内层视口决定参数。关闭惯性或要求减少动画的祖先会截断交接，Contain 保留原边界；不会把同一段速度分别放进父子视口。达到最终边界的轴单独停止，Elastic 将余速交给释放 spring，另一轴仍可继续。新输入、显式定位、取消、配置／尺寸变化及失效挂载会停止旧运动。

`viewport.reduceMotion = true` 提供局部减少动画要求，与根的有效 reduceMotion 取逻辑或。生效时回弹归零，软件惯性停在最近 Accepted 的合法位置，活动平滑定位到达原目标，后续 animateTo 直接定位；主题 Reduced 也由内置控件转交。惯性与 spring 使用原 Surface 动画组，isAnimating 包含二者，结束／离屏／取消后停止帧需求；运动帧不重复发布用户滚动意图。TextEditOptions.scrollPhysics 配置相同物理行为，TextEditAppearance.reduceMotion 配置局部动画约束。

## 按需子项

`ItemSource` 提供 count、keyAt、indexOfKey 和 build；数据或索引改变时替换这个快照，key 必须是稳定且唯一的 Text／Number。框架只检查实际访问的映射，不预先构建全部 View。build 使用普通 render 依赖追踪；已有项只因滚动再次测量时不会重跑 build。删除已实现项在逻辑更新中完成，即使窗口隐藏也会释放输入和资源。

父布局可以创建不可变 `LayoutInput(plan)`，通过 `context.measureChild(index, constraints, input)` 或 `context.measureItem(index, constraints, input)` 提供给子树；后代在自己的测量回调中用 `context.input<Plan>()` 读取。使用同一输入对象可复用布局，变化时替换输入并正常使父布局失效。读取只允许发生在所属 measure 中；render、scene 或已结束的 context 不能读取。场景所需数据应保存在 LayoutResult 中，不能用共享可变字段传递最近一次试测的列宽或滚动计划。输入穿过透明 Component 和普通二参数测量；不同类型继承，同类型由最近输入覆盖。

输入依赖会沿子测量传播，透明包装及试测不能掩盖子树对输入的读取。没有直接或经子测量读取输入的内容可以在外层输入变化时继续复用，例如滚动裁剪改变时，约束未变的单元格文本无需重新测量。同一份计划在多次测量中应复用同一个 `LayoutInput`，只在计划改变时替换。

LazyElement 的生命周期及 scene 与 Element 相同，measure 接收 LazyMeasureContext。容器用 `measureItem(index, constraints)` 按需取得子项，再用 `placeItem(index, origin)` 放置；一个索引放置前可重新测量，最终选择集合在根或 portal 测量结束后统一收尾。框架在这两个步骤之间管理 build、挂载和 update，生命周期可以正常写 State，外层 measure 和子项 render 仍保持纯度。子项在 scene.children() 中按 source 索引顺序呈现。

`ItemRetention.Dispose` 让离开选择范围的项正常卸载；`KeepAlive(maxOffscreenItems)` 额外保留有限个最近使用的离屏实例，容量为零与 Dispose 相同。缓存项继续处理 Props／State 并持有资源，本帧不测量或呈现场景；再次进入复用同 key、同 shape 的实例，真实删除或 shape 改变仍正常退休。容量不包含本轮选择和活动交互固定的项。

`context.pinnedItems` 给出焦点、待聚焦请求、按钮／滚动路由、文本会话及模态输入边界所属的已实现项，容器也须测量、放置这些项，再以统一 clip 控制可见性；交互结束及待聚焦请求结束后触发必要布局以恢复淘汰。每个列表为同一滚动候选至多额外保留一项，不产生持续帧。实际 VirtualList 由独立控件库实现；协议、隐藏删除、重排、失败清理和挂载中关闭分别由 `tests-cones/lazy`、`tests-cones/errors` 覆盖。

LazyElement 可用 `scope.lazyFocus(viewport)` 登记按 key 聚焦，viewport 必须属于同一挂载。`requestFocus(key, ItemFocusEdge.First)` 或 Last 请求该项首／末个可用 Tab 目标；待实现项的索引会加入 pinnedItems，外层缓存条目也会因这个请求重新参与布局。容器读取 `pendingItem`，按自己的 extent 配合 ScrollAdjustment 初次定位；选择具体目标后该属性变为 None，后续显露交给框架。isPending 查询整个请求，cancelRequest 只取消等待。数据删除、新焦点／位置意图、换绑和关闭取消旧请求，不预建全量 FocusHandle。

若需条目内某一列，可使用 `requestFocus(key) { Some(cellHandle) }`。先让该行需要的列参与正常布局；回调在 Accepted 后以只读方式读取真实句柄，仅调用一次。返回 None、未挂载／禁用或其他条目的句柄会结束请求且保留原焦点，不能在回调中写 State 或请求另一次焦点。允许选择非 Tab 停靠点，后续显露沿同一个请求完成。

登记可另传 `LazyFocusOptions(navigation, layout, order)` 并整体更新 options。ItemNavigation.None 保留普通已挂载目标的行为；Sequential 按数据顺序访问行内 Tab 目标；`Roving(direction, loop)` 使条目集合占一个 Tab 停靠点，方向键与 Home／End 请求实际条目。layout 使用 Horizontal／Vertical。嵌套列表和行内 FocusScope 通过同一成功帧遍历续行，空／禁用项按需跳过；roving 的返回 key 来自真实焦点活动，实例卸载后仍可重新定位该 key。

`ScrollViewport.present` 的 contentOrigin 默认是零。超长内容可先在 Double 中减去附近原点，再用这个原点呈现；框架一次平移 contentOrigin − offset，使绘制和输入几何保留局部精度，完整滚动范围与显露坐标不变。

未选中的缓存子树关闭帧需求，逻辑更新照常执行。`scope.animation` 和视口动画通过同一 Surface AnimationGroup 管理；有限动画可离屏完成，无限动画不会周期唤醒窗口。恢复只重新启用子树的帧资格，保留动画自身的 isFrameEnabled 选择，也不会唤醒嵌套列表中仍未选中的缓存项。`scope.requestFrame()` 在该子树内同样不要求绘制。

## 公共文本适配

`scoop.ui.text` 用 `InlineView(key, view, size, alignment)` 连接 graphics.text 内容中的 InlineKey 与普通 UI 子项。size 为 None 时采用自然尺寸，可指定固定 Size；对齐默认采用子项的 alphabetic baseline，缺失时取底边，也可以选择 ideographic baseline 或显式 InlineAlignment。

描述阶段把 `inlineChildren(content, inlines)` 作为 Element 的 children，Element 在 onMount 中登记 `scope.resource { ParagraphHost() }`。measure 调用 `host.measure(context, constraints, fonts, content, settings, inlines)`，scene 调用 `host.scene(context)`。这组接口完成子项测量、段落布局、可见对象放置、文字绘制和子项绘制；图片同样使用普通 Element 包装。

ParagraphHost 只拥有 Paragraph／TextLayout，不拥有字体或子组件。它按同一内容对象、字体身份及 revision、段落设置和实际宽度／metrics 复用缓存。布局动画改变 metrics 时重排，纯子项换色可复用布局；新内容描述可以触发重建。`host.layout` 借出最近成功测量的结果，供 hitTest／caret／selection 查询，调用方不关闭它。缓存替换或宿主关闭后旧布局资源失效。

行内出现的 key 与 View 自己的 key 分别参与普通匹配。插字、RTL 顺序或换行不丢失子组件状态；截断项保留挂载，成功帧后退出命中和焦点，恢复后继续使用原实例。宿主不隐式裁剪，调用方可用SceneContext 的 clip 包住整段文字及子项。

浏览区域需要“键入即编辑”时，从 `scoop.ui.text` 导入 `scope.textInputStarter(area, enabled, onStart)`。它借用当前挂载的普通可聚焦 InputArea，在首个真正的非空原生 Commit／Preedit 时把空的 `TextEditorState` 交给 `onStart`；采用这个状态显示正常 Input／Textarea／TextEditHost，并返回 `Some(TextInputStartOptions(policy, multiline))`。返回 None 拒绝这次开始。不要从 KeyEvent 插入首字符，也不要把原显示文字写回这份待接管状态。

状态及其原生 revision 在挂载前持续接收批次。新 TextEditHost 按普通焦点入口取得焦点时，自动接管同一原生连接，系统拼音的组合、候选和选择继续有效；caret 使用新宿主的 Accepted 布局。`pendingState` 表示尚待接管的状态，`update(enabled, onStart)` 更新配置，业务取消或替换编辑时调用 `cancel()`。浏览区域消费了可能产生文本的快捷键时，也调用 `cancel()`：即使首字尚未触发 `onStart`，已打开连接中排队的文本也不会再开始编辑，后续输入使用重建的空连接；重复取消不重复重启。失焦、禁用、外部状态改写、目标关闭及卸载清理等待；关闭 starter 不关闭借用区域。完整本机消费者和验证见[原生直接输入测试](tests-cones/text-start/README.md)。

## 示例与定向测试

`SceneContext.children(order)` 可按完整子项索引排列呈现场景，例如 Absolute 的同层 zIndex；排列先检查完整性、重复和边界，再呈现已放置项。它与无参 children 共用一次呈现和借用规则，逻辑挂载、路由及 Tab 顺序保持不变。

LazyElement 也可用 `SceneContext.item(key)` 将最终布局的每个已放置条目分别呈现，例如正文和吸顶区采用不同的 `withState` 变换／clip，正文再用 `withScrollReveal` 扣除被遮挡的顶部。key 使用 ItemSource 的稳定身份，位置取当前选中布局的 placeItem 结果；调用不 build 或 measure。逐项模式与两个 children 重载互斥，同一条目不可重复，也不可遗漏已放置项。普通 Element、Position、未知和未放置 key 均被拒绝；试测结果不等于最终可呈现结果。条目原来的状态、输入、焦点和语义身份不变。使用 item 的容器每帧执行 scene，条目自己的绘图／场景缓存仍有效。组合与错误收尾见 [item-scenes 测试](tests-cones/item-scenes/README.md)及 [layout-results 测试](tests-cones/layout-results/tests/layout_result_items.scoop)。

`scope.keyNavigation(NavigationOptions(items, ...))` 将一组 FocusHandle 接入方向键与 Home／End。Horizontal／Vertical 按成员数组顺序，Grid 按 NavigationItem 的 row／column；横向映射复用 TextDirection。默认 roving 让组中仅一个有效成员进入 Tab，返回组时根据 Surface 的真实聚焦历史选择，鼠标和直接程序请求保持一致。配置可整体更新，重复成员、跨组句柄及重复网格位置报告错误。该助手只移动焦点，Enter／Space 和选择语义仍由控件处理；主题示例的主题／明暗按钮提供了实际接入。

[自绘 Counter](examples/custom/README.md) 只使用框架及下层公开接口，实现点击、Path 绘制、状态和宽度动画，不依赖控件库。

```sh
scoop test sysroot/src/scoop.ui --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone drawing --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone errors --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone focus --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone navigation --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone overlay --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
scoop test sysroot/src/scoop.ui --test-cone text --release --target aarch64-apple-darwin --sysroot /path/to/sysroot
```

普通测试验证状态／Binding、线程规则和约束，并以隐藏原生窗口验证多根组合；drawing Cone 从公开接口验证真实绘制、输入、动画、可选放置和回调关闭；errors Cone 验证构造、挂载、更新、布局和绘制失败下的清理。创建 `Application` 的测试方法使用 `@Test(useProcess = true)`，每个窗口场景独占一个子进程及其主线程。普通状态和布局测试共享套件进程。开发时先按仓库 scripts 说明准备目标 sysroot，并显式使用同一套 scoop／scoopc。

OverlayPlacementTest 检查有界定位、flip／shift 和参数错误；overlay Cone 检查真实像素与命中、嵌套层逻辑路由、Tab 与打开次序、resize、Hide／KeepVisible、Discarded、句柄替换、锚点重绑及停止渲染。自引用、依赖环、跨根和重复句柄同时覆盖正常错误处理与部分挂载清理。

UiTextCacheTest 使用真实字体／段落验证缓存替换与失败恢复；text Cone 通过框架公开 API 验证富文本、固定尺寸图片、自然尺寸交互子项、动画重排、截断／恢复、RTL 和内部 key 更换。固定字体由 [text-fonts 测试数据 Cone](../scoop.graphics.text/tests/data/FONTS.md) 提供，不加入生产默认字体。

自定义可变尺寸滚动容器可在布局中提供 `ScrollAdjustment(scroll.requestRevision, offset)`，交给 `ScrollViewport.layout`。调整只在定位意图仍相同时应用，成功帧才更新 ScrollState；新请求和显式平滑定位优先。按 key 主动定位先用 `beginLayoutRequest()` 登记请求，通知返回后检查返回的 revision 仍为最新，再保存待布局解析的目标；数据变化后的自动修正沿用已有 revision。`ScrollSnapshot.revealedOffset` 纯计算指定矩形的显露位置，可复用同一套对齐规则。

自动 adjustment.offset 以最近 Accepted 位置对应的阅读锚点计算。惯性采样不推进 requestRevision；尺寸不变时，视口将本帧尚未发布的续滑位移加到修正后的基点，避免锚点阻止正常运动。正文、视口或留白尺寸变化时先保持阅读位置或收敛范围，不再附加旧运动增量，发布后停止惯性。最后一段惯性仍等待 Accepted，丢弃帧不提前替换阅读位置。只有实际布局修正发出 LayoutCorrection，纯续滑或重绘不会重复报告修正。

`ScrollViewport.layout(viewport, content, adjustment=None, padding=ScrollPadding())` 接收不含留白的正文尺寸。ScrollPadding 的 left／top／right／bottom 同时扩展范围并排除显露边缘，供 Overlay 滚动条使用；snapshot.content 含留白，bodySize 不含留白，visibleSize 用于显露和翻页。`reveal` 的 Rect 仍是正文坐标，present 自动施加留白和平移，调用方不另加视觉 offset。无新定位请求时，左／上留白变化在 Accepted 后以 LayoutCorrection 保持正文位置；显式位置意图优先。TextEditHost.measure 的 scrollPadding 回调在一次排版后接收 viewport 与原始正文尺寸，默认返回零，可用于组合控件的遮挡计算。

输入限制使用 `scoop.ui.text.textEditPolicy { … }`，通过 TextEditOptions.policy 或 Input／Textarea builder 的 policy 传入。在单行模式中，输入及 `paste`、`transform` 各自输出的硬换行都会转成空格。CRLF 产生一个空格。`acceptsInsertedText { text -> … }` 逐段检查变换后的连续新增文字，任一段返回 false 即拒绝整次编辑。随后按 grapheme 限长。未提交的 preedit 原样保留。

`paste` 和 `transform` 可以接受、拒绝或返回基于 UTF-8 区间的替换。`onEdited` 只接收最终模型；普通 replace／replaceAll 不隐式读取宿主策略，显式程序过滤使用 `applyEdit(range, text, policy)`。

TextEditHost 默认接收纯文本／URL 的 Copy 和完整 Move；`TextEditOptions(acceptDrops = false)` 单独关闭接收。`drag = TextDragOptions(enabled = false)` 单独关闭选区拖出；该选项也配置阈值、Copy／Move、copyPolicy、preview 和 onCompleted。默认导出遵守复制及 protectedText／遮罩限制，只读和 SelectableTextHost 仅导出 Copy。选区内按下延迟定位，阈值后才准备数据；普通拖选、多击和键盘路径继续可用。

`TextEditOptions.touch` 与 `SelectableTextOptions.touch` 接收 `scoop.ui.text.TextTouchOptions`，默认允许直接触摸／笔尖短按定位、连续二／三击选择和 500 ms 长按选词。`threshold` 使用窗口逻辑距离，默认 8；`longPressDelay = None` 只关闭长按，`enabled = false` 关闭文本触摸选择。长按进入同一个原生文本菜单，保留现有选区方向及复制／保护策略；菜单 mode=Disabled 时仍可选词。行内链接短按激活动作，长按选词，滚动接管后两者都不会补触发。

`multiTap = true` 让连续第二次短按选词、第三次及以上选逻辑行，范围与显示投影复用鼠标选择。`multiTapInterval = None` 跟随系统双击间隔，未知时使用 500 ms；显式值必须非负，`multiTap = false` 保留每次短按定位和独立长按。相同来源的成功短按才累计，间距不能超过 threshold；外部选区修改、失败输入、域外触摸、长按、滚动、配置变化及失焦会打断序列，触摸选择自身的正常发布保留计数。两个宿主共享识别和一次性 deadline；卸载后不保留候选或定时任务。

`selectionHandles = TextSelectionHandleOptions()` 在触摸选择后显示 caret 或两个选区端点。`enabled = false` 单独关闭把手；`radius = 6.0` 和 `hitRadius = 18.0` 分别控制绘制与命中，须有限、为正且命中半径不小于绘制半径。`color = None` 沿编辑器 caretColor 或只读宿主的不透明 selectionColor。把手与当前文本共享裁剪，放大命中不会穿过视口；按下再松开仍参与短按／多击，移动达到 touch.threshold 才接管接触。

拖动保留另一个端点，允许交叉和反向；从折叠选区开始则始终移动 caret。靠近视口边缘时沿现有滚动路径移动，等待新 Accepted 布局再计算落点，只读文本也可使用父视口。输入取消、外部定位、模型或选区修改、禁用和卸载会结束操作；鼠标、键盘及失焦撤下触摸把手。键盘和 accessibility 仍通过同一宿主读写选区，不需要模拟拖动。真实窗口覆盖见[文本编辑测试](tests-cones/editing/README.md)。

`TextEditOptions.touchScroll` 独立接收 `scoop.ui.TouchScrollOptions`，默认让多行视口沿两个轴、单行视口沿横轴接收直接拖动，并向父视口交接边界残量；SelectableTextHost 借用外层滚动容器。关闭触摸选择不关闭滚动，也不影响键盘和 accessibility 的文本菜单入口。手指停留不轮询或持续绘制，触摸开始时不为旧 caret 改变视口。释放惯性使用 scrollPhysics.inertia，正文、caret 和命中继续跟随同一 Accepted 变换，选区与编辑历史保持原值。

临时落点 caret 与边缘滚动使用当前模型／修订／投影的 Accepted 几何，拖动反馈不改变原选区或 IME。DragDrop 复用 Paste 和通用策略；Copy 可清洗或裁剪，Move 有损则拒绝。同文档 Move 一次编辑、一个 undo，落在原选区内不改变历史；其他目标接受 Move 后，来源重新确认正文修订并删除一次。onCompleted 的 TextDragResult.SourceRetained 明确表示目标已接收但源未删除。真实进程内 localData 关联文档，不能用相同文本或 local 标记猜测。示例见 [drop-target](examples/drop-target/README.md)，平台与协议范围见[文本拖放合同](../../../docs/specs/SCOOP-UI-DRAG-DROP-SPEC.md#5-文本选区拖出与移动)。

`TextEditHost` 的显示投影与编辑正文分离：`textMask()` 和 `textProjection { … }` 保留同一 IME／历史，并通过 `TextDisplay` 映射命中和几何。只读 `SelectableTextHost` 复用 StyledText／ParagraphHost，提供方向选区、行内替代文字复制及稳定 key 的范围动作。

`TextEditAppearance` 和 `SelectableTextOptions` 的 `selectionTextColor`／`inactiveSelectionTextColor` 可覆盖活动／非活动选区的文字颜色，默认 `None` 保留原文字。覆盖使用同一排版和选区矩形，保留字形覆盖率、行内布局和 accessibility 几何；范围或颜色变化会更新绘制缓存，取消覆盖后恢复原样式。窗口失焦只切换到非活动外观，保留逻辑焦点、选择和编辑历史；只读正文内的行内动作同样遵守窗口活动状态。

密码等受保护用途在 `TextEditOptions(protectedText = true)` 中明确声明；显示明文时继续保留这个标记。`TextCopyPolicy.Default` 在受保护用途或内置遮罩时禁止 Copy／Cut，Allow 明确允许复制原文，Deny 始终禁止；Paste、选择、删除和撤销仍按通常的编辑策略执行。更换 projection 或 protectedText 不更换模型／IME 连接，菜单立即更新可用性，迟到动作读取当前策略。该标记独立于视觉效果；完整 accessibility 文本、拖放和系统文本服务的接入仍按[统一计划](../../../docs/ui/interaction-polish/PLAN.md)推进。

需要菜单“删除”行为时使用 `host.execute(TextEditCommand.DeleteSelection)`：只删除非空选区，不影响剪贴板，遵守当前只读／禁用、焦点、编辑策略与撤销。空选区不调用策略、不结束组合；`Delete(TextDeletion.Forward)` 仍是键盘向前删除行为。宿主按当前状态自动发布对应菜单可用性；只读选择宿主不提供删除命令。

`TextEditOptions.contextMenu` 默认使用 `TextContextMenuMode.PreferSystem`；可设 StandardNative 或 Disabled。`textContextMenu { selection = TextContextMenuSelection.Preserve }` 保留选区外右击时的选择，Platform 则遵循当前平台惯例；选区内点击始终保留方向选择。右键、AppKit Control+左键和 ContextMenu／Shift+F10 使用同一菜单入口，`host.showContextMenu()` 可从有效 caret／选区锚点发起请求。它依赖 Accepted 文本几何，未聚焦、禁用或已有菜单时返回 false；已关闭宿主仍报告状态错误。

菜单动作绑定原宿主与模型，经同一编辑策略、剪贴板和撤销路径执行；失焦、换模型、禁用或关闭使旧请求失效。优先系统模式仅复用已有编辑能力支持的模板项目，不能据此认为拼写、翻译等系统服务已接通。标签可以通过 `scoop.window.TextContextMenuLabels` 覆盖；完整边界见[文本菜单规范](../../../docs/specs/SCOOP-UI-NATIVE-MENUS-SPEC.md#6-文本框内建上下文菜单)。

`SelectableTextOptions.contextMenu` 使用相同配置和默认值；`SelectableTextHost.showContextMenu()` 在匹配正文的 Accepted 段落中，以选区或插入位置打开 Copy／SelectAll 菜单。右键、平台辅助点击和菜单键也使用这一入口，选区内点击保留方向；复制包括行内对象的 alternateText。`copy=false` 禁用复制，disabled 不打开菜单；正文或替代文字变化取消旧目标，字体／颜色变化保留会话。它继续只有只读段落和选区，公共 Press 会让 Control+左键等平台辅助按下进入正常菜单路由。

窗口错误通过 `UiHost(onRootError = { id, error -> ... })` 接收：失败根完成输入与资源清理后报告一次，处理器正常返回可继续运行其他根，默认处理器重新抛出。`attach` 成功返回 `Some(UiWindow)`，已处理的初次挂载失败返回 `None`。宿主事件、共享渲染器、消息投递和错误处理器自身的失败仍关闭整个宿主。`scope.createDeadline` 使用原生一次性 deadline，随作用域退休关闭，并在所属根的错误边界内交付回调。

同一父级与 key 的 Portal 可更新 NonModal／FocusContained／Modal，不重新挂载内容。约束更新保留原始恢复焦点，新增聚焦等待 Accepted；关闭中的约束保留到 Accepted 移除或上述不可绘制时的逻辑收尾。模式变化本身不产生关闭回调。

## Linux GNU

支持 Wayland 与 X11，共用公共实现、Skia Ganesh GLES 和 Fontconfig／FreeType。使用已准备的 GNU sysroot，运行 `scoop test sysroot/src/scoop.ui --release --sysroot ~/.scoop`；图形应用通过 `SCOOP_WINDOW_BACKEND=wayland` 或 `x11` 选择显示协议。文本编辑与快捷键使用 Ctrl 作为 Primary；Home／End 移至行边界，Ctrl+Home／End 移至文档边界，Textarea 使用 Ctrl+Enter 提交。依赖、测试范围及实际限制见 [Linux GUI 记录](../../../docs/linux-gui/PROGRESS.md)。

UiHost 每次实际绘制先清空窗口内容，移动或移除元素不会保留旧像素。独立 `tests-cones/frames` Cone 用真实窗口的连续帧读回验证这一行为，可在 macOS 或 Linux 上运行；Linux 验收覆盖 X11、Wayland 和 Wayland 2 倍缩放。

固定表头与虚拟正文可以共用父 Element 的 ScrollViewport。正文的 `scope.lazyFocus(viewport)` 和 `semantics.updateCollection(source, items, viewport)` 接受当前挂载或活动祖先拥有的视口，拒绝兄弟／其他根的视口；父布局通过 LayoutInput 传入本次滚动计划，并在 viewport.present 的内容路径中呈现正文。焦点、集合显露与用户滚动共享原请求版本和取消规则。

`PaintContext.tryDrawSharedImage` 让同一宿主的兼容窗口按外观值共享图片。键描述不可变的绘制输入，回调使用控件的局部坐标。命中时直接绘图，返回 false 时由调用者直接绘制。可选 `canCreate` 只在缺少兼容图片时检查本次是否值得建图。[图集与控件外观](../../../docs/graphics/atlas/DESIGN.md#5-全程序共用哪些控件像素)
