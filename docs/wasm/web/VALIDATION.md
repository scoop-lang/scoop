# Wasm GC 与 C/C++ 互操作验收

[设计](DESIGN.md) · [计划](IMPLEMENTATION-PLAN.md) · [可行性实验](INVESTIGATION.md)

## B1　scoop.math

2026-12-18 在 Apple Silicon 上以本地构建的配套工具、目标系统库、Emscripten 7.0.5、Node 26.15.0、Chrome 159 和 wasm-tools 1.264.0 验证。基础库分支提交 `7b721cd`。使用临时 `SCOOP_HOME`，以 `scoop pm publish --registry local` 写入 std 0.1.0 与 math 0.1.4。离线消费使用 `[registry] default = "local"`，无源码覆盖。公共 registry 尚未发布。

- math 的 release 测试 40 项和 consumer 测试 2 项通过。源码包列有 `native/hypot.c`。完整测试程序有 50 个 C 导入。
- 独立应用用命令行参数个数计算 `hypot(3f, 4f)`。直接运行及复用相同 SLIB 的两种重链在 Node 和本机 Chrome 的 HTTP 子目录各运行两实例，均输出 `5.0` 并返回 5。应用 WAT 只导入 `scoop_math_hypot_float`。
- [混合构建用例](../../../tests/wasm/interop/fixture.toml)验证跨翻译单元引用、未用构造及去除 C 调用后的单模块输出。两种独立重链命令交付的应用分别由 Node 加载，均输出 41。[原生用例](../../../tests/fixtures/driver/native-implementation/fixture.toml)共用源码。两个目标上，依次修改私有头和 C 正文，应用输出依次为 41、42、43。
- 开发环境的复现命令见[工具说明](../../../scripts/README.md#wasm-gc-开发环境)。自动化浏览器跨引擎、公开发布与独立安装复验另行记录。

## B2　scoop.regex

在同一环境使用基础库分支 `4e1372e`，通过独立本地 registry 安装 std 0.1.0、math 与 regex 0.1.4。先检查再离线构建，随目标归档提供禁用 JIT、启用 Unicode 的 PCRE2-8。公共发布作业需要选择含 Wasm 目标及配套脚本的 Scoop 版本，尚未执行远端发布。

- Wasm 和原生各通过 19 项库测试。consumer 分别通过 2 项和含多线程用例在内的 3 项。长度和增长边界分别用 emcc 与 Apple Clang 严格编译并运行。
- math 与 regex 组合应用和两个独立重链结果都在 Node、Chrome 中各运行两个实例。hypot 得到 5.0，含 NUL 的输入中命中「中」的标量区间 [2,3)，可选捕获未参与。扩容后的替换长 306 字节，错误模式的标量偏移为 2。
- [记录 ABI](../../../tests/wasm/records/fixture.toml) 验证按值副本、嵌套记录、单字段浮点、窄整数、布尔、嵌套借用、内存增长后取址及异常清理。[归档更新](../../../tests/wasm/archives/fixture.toml) 检查对象、静态库和 Web 应用文件。替换同一路径下的静态库后，应用输出由 41 变为 42。

## B3　C++ 与函数指针

- [跨 Cone 专测](../../../tests/wasm/pointers/fixture.toml) 先构建纯 Scoop 程序，随后用同一提供者构建并运行混合程序，检查 Web 入口与两个 Wasm 模块。多字段记录的静态入口、C 返回的入口及记录字段的函数指针均能往返。只接收 C 槽的程序同样通过。
- Node 和 Chrome 各开两个混合实例。每次构造计数保持 1，未选对象对缺失函数的引用未参与链接。C 槽、Scoop 槽与再次使用的 C 槽依次返回 −38、42、−38。C++ 在边界内捕获异常并返回 −7。原生 FFI 等回归共 17 组通过。
- 基础库分支 `d8bf508` 以 0.1.4 在本地 registry 暂存 platform、text.backend 与 charset。Wasm 定向测试覆盖单调读数、线程归属、完整大小写映射及组合字素标量边界。原生端在本地源码工作区运行，分别通过 140、7 和 36 项测试。

## B4　Skia 离屏图形

- 基础库 `a8309f4`、UI 库 `4b5b4f0`。由 graphics 单独携带 28 MiB 的 Wasm Skia 静态归档，graphics.text 和 graphics.svg 共用它。Wasm 图形、文字、SVG 测试分别通过 32、26、14 项，含原生布局命中和带函数指针的选区 visitor。Apple Silicon 相应测试分别通过 104、68、16 项。
- [离屏程序](https://github.com/scoop-lang/scoop-ui/tree/codex/wasmgc-web/examples/wasm-graphics)从本地 registry 离线消费 std、math、platform 和三个图形包。Node、Chrome HTTP 子目录各开两个实例。两帧中 `Scoop 是` 的末尾字节偏移为 9，选区有一个矩形，红色圆心的绿通道为 0，色块从黑变白。在额外的本地测试中，两帧间创建并关闭 4096 × 4096 的 RasterSurface，原布局及第二帧仍可正常读取。
- 此程序 GC 模块约 152 KiB，C++ 模块 5.3 MiB，两个 JS 文件合计约 72 KiB，原始字体约 43 KiB。仅将 Roboto 替换为 Variable 后，文字区统计由 80640 变为 48918，JS、两个 Wasm 及资源列表逐字节相同，无编译和链接子进程。[混合构建](../../../tests/wasm/interop/fixture.toml)覆盖两种重链命令与资源增删改。链接器单测覆盖重名、复制失败保留旧输出和恢复发布。

## B5.1　托管回调

- 两个目标重建系统库后通过 HIR 的 25 项协议测试、原生 MIR 适配器单测以及本机适用的 51 组回调相关 fixture。Wasm 专测 5 组、23 个进程通过。
- [托管回调](../../../tests/wasm/callbacks/fixture.toml)在纯程序中反复建立并释放 100 次 Unit 回调。混合程序在 Node 和 Chrome 各开两实例，均得到 41、−1 和 done。覆盖同一入口的独立闭包、注册快照、重入和退出后的 Context、OneShot 观察者、活动中释放、首次失败与应用主动返回 −1、非首位 context 及 C 记录的正常与全零结果。

## B5.2　窗口、Canvas 与事件循环

2026-12-18 在 Apple Silicon 上使用 Emscripten 7.0.5、Node 26.15.0 和 Playwright 1.66.1。[准备脚本](../../../tests/web/prepare.py)用发行脚本的选源和归档逻辑向临时本机 registry 发布 std 0.1.0 及 14 个 0.1.4 库。示例从工作区外按版本离线构建，未启用源码覆盖。[浏览器测试](../../../tests/web/browser.mjs)在回环 HTTP 子目录提供应用、模块和字体。

| 浏览器 | 窗口生命周期 | 自绘计数器 | 标准组件与编辑器 |
| --- | --- | --- | --- |
| Chrome 159.0.8154.108 | 通过 | DPR 1、2，运行中切换到 1.5 | 通过，另测 Chromium 输入法协议 |
| Firefox 162.0.1 | 通过 | DPR 1、2 | 通过，组合事件模拟 |
| WebKit 27.2 | 通过 | DPR 1、2 | 通过，组合事件模拟 |

- [生命周期用例](../../../tests/web/lifecycle/src/main.scoop)检查主入口、连接、代理投递、定时器及两次绘制的次序和次数。缺少画布时启动失败。分别从绘制和按键中抛出语言异常，验证只报告一次。宿主写入失败拒绝 `done`，显式退出返回 23。重入关闭、重复关闭和正常退出都不再产生后续帧。
- `scoop.ui/examples/custom` 的图形由 Scoop、Skia 和 Surface 绘制。浏览器从 Canvas 2D 读取计数条像素，确认鼠标、快捷键、连续改宽、隐藏恢复、非整数 CSS 尺寸和再次点击后的计数。动画结束后连续八个浏览器帧无提交。两实例互不影响，移除后重新挂载从初始状态开始。
- 真实组件树在 Chrome 上曾耗尽调用栈。Wasm 以原生后端也使用的 LIR 活跃性计算结果合并类型相同、活跃区间不重叠的局部槽。计数器和编辑器已在浏览器默认栈限制下运行。

## B6　组件、文本和交付

- `scoop.ui.component/examples/state` 通过鼠标、语义动作和键盘新增、反序和删除项目。计数值始终跟随原项目。编辑器的 Tab 依次落到画布、输入框和复选框，空格改变选中状态。验证了按钮、勾选、可访问名称和保存后的文本。故意让 Roboto 请求返回 404 后，原画布可重新挂载。
- `examples/wasm-editor` 覆盖拖动选区、普通键入、组合提交与取消、重复通知、失焦和保存。Chromium 用 CDP 输入 `shi` 并提交“是”。另两种引擎使用合成组合事件。用事件携带的 DataTransfer 检查 emoji、组合字符和希伯来文字的选区、复制与剪切。模拟菜单粘贴被拒和关闭后才返回，分别收到一次 `scoopclipboarderror` 和零次补投。
- 另用真实静态页面检查三个引擎的可访问树、焦点与编辑。375 CSS 像素宽、DPR 3 的触控模拟中，画布位图为 1013 × 912，点按、输入、切换勾选、改变视口和保存均通过。测试字体的 CJK 子集只含“是”。选区与编码测试不代表任意字形都能显示。
- 真机验收仍需打开[编辑器示例](../../../scripts/README.md#浏览器集成测试)，使用系统中文输入法检查候选窗跟随光标、提交和取消。用读屏软件核对控件名称、复选框状态及保存结果播报。触控模拟不覆盖手机软键盘或设备读屏软件。

## 跨阶段回归

- Rust workspace 含文档测试共通过 6736 项，忽略 4 项。已启用 Node 宿主。通过 Cargo 格式检查和 workspace 全目标 Clippy，仍有既有警告。
- 正式 CLI 全量 fixture 共 4334 项，首轮通过 4291 项，本机不适用 31 项。1 项部署测试缺少 cbor2，11 项 profiling 测试使用了旧格式系统库。按开发依赖准备 Python 环境、重建 profiling 系统库后，全部 12 项原用例复跑通过。合计 4303 项适用，未修改期望。独立 Wasm 套件 5 组、23 个进程通过。
- 核心库 consumer 在 Wasm 与 macOS 分别通过 148 和 161 项。Wasm 的 math 和 regex 各有 40、19 项库测试和各 2 项消费测试。graphics、graphics.text 和 graphics.svg 分别通过 33、26 和 14 项。
- macOS 原生回归包括 platform 140 项、graphics 105 项、window 54 项、Surface 142 项（另有 1 项忽略）、UI 182 项。iOS 模拟器和鸿蒙 ARM64 完成 `scoop.ui` 检查与 SLIB 生成，未在对应设备运行。
- 合并两项主线修复后，构建脚本测试共 62 项（跳过 3 项），fixture runner 共 86 项（跳过 4 项），base 脚本测试 13 项，均无失败。Ruff 0.16.10、actionlint 和 JS 语法检查通过。

## 工具链安装与按版本消费

2026-12-18 至 19 日在 Apple Silicon 上按[打包说明](../../../scripts/README.md#独立构建与打包发行组件)制作本地发行。使用独立临时安装目录，保留用户原有的默认工具链。

- `release_smoke.py` 解包后通过原生及 Wasm 检查。用解包工具在工作区外从本机 registry 构建四个应用，四个 `.web` 目录与同次源码的开发构建逐文件相同。三个引擎分别执行了整套测试。
- 另用发行流程的 `plan` 和 `package` 为 15 个显式声明支持 Wasm 的库分别生成本地候选包。用回环 HTTP registry 复验 `scoop.regex` consumer 和编辑器。两个程序先运行 `check`，随后 `test` 和 `build` 分别获取 PCRE2 与 Skia 目标归档，各一次。再次用 `--frozen` 构建编辑器，未增加 HTTP 请求。使用这两个预编译归档的应用开发者无需准备 GN、Ninja 或 PCRE2 源码。
- 独立修复了 [宿主缓存遗漏嵌入脚本](https://github.com/scoop-lang/scoop/pull/408) 和 [安装器无法解析数组形式的目标要求](https://github.com/scoop-lang/scoop/pull/409)。两个修复均在各自 PR 的五项 CI 通过后合入主线。Web 分支已基于两项修复重建。使用 `scoop-install 0.6.0` 和本地清单初装 macOS ARM64 工具链，追加 `wasm32-unknown-wasmgc`，成功执行单文件程序和查询离线 API。
- 本次安装使用主仓库构建提交 `4f0cd5c05`，基础库 `2c0d16f`，UI 库 `6c53b76`。不指定开发 sysroot，使用安装后的命令离线检查、链接和运行 math 与 regex 组合应用，两库消费测试各通过 2 项。从库发布工作流选取的源文件和版本清单构建 PCRE2 10.49 静态库并通过长度转换测试。
- 用安装后的工具和目标库复跑 5 组 Wasm fixture，全部通过。重新构建计数器、状态示例、编辑器和生命周期测试程序，在三个引擎上通过整套测试，并复验静态页面与触控模拟。发布模式的编辑器应用模块为 5,701,715 字节，C/C++ 模块为 5,357,539 字节，两个 JS 文件共 101,839 字节，字体共 44,140 字节，均按未压缩文件计算。
- 未向公共 registry 发布。上述两个修复 PR 的 CI 不包含 Web 开发分支。该分支的[跨浏览器作业](../../../.github/workflows/ci.yml)已在本机执行对应步骤，未在远端触发。正式发布需先让配套库提交和支持该目标的工具链发行可用。

## 与库仓库主线合并后的复验

2026-12-19 以[基础库 #21](https://github.com/scoop-lang/scoop-base-cones/pull/21) 的 `527a51b` 和 [UI #20](https://github.com/scoop-lang/scoop-ui/pull/20) 的 `1acb910` 更新[版本清单](../../../sysroot/libraries/versions.toml)。在空目录中执行检出脚本，从远端取得了两份锁定的提交。沿用库仓库的元数据、工具链版本选择和纯 Scoop 包分发规则，仅带原生输入的包需要显式选择 Wasm 归档。

- 基础库脚本测试 17 项通过，基础库与 UI 工作区分别完成 38 和 21 个成员的离线打包。Wasm math 40 项、regex 19 项再次通过。
- 本机 registry 使用 std 0.1.1 和 14 个 0.1.4 依赖，重建四个应用并在 Chrome、Firefox、WebKit 上复跑浏览器测试，结果均通过。
