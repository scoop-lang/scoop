# Gallery 合并后的每帧托管分配

在合并 PR #298 的 `main`（`64fcece73`）上重新测量。三项通用 UI 原型合用，固定重绘每帧少分配 **254.7 kB**，悬停和滚动各少约 **0.25 MB**。滑块拖动还有一项独立的示例问题。把滑块页面放进自己的组件后，每帧分配从 **6.989 MB 降到 3.025 MB**。两组实验分别使用各自的对照。[上轮 Gallery 结果](GALLERY-HIT-REUSE-2026-12-01.md)

## 通用 UI 库

Apple M4 Pro、macOS 27.2.1、arm64 release，同一窗口和屏幕缩放。基线重新链接 Gallery，复用上轮 `9a41d9a1b` 准备的 macOS 库，已核对该版本到合并提交之间的差异。原型重建受影响的 UI、style、主题和组件库。固定重绘等待 120 个实际呈现帧。悬停和往返滚动各发送 240 次目录输入并等到动画收束。每组都在预热后开始，用六对独立进程交替运行基线和原型。分配量取 runtime 累计字节差，进程 CPU 为用户态与内核态时间之和。每轮先除以实际呈现帧数。中位数分别按版本计算，配对百分比先在每对内计算再取中位数。MB 和 kB 均为十进制。[交互和重绘测量程序](profile_hover.py)

| 场景 | 分配 MB/帧，基线 → 原型 | 配对分配变化 | CPU ms/帧，基线 → 原型 | 配对 CPU 变化 | CPU 较低 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 固定重绘 | 1.405 → 1.150 | −18.10% | 4.593 → 4.354 | −5.20% | 6/6 |
| 目录悬停 | 1.492 → 1.236 | −17.17% | 3.835 → 3.757 | −2.57% | 5/6 |
| 目录往返滚动 | 1.476 → 1.225 | −17.04% | 3.839 → 3.764 | −2.12% | 5/6 |

三个场景的分配都是 6/6 轮减少。每个呈现帧都完成 2 个 Metal command buffer、4 个 render pass、9,176,320 个渲染目标像素，静止观察期均为 0 帧。固定重绘的 minor GC 中位数从 188.5 增至 213，累计 GC 时间从 65.6 增至 66.5 ms。悬停和滚动的 full GC 中位数均从 4 次降至 3 次。整帧 CPU 的变化包括这些成本。

另用逐笔计数 runtime 按分配类型和代码地址归因。三种场景、两个版本的归因字节总量都与同轮 runtime 增量相等。每个实际帧的对象数，固定重绘从 **22,092 降至 16,374**，悬停从 **22,835 降至 17,047**，滚动从 **22,600 降至 16,996**。

| 单独试验，每版两轮固定重绘 | 净省字节/帧 | 调用点证据 |
| --- | ---: | --- |
| 主题背景、前景和焦点环直接画装饰 | 101,426 | 这些调用原先给 `StylePainter.paint` 传空内容。每帧 195 个、每个 368 B 的闭包降为 0，`Canvas.withState` 创建的借用 Canvas 每帧减少 390 个 |
| `FrameReads` 首次读某类依赖时才建列表，共享空快照 | 94,991 | 过去每次布局或场景回调都预建五个列表。每帧仅构造器就创建 1,315 个空列表、分配 42,080 B，另外还会分配后备数组和完成时的快照 |
| 滤镜缓存先判同一数组，再按索引比较各项 | 56,962 | `sameEffects` 与 `sameShadows` 各调用 301 次/帧。原先为这两个循环创建的 602 个 `LongRange` 和 602 个迭代器，每帧合计 57,792 B |

三个单项分别与原始基线对照。组合原型复用了原有的背景、边框和依赖失效逻辑。值相同但实例不同的滤镜数组仍逐项比较。[主题绘制](../../sysroot/src/scoop.ui.style/src/theme/painter.scoop) · [装饰绘制](../../sysroot/src/scoop.ui.style/src/painter.scoop) · [帧依赖](../../sysroot/src/scoop.ui/src/layout/dependencies.scoop) · [滤镜比较](../../sysroot/src/scoop.ui.style/src/cache/filters.scoop)

## 滑块拖动引发的目录重建

原始 Gallery 在根组件的 `render` 中调用 `sliderExamples`。音量标签读取 `data.single.value`，每次值改变都让包含 70 项目录的根组件重新构建。单独的对照仅把 Slider 分支包进一个子组件，在它的 `render` 里调用原函数，两个版本均链接基线 UI 库。[Gallery 页面选择](../../sysroot/src/scoop.ui.component/examples/shadcn/src/gallery_demo.scoop) · [数值读取位置](../../sysroot/src/scoop.ui.component/examples/shadcn/src/slider.scoop)

