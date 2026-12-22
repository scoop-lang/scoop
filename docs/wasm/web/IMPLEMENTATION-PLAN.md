# Wasm GC 的 C/C++ 互操作与 Web UI 实施计划

2026-12-18 · **[B1～B6 本地实现与验证](VALIDATION.md)** · [设计与职责划分](DESIGN.md) · [实验基线](INVESTIGATION.md) · [上一轮交付](../VALIDATION.md)

主线顺序为 **math → regex → C++ 与静态函数指针 → Skia 离屏 → 浏览器中的 scoop.ui → 标准组件和文本编辑**。B1、B2 各自发布可使用的库。B3 起复用前两步的正式产物。每步都在真实应用上验证，不以手工修改 WAT、替换 C 实现、跳过库声明或编过若干对象作为交付。

| 阶段 | 实施依赖 | 用户可以验证的结果 |
| --- | --- | --- |
| [B1](#b1) | 已交付的 wasm32 GC | math 经 build、run、test 和独立重链运行，标量调用暂时允许两端各用自己的内存 |
| [B2](#b2) | B1 的 C 对象、链接与装载 | 混合程序统一线性内存，直接消费 regex 和随包 PCRE2，验证捕获、迭代、替换与关闭 |
| [B3](#b3) | B2 的记录 ABI 与共用内存 | C++ 和静态函数指针可跨 Cone 使用，平台归属、时钟和 Unicode 子集可用 |
| [B4](#b4) | B3 | Scoop 直接调用 Skia 离屏绘制、排版、命中并回读像素，不依赖托管回调 |
| [B5](#b5) | B4 的绘制和 B3 的函数表 | 带捕获的回调可重入 Scoop，浏览器在主入口返回后继续运行自绘 Counter，可交互、报告错误和关闭 |
| [B6](#b6) | B5 | 标准组件、中文编辑和辅助功能示例从发布包构建，可静态部署 |

阶段顺序用于交付编译器能力。UI 的生产依赖不包含 regex。B5 的托管回调工作可在 B3 后与离屏验证并行，B4 无需等它完成。完整流式转码、`NativeByteBuffer` 和 `captureErrno` 留给实际使用这些 API 的库。

## 实施结果

B1 至 B6 已在本地实现。阶段中的“当前”问题描述以 [#407 后的实验基线](INVESTIGATION.md)为准。B1 的双内存过渡已在 B2 移除。发布验证使用按版本离线解析的本地 registry，未执行远端发版。浏览器验收入口见[准备说明](../../../scripts/README.md#浏览器集成测试)。自动化覆盖和需要真机的项目分列于[验收记录](VALIDATION.md)。

## 协作和交付约束

- **scoop 仓库**负责规范、编译器、core、test、工具、宿主公共部分、目标准备和正式 CLI 验收。[scoop-base-cones](https://github.com/scoop-lang/scoop-base-cones) 负责 std、math、regex、platform、charset 及 registry 发布辅助。[scoop-ui](https://github.com/scoop-lang/scoop-ui) 负责 Skia 适配、窗口、Surface、UI 和示例。以[版本清单](../../../sysroot/libraries/versions.toml)为工作区基线。修改外部库时在对应仓库提交，再更新主仓库锁定来源。
- 每阶段先更新对应规范，再改生产者、消费者和测试。预览期允许直接修改产物格式。一次切换完成 wire、缓存、宿主与目标库重建。没有改动的层保持原协议。
- 本地联调可使用工作区覆盖。对外宣布支持前必须用新的 registry 版本、实际目标归档、普通安装的工具和正常依赖解析复验。按[同步工作流](../../scoop-programming/UPDATE-WORKFLOW.md)更新可用写法、示例、API 文档和工具帮助。
- 下面各阶段的小节顺序是推荐的提交边界。优先在首次需要时提取公共实现，避免先重写原生链接器或合并所有目标 profile。普通 wasm32 与 wasm64 均无需登记。

<a name="b1"></a>
## B1　先打通 scoop.math

**目标**　以原版浮点声明和 `hypot.c` 验证整个 C 生产与消费链。除清单、平台选源和测试适配外，数学实现保持原样。

### B1.1　规范、构建请求和对象生产

1. 修订[语言规范](../../specs/SCOOP-SPEC.md) §12.2～12.5、§13.4、§13.8，[运行时规范](../../specs/SCOOP-RUNTIME-SPEC.md) §1.1，[实现规范](../../specs/SCOOP-IMPL-SPEC.md) §1、§2.2、§2.4～2.8，以及[包管理规范](../../specs/SCOOP-PACKAGE-SPEC.md) §1、§9.1。明确首批 C 标量、工具选择、依赖编译键、双模块输出和启动合同。补充[数学库规范](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-MATH-SPEC.md)的平台和舍入说明。
2. 在 [target-data](../../../compiler/target-data/targets.toml) 的现有目标上按[设计 §2.2](DESIGN.md#build-inputs)分开后端、对象生产与目标归档。修改 CLI、PM 请求、构建图、单 Cone 和独立链接入口，允许按命令用途获取已选中的目标归档。验证 math 没有待下载的静态库。未选中的原生条目不触发工具准备。对错误平台选项和实际选中但不支持的输入或类型保留诊断。
3. 用 `GraphTarget::request` 传递目标选择，给需要生产对象的子进程传入 `NativeBuildPathsV1`。显式 `--cc`、`--cxx` 的选择一路送到对应生产者或链接驱动，C++ 实际编译留到 B3。测试根检查、冷源码依赖、预编译依赖和热依赖的工具调用。核对 LSP、check 与构建的声明诊断。
4. 在 snapshot、toolchain 和 driver 提取目标选源、配置键、依赖文件和对象工作单元。先让无系统库的 C 函数生成可重定位对象，再验证 `hypot.c` 的系统头、flags、并行构建和错误传播。命中时跳过工具探测。

### B1.2　共享 C 请求、SLIB 与增量构建

1. 复用 HIR 的 C 分类与同名检查，开放 math 所需的 i32、f32、f64 和空结果。把内置 Scoop ABI 入口单独保留。按[设计 §3](DESIGN.md#abi)从现有类型转换和规范化存储提取共同的类型识别，解除 C 签名请求对原生存储 ID 的固定依赖。在现有 Wasm 规划器增加 C 分类，沿用同一调用下降和清理流程。
2. 从 `CanonicalNativeExternalRequirementSurfaceV1` 提取两个后端共用的合同、来源、库需求、C++ 要求和指纹投影。Wasm 成员按持久身份引用，内嵌 `.o` 沿用 `NativeObject`。代码指纹覆盖组装所用的接口贡献、正文、链接需求和对象。编译接口查询仍跳过链接正文和对象。
3. 对照[设计 §2.4](DESIGN.md#cache)核对 direct、support、模板实例化和跨 Cone 优化的实际输入。修订公共编译键和[现有代码指纹测试](../../../compiler/scoop/src/cache/key/tests.rs)，保留实际消费的编译输入。同步修改 wire 版本和受影响的缓存命名空间，重建产物。
4. 为原生与 Wasm 选择代表用例，分别修改 C 正文、私有头、公开签名和模板正文。确认 C 实现变化只更新生产者的代码指纹，未消费该实现的下游不启动 `scoopc`。公开签名或实际消费的正文变化须触发相应重编。完整的记录布局和目标归档用例放到 B2。

### B1.3　标量链接、装载和发布

1. 将 [声明合并](../../../compiler/linker/src/program/native/declarations.rs)中与目标无关的部分提取共用。在 `read_wasm_program`、`assembly::select` 和 `link_wasm` 从一次定义选择得到实际 C 根。覆盖只用纯整数功能、只调一个 C 入口、多 Cone 共用 libm。没有外部 C 根时输出原单模块。
2. 按[设计 §4.1](DESIGN.md#link)用 emcc 一次链接。以[未引用对象构造实验](INVESTIGATION.md#lazy-objects)核对传给 wasm-ld 的实际参数，选定一种按需提取方式。必须同时证明入口和传递引用能拉入所需对象、无引用的另一个对象不会执行构造。检查导出、未解析符号、`--dump-plan` 和关键 WAT 调用点，标量不经过参数内存桥。
3. 实现[应用目录与装载](DESIGN.md#publish)。**B1 仅传标量**，两个模块各自使用自己的内存。参数、打印、借用和诊断仍由 Scoop 模块处理。不引入固定区、共享分配器、跨模块指针或函数表。B2 直接替换混合程序的临时内存安排。
4. 扩展链接结果、默认输出名、JSON、[Node 入口](../../../runtime/wasm/node.mjs)和[测试宿主](../../../runtime/wasm/test.mjs)。缓存列出模块与必要 JS 文件，输出锁内发布完整目录。区分外部资源部署和链接，B4 以真实字体复验。保留捕获、用例选择、超时和进程隔离。每个用例重建实例，运行已有产物不启动工具链。

### B1.4　真实库和发布

- 更新 math 的 `supported-targets`、m 库条件和 fused 测试条件。拆出 consumer 的 `gcCollect()` 专测，保留普通 BigInteger、BigDecimal 和集合行为。确保 std、math 和测试依赖均有可解析的目标版本。
- [发布入口](https://github.com/scoop-lang/scoop-base-cones/blob/main/scripts/registry/release.py)当前从 `catalog["targets"]` 读取目标。纳入独立的 `wasm_gc` 描述，对应 `os = "none"` 的工具作业按 triple 选择可用宿主。逐库声明经验证的范围，避免让其余平台库自动承诺 Wasm。math 无项目随包归档，验证源码包携带 `hypot.c`。
- 实际安装后执行 math 的 release Cone 测试和 consumer。Float 与 Double 的 hypot、FMA 溢出抵消、带整数指数的 scalb、NaN、无穷和负零均覆盖。确认完整 50 个声明可链接，普通小应用没有被强制导出全部函数。 再用 B1.2 的增量用例验证只改 C 实现后确实重链，运行结果随之改变。

**通过条件**　一个带运行时参数的 Scoop 程序通过正式 CLI 得到 5.0 和退出码 5。将同一构建的根与依赖 SLIB 分别交给两个链接命令，Node 与浏览器均能加载并得到相同结果。静态检查、生产者、冷链接和热构建的工具调用符合[验收矩阵](#validation)。不依赖手写 JS 数学实现。

<a name="b2"></a>
## B2　用 scoop.regex 验证静态库、记录和借用

**目标**　一个普通消费者通过正式依赖解析取得 PCRE2，无需自行配置 CMake 或手工传对象文件。引擎继续使用 PCRE2 语义，保持现有 Scoop 查询、匹配和替换 API。

### B2.1　先统一混合程序的线性内存

1. 先修订[正则规范](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-REGEX-SPEC.md) §6～7、语言 §9.1、§11.18、§13.5、§13.10～13.11、运行时 §1.1 和实现 §2.4～2.8。明确无 JIT、无回收回调、显式关闭、32 位尺寸、间接结果、归档位置和 registry 交付方式。
2. 在[设计 §5.1](DESIGN.md#memory)的边界上修改混合程序。导入 C 的非共享 memory32，向同一分配器申请对齐固定区，统一临时栈、静态数据、初始化路径和诊断偏移。接入 `ReserveLinear / ReleaseLinear`，处理分配失败、增长和 JS 视图失效。纯程序继续用现有分配器。
3. 对栈顶全局量、静态地址和数据段使用可重定位引用，更新成员格式并重建目标库。用同一份含取址局部、全局初始化和诊断输出的 SLIB 分别链接纯程序与混合程序。开发和发布配置都验证 C 栈与 Scoop 取址栈不会重叠。复跑 B1 的 math 和宿主测试，删除混合程序的双内存过渡路径。

### B2.2　交付 PCRE2-8

1. 从 [ProgramInputs](../../../compiler/linker/src/program.rs) 和 [bind_outputs](../../../compiler/linker/src/native_input/produced.rs) 提取描述文件筛选、逻辑名和文件绑定、种类检查及冲突诊断。源码构建、`scoop link` 和 `scoop-link` 共享实现。沿用现有独立库需求，静态库解析不引入原生机器对象解码。
2. 在 [build_pcre2.py](../../../scripts/build_pcre2.py) 复用版本、源码准备、产物名、输入记录和锁。Wasm 分支使用 emcmake 的交叉工具链，不走原生 CPU、部署版本和操作系统查询。按[实验配置](INVESTIGATION.md)只构建 8 位、Unicode、静态、禁用 JIT 的引擎，准备同一次生成的头和 `libpcre2-8.a`。
3. [build_target.py](../../../scripts/build_target.py) 当前只允许 Wasm 的 system 组件。按实际工作区需要开放对应 vendor 任务，避免顺带构建 OpenSSL、压缩库或原生 runtime。registry 作业沿用 [build_native.py](https://github.com/scoop-lang/scoop-base-cones/blob/main/scripts/registry/build_native.py) 和 native_inputs 的职责。PCRE2 归 regex 所有，基础目标安装包继续只提供必需资源。
4. 从目标归档绑定到实际 `.a`，验证本地目录、registry 下载、离线重用、SLIB 伴随目录和独立链接。先用 `check` 准备前端依赖，再执行构建，确认 PM 仍会取得目标归档。错误目标、缺失库、同一库名冲突都要报告库名和来源。工具只处理目标格式，不用宿主安装的 PCRE2 补缺。

### B2.3　从一次编译调用扩展到完整库

1. 先用 `scoop_regex_compile` 验证指针、i64、空值、间接返回和隐藏地址。再接入 name、match、group、substitute 及释放接口。沿用共享字节布局、取址栈与异常清理，按[五种实测记录](INVESTIGATION.md)检查字段偏移、对齐和布尔表示。补按值入参副本、嵌套记录及单标量记录的 ABI 专测。
2. 扩展借用测试。嵌套借用保持同址，C 写错误缓冲区后普通数组别名可见。保留编译句柄，主动扩容再执行匹配。验证帧间地址、字符串复制、异常退出和跨调用的所有权。区分数据指针 i32、句柄 i64 和 Long 索引。
3. 修改 [C 适配层](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.regex/native) 的窄化与容量逻辑。检查所有输入长度、起点和输出容量，先排除无效值或保留哨兵，再转换。`replace.c` 额外预留 64 字节前检查实际可用上限。扩容只接受有效且更大的长度，转回 int64_t 时按两端宽度判断。用边界数值单测覆盖上限，不实际分配数 GiB。原 `-Wextra -Werror` 必须通过。
4. 复用现有适配层错误返回。匹配失败、内存不足、未参与的捕获和空捕获均有不同语义。继续用 UTF-8 显式字节长度，验证内嵌 NUL、非 BMP、无效模式的标量位置、重复组名、空匹配推进、模板错误与扩容。不得把无 JIT 的差异伪装成匹配失败。
5. 在库里抽取最小句柄持有者，原生保留 `release`，Wasm 用关闭协议。覆盖构造中途失败、快照在关闭后可读、迭代提前停止、重复关闭、回调重入和抛出。拆分 consumer 的 Thread 用例与对应 platform 测试依赖，保留普通 API 测试。regex 的交付不依赖 B3。

**通过条件**　修订后的适配层通过严格编译，正式 Scoop 测试跑通。复验模式 `(?<key>中)(a)?` 对含 NUL 的 `A\0中🙂` 给出标量区间 [2,3)，未参与组为 None，重复模板输出为 306 个 UTF-8 字节，非法模式 `中(` 的标量错误位置为 2。把 math 和 regex 装进同一个程序验证只有一套 C 运行库和一个线性地址空间。重复构建复用下载与对象，仅改实际归档时只触发重链和发布。

<a name="b3"></a>
## B3　C++、静态函数指针与最小平台子集

**目标**　让图形接口的 C++、按值记录与函数指针在同一条正式链接路径上工作。先解决可由 C 和纯 Scoop 静态函数提供的入口。

1. **规范。** 修订语言 §13.4.1、§13.8、§13.10、运行时 §1.1、§5.5 和实现 §2.3～2.8，明确 C 函数指针的生产与重链边界。同步[平台库](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-PLATFORM-SPEC.md)和[字符集](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-CHARSET-SPEC.md)的目标范围。
2. **C++。** 用 em++ 编译 `.cpp`，闭包中有 C++ 需求且确需链接 C 时使用 em++。统一 SDK、异常和 longjmp 选项，更新相关配置键。用只有 Scoop 源的应用消费 C++ 库，验证已提取对象的构造每实例一次、未提取对象不执行构造且不引入宿主导入。覆盖重复定义、缺失符号和 C++ 异常在 C 包装内转换为失败返回。
3. **生产者 ABI。** 按[设计 §3.3](DESIGN.md#pointer-abi)将静态取址、间接调用、C 返回的指针和嵌套函数指针字段接到共享的 C 整签名请求。需要转换时生成适配入口，保留 `@NoGC`、GCLeaf 和精确签名限制。同步更新 Wasm 成员和目标库。
4. **表与重链。** 按[设计 §5.2](DESIGN.md#table)统一跨模块槽位，保留已有 C 项和空槽。用同一份 `A.slib` 提供返回多字段记录的静态函数指针，分别让 B 在纯 Scoop 中调用、经 C 中转调用。两者不重编 A，均验收隐藏结果地址及返回字段。再测只接收 C 槽、同签名不同函数、表增长失败和两个独立实例。
5. **平台与文本。** 用条件选源分出图形资源用到的实例归属检查、Surface 用到的单调时钟。为 charset 选入 `graphemeBoundaries`、`unicodeCasefold` 和 [text.backend](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-TEXT-BACKEND-SPEC.md) 中的直接依赖，验证 Unicode 组合字符及大小写折叠。隔离阻塞 API、流式转码和平台内存实现。用真实图形或文本语义 C++ 签名验证按值记录和嵌套函数指针。

**通过条件**　[槽号冲突用例](INVESTIGATION.md#table)中保留的 C 入口返回 −38，新加入的 Scoop 入口返回 42。记录跨 Cone 往返一致。现有纯 Scoop 静态指针和原生 FFI 回归通过。此阶段无需注册捕获闭包。

<a name="b4"></a>
## B4　从 Scoop 调用 Skia 离屏绘制

**目标**　同一个普通 Scoop 程序在 Node 和浏览器内打开 Raster 画布，绘制图形和中文，查询排版结果并读取像素。这个阶段无需窗口或 DOM。

1. 先明确文本、SVG 和 GPU 的能力边界。区分 CPU 正确性、字体来源、可选图形能力和未启用的平台 API。
2. 沿用 [Skia 构建入口](../../../scripts/README.md#开发-sysroot)、锁定的源码与补丁、头文件选择和许可证。新增 Wasm 构建参数，复用 B3 的 C/C++ 异常配置。GN 与 Ninja 只在库准备和发布端使用。以 Wasm 归档工具将实际需要的对象归入 `libscoop_skia.a`，保留索引并避免同名成员覆盖。复验重复符号和未解系统导入。
3. 由 graphics 提供一份目标归档，graphics.text 与 graphics.svg 沿用相同逻辑名。针对 Wasm 选入共享 Scoop 目录和公共 C++，隔离平台字体、桌面 GPU、原生路径读取和系统字体监控。按已启用的 Skia 模块统一头文件、宏、RTTI 与依赖配置。
4. 用现有 graphics API 创建 CPU 表面、画笔、路径并释放。用显式字体字节建立 FontCollection。将文本布局、选择矩形、字形回退、基线补丁和场景命中接到真实 Scoop 调用。验证首次绘制、内存增长后第二帧、重复创建和关闭、初始化中途失败。
5. 运行 SVG 文档和图标绘制。JS 只向页面提交已画好的像素或读取实验结果。固定测试字体和必要色块，按合理误差检查排版。单独比较目标归档、最终 Wasm、JS 和字体的传输大小。
6. 分开记录模块链接与外部资源发布。用同一应用更换一份外部字体，观察资源更新和实际字形变化，确认两个模块及 JS 复用，em++ 和 GC 组装器均未运行。测试资源与入口重名、部署失败和恢复后重新发布。

**通过条件**　用户只消费发布的库即可完成上述绘制。复用 C 内部的文本查询与 visitor，不要求托管回调或完整平台内存库。覆盖非 ASCII 命中及选区，复验路径和文字基线。普通 math、regex 应用不会带上 Skia。调研中的临时 C++ 绘制入口、JS 驱动布局和手工 WAT 连接不再参与验收。

<a name="b5"></a>
## B5　让 scoop.ui 在浏览器中持续运行

**目标**　跑通 [scoop.ui 自绘计数器](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui/examples/custom)。组件创建、状态变化、布局、命中测试和画面都来自 Scoop。先验证这一目标，再扩大控件范围。

### B5.1　先接通托管回调

1. 修订语言 §13.10、§14.3，运行时 §1.1、§4.3、§5.5、§7～9 和实现 §2.2～2.8、§2.16。按目标选入 [ForeignCallback](../../../sysroot/src/scoop.core/src/foreign_callback.scoop) 的共享声明和 prelude，更新 HIR 必需声明检查、重建 core 与依赖。保留 Wasm 对原生 pin、GC handle、主动回收和阻塞接口的限制。
2. 按[设计 §5.3](DESIGN.md#callbacks)改造 MIR 适配器。共用签名、注册、状态、Context 进入与恢复、调用闭包和异常捕获。分离实参获取与结果存储。原生保留原有五参数桥，Wasm 以托管引用槽保存闭包、快照与 Throwable。验证 Wasm 的失败路径不会生成向线性内存写入托管引用的 `Ptr<Throwable>` 操作。
3. 复用 LIR 按签名和上下文参数位置分配的入口身份，接入 B3 的 C 调用计划和表。用窗口通知和编辑器偏移映射的真实签名，验证同入口不同闭包、嵌套重入、首个异常、全零失败值、应用自行返回 −1、OneShot、Reusable、retain/release 和回调内请求关闭。成功和失败都检查外层 Context 恢复。以原生回调测试复验共用部分。

### B5.2　挂载、投递与关闭

1. **挂载。** 先修订 [Window](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-WINDOW-SPEC.md)、Surface 及 [UI](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-SPEC.md) 的 Web 生命周期。按[设计 §5.4](DESIGN.md#lifecycle)拆开一次性启动和常驻投递。由应用实例持有窗口、UiHost、订阅与回调，避免 `scoop_main` 返回时触发桌面阻塞循环结束后的清理。保留 Node 入口正常返回及原退出码。
2. **窗口与事件。** 在 window Cone 提供针对 Wasm 的 JS/C 适配。共用场景窗口、代理队列、快捷键标签和编辑菜单的实现。将 Surface 的按键消费结果同步传回窗口，验证 `Tab` 不会重复移动焦点。把画布大小、设备像素比、指针、滚轮、键盘、焦点和关闭映射到现有事件。复用代理队列、拥有者检查、失效合并和快捷键，不启动阻塞消息泵。明确浏览器保留快捷键的边界。
3. **帧。** Surface 复用 `SurfaceHost`、`SurfaceContent.paint` 和完成回调。按需请求帧，处理缩放、隐藏恢复与连续 resize。DPR 只在渲染目标应用一次。同时复用 LIR 活跃性分配局部槽，以真实的计数器与编辑器验证嵌套调用的栈需求。以 Canvas 2D 接收 Raster 帧。测试回调期间再次失效、关闭及异常，不重复提交或继续空转。
4. **UI。** 按平台选源补齐场景与 `runUiApplication`，保留 `UiHost.attach`、Scope、State、订阅和错误处理。如需字体，实例初始化时提供，不能在同步绘制中阻塞等待网络。装载或字体失败应能清理后重新挂载。
5. **事件失败与关闭。** 复用启动入口和宿主的错误与退出处理。主入口返回后，在后续帧或输入回调中分别触发 Scoop 异常、显式退出及宿主失败。检查错误或退出码仅报告一次、停止投递、活动调用退出后再释放资源。覆盖挂载中途失败、重入关闭、重复关闭、迟到通知和重新挂载。
6. **浏览器验收。** 以普通 HTTP 在子目录部署，通过 Playwright 分别用 Chromium、Firefox、WebKit 实际加载含 GC 和 EH 的模块。鼠标点击检验计数和动画，键盘另用浏览器允许的快捷键。确认动画结束后不再请求帧，调整 DPR 后命中仍准确。关闭后触发排队事件，验证不会再更新或使用已释放的指针。

**通过条件**　每次挂载只执行一次 `scoop_main`。主入口返回后仍可完成首帧、交互、静止、缩放、卸载和重新挂载。两个实例状态独立。能区分模块不支持、导入失败、宿主异常、引擎 trap、显式退出和 Scoop 异常。一次性运行器、Node 测试隔离及原生 UI 使用方式不受影响。

<a name="b6"></a>
## B6　标准组件、文本编辑与发布

1. **组件依赖。** 更新[组件](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-COMPONENT-SPEC.md)、[输入用途](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-WINDOW-TEXT-INPUT-PURPOSE-SPEC.md)和[辅助功能](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-ACCESSIBILITY-SPEC.md)合同。复用 B4 的 graphics.svg，接入 icons.lucide、ui.style、ui.component 与 ui.style.material。用[已有状态示例](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui.component/examples/state)验证新增、删除和重排后计数状态跟随稳定 ID。
2. **输入法和文本。** 接入 DOM 编辑控件的组合、提交、取消、选区和剪贴板。用真实编辑器复验 B5 的偏移回调、映射失败和释放。覆盖中文、emoji、组合字符、RTL、选区拖动、光标矩形和失焦。检查 UTF-16 与 UTF-8 的双向转换、重复提交防护以及剪贴板被拒绝的错误通路。自动化可以验证事件转换，另以真实系统输入法验证候选窗和上屏。
3. **语义与生命周期。** 用既有语义树生成 DOM 名称、角色、状态、焦点顺序和操作。验证鼠标、键盘和辅助技术共用动作。关闭时取消帧、释放注册与图形资源，重点测试粘贴请求尚未返回、视图刚移除、回调抛错或重入关闭。
4. **交付。** 在安装包、目标组件、库版本、示例与说明中记录所测 SDK 和浏览器。提供静态页面和资源布局示例。检查非根 URL、MIME、字体加载失败、路径迁移和许可清单。接入现有发行与 CI，避免为每个纯 Scoop 构建安装浏览器、C++ 工具和 Skia。

**通过条件**　从发布版本解析依赖到浏览器交互不再使用本地源码覆盖、手工改清单、手工链接或临时字体适配。三个浏览器实测结果、真机输入法与辅助技术的覆盖范围分别记录。GPU、完整桌面功能和单模块优化不纳入这项判断。

<a name="validation"></a>
## 跨阶段验收矩阵

端到端用例检查生成的文件、运行结果和用户可见的错误。外部工具准备输入时只检查退出码及所需产物。下表中的工具调用、缓存命中和指纹变化由缓存或 CLI 协议专测验证。

同一组行为在首次引入它的阶段验收，后续按变更范围复跑。正式结果与[调研中的独立实验](INVESTIGATION.md)分开记录。

| 验证面 | 最小用例与观察方式 |
| --- | --- |
| 未选中的分支 | 纯 Scoop 工程含仅 Darwin 选择的 native 源、库和 flags。用已有执行记录证明没有启动 C 工具。保留原单文件 Wasm 输出 |
| 检查与构建请求 | 分别检查 math 根、冷缓存的 math 消费者、已命中和使用预编译依赖的消费者。只有需要重建源码依赖时才允许 C 编译，根检查不链接。验证显式编译器、缓存目录和按 triple 取得的归档传到正确阶段 |
| 声明和诊断 | 含引用的 C 记录、错误调用约定、未使用的冲突声明、未知 Scoop 宿主符号、外部全局和 TLS。分别断言声明位置、链接来源和失败阶段 |
| 可达性 | 纯函数、单个 C 入口、多 Cone 共用入口。用 emcc 和 em++ 对照翻译单元提取与静态构造。验证跨对象传递引用、未提取对象无副作用、缺失符号和库 |
| ABI | 与 Clang 生成的 C 函数交叉调用。检查参数顺序、窄整数、空值、间接结果和记录副本。B3 用同一预编译生产者验证两种消费者的取址、表项及返回记录 |
| 产物消费 | 混合源码和预编译节点，分别通过构建与两个重链入口消费相同绑定。验证源码显式文件、描述文件补充、同名冲突、目标不匹配、离线重用和 `.native` 迁移。重链不再编译库源码 |
| 缓存与发布 | 保持工具、源码和输出在原位。第二次构建不读取未变源码、探测工具、编译或链接。分别改 C、头、SLIB 接口、模板、归档和外部字体，按[设计 §2.4](DESIGN.md#cache)核对生产者、消费者、链接和部署的真实调用与输出 |
| 内存与回调 | B1 验证混合程序的参数和输出使用 Scoop 模块的内存，B2 再验混合程序共用内存、重定位、嵌套借用与扩容。B5 验证成功、重入、异常、恢复 Context 和关闭期间回调，不向线性内存存储引擎引用 |
| 错误与并发 | C 编译失败、未解析的 C 符号、错误目标归档、被中断的链接、同目录并发构建。失败不发布半套文件，上一份成功输出仍能执行 |
| 宿主隔离 | 复用已编译 Module 创建两个实例，分别运行、扩容、回调和关闭。检查 stdout、stderr、参数、退出码及测试事件没有串扰 |
| 浏览器 | HTTP 子目录加载真实 GC、异常、C 调用和 UI。检查主入口返回后的帧与事件、错误出口、状态、像素、停止和关闭。区分自动化引擎和真实设备 |
| 原生回归 | 对共用的条件选源、C ABI、静态和托管回调、库绑定、缓存和产物读取运行现有原生测例。确保未触发无关平台的工具准备 |

### 命令与测试归属

以下为可执行的验收命令。`app` 为该阶段普通消费者，`library` 为所属库，`out` 为独立输出目录。用目标安装目录设置 `SCOOP_SYSROOT`，准备好对应 registry 依赖与 SDK。首版基线仍按[现有命令](../VALIDATION.md)运行。

```sh
target=wasm32-unknown-wasmgc
scoop check --target "$target" --release "$app"
scoop build --target "$target" --release "$app" --message-format json -o "$out/direct.web"
scoop build --target "$target" --release "$app" --emit-slib --message-format json -o "$out/root.slib"
scoop test --target "$target" --release "$library"
```

math、regex 及离屏程序另跑 `scoop run --target "$target" --release "$app"`。Web UI 用静态页面加载实际入口。取产生 `root.slib` 的同次构建 JSON 中完整的依赖路径，对每个依赖分别传一次 `scoop link --dependency-slib` 或 `scoop-link --dep-slib`，两者都传 `--target`、`--root-slib` 和 `-o`。有随附归档时传 `--library-path "$out/root.native"`。参考[已有跨 Cone 用例](../../../tests/fixtures/driver/wasm-gc/fixture.toml)。使用 `wasm-tools print` 查看 GC 模块和 C 模块，检查实际导入、调用和数据段。

- 普通库行为放在所属 Cone 的 release `scoop.test` 和 consumer。只把 ABI、产物、命令行、缓存、外部进程和诊断留给编译器专测或 fixture。按阶段替换“任意 C extern 必须失败”的[旧用例](../../../tests/fixtures/driver/wasm-gc/extern.scoop)，保留未知宿主、签名、TLS 与 release 诊断。
- 每批实现按仓库要求先格式化与 lint，再运行相关 Rust 测试和正式 CLI 用例。共享阶段改完后按[仓库验收流程](../../../AGENTS.md)执行 workspace、fixture runner 与全量 fixture。新作业中固定 SDK、Node 和浏览器版本。普通作业不依赖图形 SDK。
- 记录每阶段的提交、有效版本、覆盖平台、未完成项目和实测结果。保留少数能解释设计差异的数字，原始日志、完整 WAT、二进制和截图均放在仓库外。