每轮在前台用同一轨迹拖动 9 秒，发送 540 次拖动，音量由 35% 变为 67%。分母是 Metal 报告有有效呈现时间的 drawable。三对普通 release 进程的中位数如下。

| 指标 | 根组件读取 | 滑块子组件读取 | 配对变化 |
| --- | ---: | ---: | ---: |
| 托管分配 MB/帧 | 6.989 | 3.025 | −56.72% |
| 进程 CPU ms/帧 | 10.854 | 7.663 | −27.86% |
| 进程 CPU，占一核百分比 | 71.60% | 50.73% | −27.74% |
| 实际呈现帧/秒 | 66.08 | 66.09 | +0.01% |

两次独立的逐笔分配记录显示，每帧样式覆盖构造和快照从 864 kB 降至 209 kB，哈希存储构造从 507 kB 降至 145 kB，其中以 `ViewKey` 为键的后备数组从 263 kB 降至 57 kB。`matchSiblings` 每次建立去重集合及旧键位置表，这条路径可单独考察无显式键的调用。[兄弟节点匹配](../../sysroot/src/scoop.ui/src/runtime/sibling_matches.scoop)

另各录一段相同拖动的 Instruments Time Profiler。裁掉首尾各 30 ms，只统计 Gallery 进程的 Running 样本，单位为 1 ms。总样本 6,320 → 4,379，栈中包含 `reconcile` 的样本 1,401 → 511（22.2% → 11.7%），包含 GC 标记 worker 或收集入口的样本 1,832 → 888（29.0% → 20.3%）。缩小更新范围后，`UiRoot.paint` 仍出现在 1,666 个样本中，文字布局创建出现在 457 个样本中。各调用栈类别可交叠。

## 下一批候选

- **场景绘制的闭包捕获。** 通用原型中，`StylePainter.scene` 的三个闭包仍合计 110,240 B/固定帧，每个都捕获含路径、边框和滤镜的 `DecorationDrawing`。另一次只把该私有 `struct` 改为 `class`，相对基线净省 52,062 B/帧（3.71%）。这项独立实验与装饰专用路径都影响 `paint`，两者叠加的收益待单独验证。[绘制路径](../../sysroot/src/scoop.ui.style/src/painter.scoop)
- **四边颜色判断。** `BorderEdges.uniformColor` 每次先创建含四条边的数组，每个固定帧 198 次、36,432 B。直接访问四条边可以避免这份数组。语义文字子节点比较和呈现子节点的索引循环分别还分配 20,736 B 和 17,376 B 的范围及迭代器。[边框颜色](../../sysroot/src/scoop.ui.style/src/borders.scoop) · [语义文字比较](../../sysroot/src/scoop.ui/src/accessibility/text_children.scoop) · [呈现子节点](../../sysroot/src/scoop.ui/src/layout/present.scoop)
- **按用途设置列表容量。** 固定重绘的 `ArrayList.grow` 在基线和通用原型里都约 24.3 kB/帧、206 次。最大的两类是 `AnimationRead`（102 次、8,976 B）和 `PaintKey`（75 次、6,600 B）。滑块原始场景是 150.7 kB/帧，缩小更新范围后为 108.1 kB/帧。预留容量时应把初始后备数组一起计入，优先关注创建后确实写入的列表。[列表增长策略](../../sysroot/src/scoop.core/src/array_list.scoop) · [上轮容量对照](GALLERY-ALLOCATION-TYPES-2026-12-01.md)

## 验证与复测

本机 release 的 UI 177 项、style 34 项，以及场景缓存、字体、挂载字体、布局和输入复用的 5 项独立 Cone 测试共 **216 项通过**。新增像素测试涵盖阴影、多色边框、玻璃、已有变换与裁剪，并在绘制后继续用同一画布画图。静态 Gallery 截图逐字节相同，固定重绘和滚动首尾的 115 条无障碍节点记录（含 21 个激活点）逐项相同。滑块实验在 35% 和 67% 两个状态分别核对，两版截图以及 114 条无障碍节点记录也全部一致。[像素用例](../../sysroot/src/scoop.ui.style/tests/painting.scoop)

本次数据仅覆盖上述 macOS 窗口和交互。通用原型提交为 `663c401a7`。本机仓库外同级的 `scoop-work/gallery-frame-allocations-20261201-Cogjt5/` 保留了 `summary.json`、逐轮结果、分配站点、Instruments 录制和独立的 `slider-page.patch`。目录场景可用 `profile_hover.py` 的 `redraw`、`hover`、`scroll` 工作负载复测，滑块的系统操作和呈现计数在该目录的 `slider.py` 和 `control.m` 中。
