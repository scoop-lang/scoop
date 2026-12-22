# 在 wasm32 GC 上构建 C/C++ Cone 与浏览器 UI

2026-12-18 · [实施状态](VALIDATION.md) · [分阶段实施计划](IMPLEMENTATION-PLAN.md) · [实验与局限](INVESTIGATION.md) · [首版目标设计](../DESIGN.md)

**目标是从同一份 Cone 工程生成可以直接运行的应用。** 先让 `scoop.math` 的原始 C 函数和数学库进入正式编译链，再让 `scoop.regex` 消费按目标发布的 PCRE2，最后让浏览器中的用户操作真正的 `scoop.ui` 组件。各阶段交付可独立使用的库和工具。

本文按阶段描述目标行为。[语言规范](../../specs/SCOOP-SPEC.md) §13.4、[运行时规范](../../specs/SCOOP-RUNTIME-SPEC.md) §1.1、[实现规范](../../specs/SCOOP-IMPL-SPEC.md) §1 和[包管理规范](../../specs/SCOOP-PACKAGE-SPEC.md) §1 规定各阶段开放的 Wasm 外部调用和 native 输入。每阶段先修改对应条款，再实施和重建。实验结果与正式 CLI 验收分开记录。

## 1. 交付边界

| 交付范围 | 构建时需要 | 运行时需要 | 本阶段解决的问题 |
| --- | --- | --- | --- |
| 纯 Scoop | 现有工具链和目标 core | 当前 JS 宿主与支持该模块特性的引擎 | 保留单个 `.wasm`、独立链接、Node 运行与测试 |
| [B1 math](IMPLEMENTATION-PLAN.md#b1) | 编译 C 或重链 C 时需要 emcc | 装载入口和两个 Wasm 模块 | 标量 C 调用、libm、按需提取对象、可达导出和结果复用。两端暂用各自的内存 |
| [B2 regex](IMPLEMENTATION-PLAN.md#b2) | 同上，另有目标 PCRE2 头和静态库 | 同一套装载入口 | 每个混合应用的两个模块改为共用一块 memory32，支持记录、指针、借用和静态库分发 |
| [B3 C++ 与函数指针](IMPLEMENTATION-PLAN.md#b3) | 同一 SDK 的 em++ | 需要跨模块传递函数指针时共用 C 函数表 | 生产 SLIB 时确定函数指针的 C ABI，支持静态回调和最小平台子集 |
| [B4 离屏图形](IMPLEMENTATION-PLAN.md#b4) | 增加目标 Skia 归档和头文件 | Node 或浏览器、显式字体 | Raster、排版、命中与像素回读 |
| [B5 窗口与 UI](IMPLEMENTATION-PLAN.md#b5) | 沿用 B4 的工具和库 | 浏览器、画布和应用资源 | 托管回调、持续挂载、事件投递与关闭 |
| [B6 组件](IMPLEMENTATION-PLAN.md#b6) | 补齐组件和样式依赖 | 同一浏览器入口 | 标准组件、文本输入、辅助功能和静态部署 |

目标继续使用 `wasm32-unknown-wasmgc`，源条件为 `wasm32 / none / wasmgc`。Node 和浏览器共用目标代码。宿主在执行时提供能力。Scoop 对象、数组、闭包、Context 与协程帧继续由引擎 GC 管理。数据指针为 memory32 偏移，C 函数指针为 table32 索引，Scoop Long 仍为 i64。保留 GC-free 取址和 `sizeOf`、`alignOf` 限制。

优先采用 [Emscripten](https://emscripten.org/docs/compiling/Building-Projects.html) 提供 Wasm Clang、系统头、libm、libc、libc++、wasm-ld 和配套 JS。普通应用无需安装 GN、Ninja 或构建第三方库。已生成的应用运行时无需 SDK。纯 Scoop 沿用现有路径，连 SDK 探测也省去。仅针对当前用到的静态 C ABI 和浏览器能力扩展，不增加第二个 target、独立 Wasm 包管理器或通用 JS 绑定框架。

## 2. 从源码和预编译库到同一条链接路径

```text
Cone.toml / Cone.lock ── 目标选源、依赖图、已有构建记录
     │
     ├─ Scoop 源 ─ HIR → MIR → 共享 LIR 下降 → Wasm 接口、代码成员与 C 链接需求
     ├─ C/C++ 源 ─ 对象缓存 → emcc / em++ -c → 可重定位 Wasm 对象
     └─ 目标静态库 ─ registry / 本地构建 → 逻辑库名与 .a 文件绑定
                          │
                每个 Cone 一份目标 .slib，外部归档按原机制随附
                          │
     build / run / test ──┼── scoop link / scoop-link
                          ▼
       读有序闭包 → 合并声明合同 → 定义选择 → 可达的外部 C 入口
          ├─ 无 C 入口 → 只组装并发布纯 Scoop 模块
          └─ 有 C 入口 → 组装 app.wasm，emcc / em++ 按需取对象并最终链接一次
                          ▼
       app.wasm + native.wasm + native.mjs + app.mjs → 合入外部资源，发布应用目录
```

### 2.1 模块职责与重构

| 现有入口 | 两类目标共用 | 保留在目标侧的职责 |
| --- | --- | --- |
| [清单](../../../compiler/toolchain/src/manifest.rs)、[构建快照](../../../compiler/scoop/src/snapshot/prepared.rs) | 清单语义、谓词、支持目标、依赖和输入变化判定 | 根据选中项检查语言、库种类和部署选项。移除对有 native 输入的一概拒绝 |
| [驱动工作单元](../../../compiler/driver/src/request/preflight/production/native/work.rs)、[对象构建](../../../compiler/toolchain/src/native/objects.rs) | 选源、排序、依赖文件、锁、worker、错误上下文和对象发布 | 原生继续解析部署环境与资源。Wasm 按需选 emcc 或 em++，不构造原生机器 profile |
| [HIR FFI](../../../compiler/hir-lower/src/ffi.rs)、[ABI 准备](../../../compiler/lir-lower/src/native_abi.rs) | C-safe 分类、确切类型、调用模式、名称与库绑定、记录递归 | Wasm 内置入口、Wasm C ABI 和原生过程 ABI 各自确定合法签名和物理传递 |
| [MIR 回调](../../../compiler/mir-lower/src/body/callbacks.rs)、[LIR 回调](../../../compiler/lir-lower/src/callbacks.rs) | 注册、签名、上下文位置、调用闭包、捕获异常和恢复任务 | 原生存储参数、异常输出槽和线程入口。Wasm 线性参数、引擎引用槽和表入口 |
| [LIR 调用规划](../../../compiler/lir-lower/src/abi/logical.rs)、[Wasm 请求](../../../compiler/lir-lower/src/wasm/calls.rs) | 已绑定调用目标、求值次序、存储投影、正常和异常清理 | 内部 Wasm 多值、C 间接返回、原生寄存器和栈分类 |
| [SLIB 写入](../../../compiler/slib/src/strong_artifact/layout/wasm.rs)、[程序读取](../../../compiler/slib/src/program_link/read.rs) | 成员身份、目录、目标、依赖顺序、对象字节和代码指纹 | Wasm 接口与符号重定位。跳过原生 image、stackmap、LLVM 对象与 runtime index |
| [库收集](../../../compiler/scoop/src/build/bundled.rs)、[程序输入](../../../compiler/linker/src/program.rs)、[Wasm 链接](../../../compiler/linker/src/wasm.rs) | 同名冲突、显式绑定、库目录、链接输入记录和结果发布 | 原生启动及机器链接保留。Wasm 负责 GC 模块组装、C 侧导出和装载 |
| [执行产物](../../../compiler/scoop/src/build/executable.rs)、[发布](../../../compiler/linker/src/materialize.rs) | 更新检查、命中、临时目录、输出锁和成功后替换 | 单文件与应用目录的成员列表、相对入口和运行方式 |

共享代码以调用方真正需要的数据为参数。比如选源只传目标 ID，C 存储用目标数据布局，只有发出编译命令才需要已解析的编译器。沿用 `CompilationTarget` 区分分支。避免把 `LirTargetProfile` 扩成包含大量空字段的 Wasm profile。阶段仍只通过 IR 和产物交换数据。工具解析和子进程由 driver、linker 配合 toolchain 完成，Wasm codegen 不依赖 LLVM codegen，也不调用 emcc。

<a name="build-inputs"></a>
### 2.2 构建请求与对象生产

当前 [CLI](../../../compiler/scoop/src/cli/build.rs) 用 `selection.native().is_some()` 同时决定后端、包管理请求和部分链接选项。沿用现有构建图，把这三项判断放回各自拥有输入的地方。

| 由谁决定 | 判断依据 | 结果 |
| --- | --- | --- |
| 目标选择 | `CompilationTarget` 及目标 ID | 选择原生机器后端或 Wasm GC。只给原生路径解析机器 profile、runtime、部署版本与系统链接选项 |
| 单 Cone 编译 | 本次是否生产产物、该 Cone 选中的翻译单元、对象记录是否需更新 | 需要重编时才解析 C 或 C++ 编译器。纯 Scoop 节点和对象命中跳过工具探测 |
| 包管理与最终链接 | 命令是否交付目标文件、清单是否声明该目标归档、最终是否存在可达外部 C 根 | PM 为构建、运行、测试和 `--emit-slib` 取得所选归档。独立链接使用传入的产物和路径。只有混合程序的链接未命中时才启动 C 链接驱动 |

**选源与请求。** 先用 `supported-targets` 和 `when` 筛选源码、include、flags、测试依赖与库。沿用 `[[native.sources]]`、`[native]`、`[[native.libraries]]`。未选中的 Objective-C、Swift、framework 等不触发工具准备。实际选中不支持的输入时指出 Cone、条目和目标。排除动态库、原生应用入口、外部数据、TLS 和系统动态加载。

- [GraphTarget::request](../../../compiler/scoop/src/discovery/target.rs) 已保存未解析的 `TargetSelectionRequestV1`。[子进程请求](../../../compiler/scoop/src/snapshot/prepared/model/child_request.rs) 传递其中适用的 `--cc`、`--cxx`，避免只用 triple 重建请求。需要生产对象的清单节点沿用 `NativeBuildPathsV1` 传递 sysroot 与缓存路径。最终链接也使用同一组工具选择。
- 同步调整 [toolchain 请求](../../../compiler/toolchain/src/request.rs)、[单 Cone 请求](../../../compiler/driver/src/request/normalization.rs)和各链接入口的选项检查。Wasm 允许指定 emcc、em++ 和静态库搜索路径，默认从激活的 SDK 查找。Scoop triple 只供目标选择，不直接传给 Clang。`--linker emcc` 不承担 SDK 选择。
- [PM](../../../compiler/pm/src/catalog.rs) 沿用 `require_native` 表达本次是否需要随包目标文件。构建时允许 Wasm 取得当前 triple 对应的 `.a`，无归档的 math 无需下载。仅检查根项目时沿用[前端投影](../../../compiler/pm/src/prepare.rs)，构建依赖所需的 C 头文件由源码包或 SDK 提供。归档位置留在构建图，传给编译器的清单投影只需逻辑要求。

**检查。** [scoop check](../../../compiler/scoop/src/check/compile.rs) 对根 Cone 执行前端检查，不编译根的 C 源、不发布根产物、不执行最终链接。预编译或命中缓存的依赖直接复用。缺失或已变化的源码依赖按现有规则先生产完整 SLIB，必要时可启动 emcc 或 em++。例如直接检查 math 和在冷缓存中检查依赖 math 的应用，工具调用可以不同。保持[实现规范 §2.7](../../specs/SCOOP-IMPL-SPEC.md) 的依赖模型，不引入仅供 Wasm 检查的产物。

**对象生产。** 从[对象准备](../../../compiler/driver/src/request/preflight/production/native.rs)、[构建快照](../../../compiler/scoop/src/snapshot/prepared.rs)和[配置键](../../../compiler/toolchain/src/native/objects/inputs.rs)提取按目标 ID 选取的同一组 C 家族输入。复用已有 worker、锁、依赖文件、临时目录和对象发布。把原生部署、Windows 资源和 Swift 处理留给原生分支。解除 [Work](../../../compiler/driver/src/request/preflight/production/native/work.rs) 与 [Wasm 发布分支](../../../compiler/driver/src/request/preflight/production/layout.rs) 对产物生产的提前返回，在写 SLIB 前汇合。失败传播原有 stderr、源路径和阶段，不发布不完整产物。

每个生产者只编译本 Cone 选中的源，保留 Wasm 对象的符号和重定位段。C++ 实现通过 `extern "C"` 包装。生产者记录 C++ 链接需求，最终驱动按闭包选择。libc、C++ 运行库和 JS 支持统一留给应用最终链接。

### 2.3 SLIB 和随包静态库

[当前写入器](../../../compiler/slib/src/strong_artifact/layout/wasm.rs)把 `WasmInterface` 供编译和链接读取，将 `WasmCode` 单独编码为 `LinkObject`。代码指纹只覆盖单个代码成员。扩展现有格式时明确区分下列数据。

| 数据 | 生产、消费与更新 |
| --- | --- |
| 编译接口 | 保留源声明、跨 Cone 模板引用、公开类型布局和可调用签名。仅消费编译依赖时不打开对象或链接正文 |
| 跨目标共用的 C 链接需求 | 每个 Cone 记录一份规范化的外部符号合同、声明来源、逻辑库需求、绑定和 C++ 需求。独立于对象字节和当前机器路径，只在链接时消费 |
| Wasm 代码 | 保留带类型的调用、取址、适配入口与必要的重定位，引用前述合同。公有模板使用的声明仍由编译接口提供。函数编号、表槽等程序级索引不写入库 |
| 本 Cone 的 `.o` | 复用 `native_link_object_member`、`SlibMemberRole::NativeObject`、规范化相对路径和[读取器](../../../compiler/slib/src/program_link/native.rs)。按所属 SLIB 的目标解释字节格式，跳过原生机器对象解码。允许生成的 C 桥沿用已有独立成员身份 |
| 第三方 `.a` | SLIB 保留逻辑需求。实际文件通过随包静态库、显式搜索目录或目标 SDK 解析。多个 Cone 依赖同一个归档时只绑定一次 |
| 指纹与兼容性 | 按现有成员稳定顺序聚合 Wasm 代码、链接要求和对象的代码指纹。参与接口的类型或 ABI 改变才更新相应接口指纹。修订相关 wire 版本、能力和缓存命名空间，同批重建 core、test 及依赖，不做旧格式双读 |

[CanonicalNativeExternalRequirementSurfaceV1](../../../compiler/lir/src/production/native_requirements.rs) 已按符号归并声明、保存来源、校验绑定并记录 `cxx`。把构造时真正用到的生产者身份、目标 wire ID、规范化合同和库需求从 `LirTargetProfile`、`ConeLirFoundation` 中分出。原生适配现有输入，Wasm 链接成员沿用同一数据和编码。复用[合同的代码指纹投影](../../../compiler/slib/src/link_object/code_fingerprint/contributions.rs)，诊断来源不改变代码身份。Wasm 无需引入原生 runtime image，也无需在 `WasmCode` 再定义一套库和符号结构。

将 Wasm C 调用约定、内存与表宽度、允许的提案、异常和 longjmp 方式作为同一份目标配置，供对象构建、归档准备和最终链接使用。只把影响互调用的差异纳入现有目标兼容性合同，SDK 路径、优化等级和工具版本留给构建记录。裸机器码库需要为 Wasm 重建。输入格式、目标特性、符号和重定位错误直接保留工具诊断，不另写一套 Wasm 对象链接器。

复用[包管理规范 §9.1](../../specs/SCOOP-PACKAGE-SPEC.md#91-按目标分发随包静态库)。库仓库的 [native_inputs.py](https://github.com/scoop-lang/scoop-base-cones/blob/main/scripts/registry/native_inputs.py) 已把 `pcre2-8` 归给 regex，把 `scoop_skia` 归给 graphics。保持 `native.libraries.files` 按 triple 绑定，头文件按目标选择。graphics.text、graphics.svg 依赖 graphics 提供的同一归档。发布时更新版本、索引和目标归档，消费时按现有 Cone.lock 取得目标文件。开发 sysroot 继续用于本地准备和验证。

源码构建传入 [bundled::collect](../../../compiler/scoop/src/build/bundled.rs) 收集的显式路径。只交付 SLIB 时复用 [native_output](../../../compiler/toolchain/src/native_output.rs) 发布 `<名称>.native/native-outputs.json` 和归档。独立重链可用 `--library-path` 指向该目录。源码与预编译节点混用时，两个来源的绑定在同一处合并，见[§4.1](#link)。

<a name="cache"></a>
### 2.4 缓存与失败语义

[消费者编译键](../../../compiler/scoop/src/snapshot/prepared/model/cache_key.rs)对 direct 和 support 依赖使用语义指纹。原生发布定义还会读取依赖符号所有者和 ODR 对象是否可用，因此单独投影为 `publication` 指纹。Wasm 编译不消费这项原生信息。两端都把完整 `CodeFingerprint` 留在最终链接键中。见[更新判断测试](../../../compiler/scoop/src/cache/key/tests.rs)。

| 现有层次 | 参与更新判断的输入 | 实现边界 |
| --- | --- | --- |
| [Cone 编译](../../../compiler/scoop/src/cache/key.rs) | 本 Cone 的源码、用途、目标、构建配置、选中的 C 输入配置和依赖编译接口 | 依赖部分沿用 [DependencyRecord](../../../compiler/slib/src/manifest/records.rs) 对应的身份、HIR/MIR/LIR 指纹。先核对跨 Cone 模板与优化实际读取的正文，保留相应输入。普通消费者不因依赖的纯链接代码变化而重编 |
| [C/C++ 对象](../../../compiler/toolchain/src/native/objects.rs) | 当前工作单元的翻译单元、头文件依赖、目标 ABI、语言、选项和显式工具选择 | 保持现有缓存粒度。配置变化同时反映到生产者编译键，实际源和头文件变化由已有输入记录传回生产者 |
| [最终链接](../../../compiler/scoop/src/build/executable/key.rs) | 闭包各 Cone 的代码指纹、链接配置、库绑定与搜索目录、实际归档和装载模板 | Wasm 代码指纹覆盖所有实际组装输入，含 [WasmInterface](../../../compiler/lir/src/wasm/members.rs) 中的入口、初始化和布局等链接贡献、Wasm 正文、规范化 C 需求及内嵌对象。链接结果包含配套 JS 与装载配置 |
| [资源部署](../../../compiler/toolchain/src/native_output/resources.rs)与[发布](../../../compiler/linker/src/materialize.rs) | 上一步的结果身份、外部资源、相对部署路径和所需输出 | 字体、图标等独立文件只影响部署。编译期常量仍按编译输入处理。参与生成模块或装载代码的文件仍是链接输入 |

显式 `--cc`、`--cxx` 只参与使用它们的构建步骤，使用请求中已有的信息计算配置键。首次执行时记录实际工具、头文件、库描述文件、归档和会影响库选择的候选路径。命中只判断输入更新与所需结果是否存在，先于源码读取、预处理、SDK 探测、对象提取和链接准备。无需读回命中产物或归档检查内容。

| 单一变化 | 预期工作 |
| --- | --- |
| 只有运行参数、Node 或浏览器不同 | 复用产物，创建新实例 |
| 修改 `hypot.c` 或私有头文件并改变对象代码 | 按现有对象工作单元粒度重建，更新生产者 SLIB 和最终链接。接口及实际编译输入未变的下游不再启动 `scoopc` |
| 仅替换实际链接的 PCRE2 归档 | 重新链接并发布，复用各 Cone 的 SLIB 和 C 对象 |
| 修改可见 C 签名、记录布局或消费方所用模板 | 通过相应接口或正文输入使受影响的编译、调用计划与链接失效 |
| 仅更换外部字体，部署位置不变 | 复用两个模块与装载代码，只更新资源和发布结果 |

[结果记录](../../../compiler/scoop/src/build/executable/record.rs)列出每层必需的文件，目录本身存在不足以代表全部输出。沿用现有锁和临时目录，成功后才替换应用，失败或中断保留上一份成功输出。发布细节见[§4.2](#publish)。

<a name="abi"></a>
## 3. C FFI 如何进入共享 LIR

### 3.1 先统一语义，再按调用边界分类

1. [现有 HIR](../../../compiler/hir-lower/src/ffi.rs) 对 Wasm extern 校验后直接跳过普通分支。把 [wasm_extern](../../../compiler/hir-lower/src/ffi/wasm.rs) 限定到内置 Scoop ABI。C 声明走现成的形参、结果、C-safe、Unsafe、调用模式、`@CLayout`、符号一致性和目标可用性检查。未使用的非法声明照常报错。首批只允许默认 C 命名空间、cdecl 和阶段支持的类型。非空 `lib` 的指定库绑定在能检查提供者前显式拒绝。清单声明的静态库照常解析。
2. 在 lir-lower 合并 [C 类型转换](../../../compiler/lir-lower/src/externs.rs)与[规范化存储](../../../compiler/lir-lower/src/native_abi/c_storage.rs)中重复的 MIR 类型识别。统一处理整数符号、枚举、精确的 Option、数据和代码指针、嵌套函数签名及声明字段。按用途投影出调用需要的类型和跨 Cone 的 `CanonicalCStorageType`、`NativeExternalContract`。使用目标 ID 和目标字段布局，原生符号修饰、TLS 和镜像信息留在原路径。
3. 从[声明签名请求](../../../compiler/lir-lower/src/abi/prepare.rs)和[指针签名请求](../../../compiler/lir-lower/src/abi/plans/dynamic.rs)抽出同一份 C 整签名构造。沿用 [CAbiRequest](../../../compiler/lir/src/abi/planning.rs) 的参数序列、空结果与有值结果。现有 `AbiPlanningValue<S>` 已按目标区分存储，将这个区分延伸到 C 请求里的值 ID，解除对 `NativeAbiStorage` 的固定依赖。声明、函数指针和反向入口使用同一签名分类，保留调用点的调用模式与效果限制。
4. 复用 [CAbiCallPlan](../../../compiler/lir/src/c_call_plan.rs) 的直接调用与存储桥选择、结果适配和桥身份。原生的 [ABI 规划](../../../compiler/codegen/abi-plan/src/c.rs) 继续产生含寄存器和栈分类的 `DirectCSignature`。[Wasm 请求](../../../compiler/lir-lower/src/wasm/calls.rs) 由 [Wasm 规划器](../../../compiler/codegen-wasm/src/abi.rs) 区分内部调用与 C 调用，后者给出物理参数、隐藏地址、结果、临时位置与转换。无需为 Wasm 创建 `NativeValue` 或复制一套签名类型遍历。
5. 共享 `FunctionLowerer` 依源码顺序求值一次，复用局部、投影、借用和正常及异常清理块。[Wasm 调用下降](../../../compiler/lir-lower/src/function/wasm/calls.rs) 消费已绑定的计划。向 [Fragment](../../../compiler/lir/src/wasm/members.rs) 写入带类型的声明或入口引用，跨产物按持久身份和目标符号匹配，局部 arena ID 和源级 FQN 不作跨 Cone 身份。

| 调用 | 执行约定 |
| --- | --- |
| Scoop 函数、闭包、方法 | 原有多分量参数与结果、类型化引用、`call_ref` 和内部异常边 |
| 内置 `scoop_host` 和分配溢出 | 保留已有符号集合与签名。C 库不会逐个注册成宿主入口 |
| C 函数及 C 函数指针 | 默认 WebAssembly C ABI，直接导入或 `call_indirect`。相同的 C 签名在两个方向用同一份物理分类 |
| 浏览器事件 | 通过库提供的 JS/C 适配及已注册的回调进入 Scoop。编译器不知道 Canvas、窗口或控件名 |

### 3.2 物理调用与 C 桥

采用 [WebAssembly Basic C ABI](https://github.com/WebAssembly/tool-conventions/blob/main/BasicCABI.md) 的默认 C 调用约定。通过现有 [Wasm 值投影](../../../compiler/lir-lower/src/wasm/values.rs)和 [LinearLayout / ByteRecord](../../../compiler/lir/src/wasm/linear.rs)取得大小、对齐、字段位置和有效字节。布局计算与调用传递保持独立。例子中的宽度仅适用于本目标。

| 逻辑类型 | 线性存储 | C 调用 |
| --- | --- | --- |
| Unit 结果 | 无 | 空结果，保留调用副作用 |
| Boolean、窄整数 | C bool 为 1 字节，整数按声明 | i32，按符号扩展或零扩展，布尔值规范化。整型 enum 按实际底层类型 |
| Int、UInt、Long、ULong、Float、Double | 4、4、8、8、4、8 字节 | i32、i32、i64、i64、f32、f64 |
| `Ptr<T>`、可空指针 | 4 字节，0 为 None | i32，按无符号偏移解释。C 的 long 和 size_t 为 32 位 |
| `FunPtr<F>`、`GCLeafFunPtr<F>` | 4 字节，0 保留 | i32 表索引，保留 F 和调用模式供类型与调用检查 |
| 多字段 `@CLayout` | 目标字节布局，含内部和尾部 padding | 按值实参复制到独占对齐区，间接结果由调用方提供首个 i32 地址。见[实测记录](INVESTIGATION.md) |

单标量记录按 ABI 对嵌套单一标量、尺寸和对齐的规则分类。禁止把所有 4 或 8 字节记录都折成整数。通用 Scoop tuple、含托管引用的值、可变参数及未定义传递方式的类型在声明处诊断。C 数据布局与 Scoop 内部的多值或字节分块传递不能相互代替。

以 `scoop_regex_compile` 为例，逻辑调用接收指针、Long、UInt，返回一个 24 字节记录。先保存实参求值结果，为本次调用取得 8 字节对齐的结果区，调用 `(i32, i32, i64, i32) → ()`，再按原记录投影读取偏移 0、8、16 的字段。结果不与参数或重入调用共享可写位置。取址快照及异常边复用现有帧清理。只在调用期间需要的空间随该次调用释放，跨挂起地址仍按稳定位置协议处理。

**按需接入 errno。** 普通标量及上述记录直接使用规划的 Wasm 签名。math、regex 和离屏绘制均不要求 `captureErrno`。`scoop.platform` 中的 [`nativeMemoryResize`](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/src/memory/native_memory.scoop) 使用 `captureErrno`。沿用 [CResultAdaptation 与 StorageBridge](../../../compiler/lir-lower/src/externs.rs) 和 [outbound 生成器](../../../compiler/codegen/src/c_bridge/outbound.rs)，复用它在 C 调用前清零、返回后立即保存 errno 再复制结果的语义。外层 `(R, Int)` 只存在于 Scoop。把渲染需要的 C 声明、布局和桥身份从原生 Module 依赖中分出，由 [driver](../../../compiler/driver/src/generated_c.rs) 传入、选用目标编译命令。只在第一个真实使用者接入时做这项拆分。避免为每个 C 函数生成额外封装。

`@GCLeaf` 仍禁止阻塞和回调。普通 C 调用保留其源码效果约束。Wasm 没有 Immix 线程状态切换、原生栈图和 pin 操作。C++ 实现在 C 边界内捕获异常并转换为相应库的错误返回。托管回调的异常出口见[§5.3](#callbacks)，宿主异常、退出、引擎 trap 与 Scoop 异常分别处理。

<a name="pointer-abi"></a>
### 3.3 函数指针的 ABI 在生产 SLIB 时确定

从 B3 起，同一个库可以供纯 Scoop 程序使用，也可以把函数指针交给另一个 Cone 的 C 函数。生产者无法预知最终用途。[现有取址](../../../compiler/lir-lower/src/function/wasm.rs)直接引用 Scoop 正文，[间接调用](../../../compiler/lir-lower/src/function/wasm/calls.rs)沿用内部动态签名，[组装器](../../../compiler/codegen-wasm/src/assembly.rs)再将正文放入表中。只在最终链接时换表无法改变已经发射的参数准备和结果读取。

- **生产时**，所有合法的 `FunPtr<F>` 和 `GCLeafFunPtr<F>` 的取址、存储和间接调用都使用 F 的目标 C ABI，纯 Scoop 库亦同。静态 `::name` 仍受顶层、精确签名和 `@NoGC` 限制。参数、结果和必要转换一致时沿用已有函数。否则由生产者按已绑定的目标和签名生成适配入口，复用[已有静态回调身份](../../../compiler/mir-lower/src/body/static_callbacks.rs)。保留普通直接调用和闭包的内部 ABI。
- **跨 Cone 时**，例如 A 创建返回多字段记录的指针，B 在 Scoop 中间接调用或将其交给 C，两条路径都传入首个结果地址。A 的适配入口调用内部多值函数，再把结果写回该地址。反向接收 C 返回的函数指针也按同一签名准备调用。
- **组装时**，按可达身份选择入口并确定类型编号与相对槽位。表来源和装载时基数见[§5.2](#table)。重链不重做 ABI 规划，不重新下降生产者正文。这次变更同步更新受影响的 Wasm 成员格式并重建相关库。

## 4. 最终链接与交付

<a name="link"></a>
### 4.1 只做一次定义选择和一次 C 链接

[源码构建](../../../compiler/scoop/src/build/executable.rs)、[scoop link](../../../compiler/scoop/src/artifact_link.rs) 和 [scoop-link](../../../compiler/linker/src/artifacts.rs) 目前都调用 `link_wasm`。扩展这一入口，传递目标、已解析 SLIB、显式静态库绑定、搜索目录、懒解析的 C 工具配置与输出位置。

1. `read_wasm_program` 复用依赖优先的图读取。把[现有声明合并](../../../compiler/linker/src/program/native/declarations.rs)中与目标无关的部分提取出来，按目标符号比较逻辑库、种类、约定与投影后的完整 C 签名。保留来源和首个不同字段。两个参数都降成 i32 不能证明指针和整数声明兼容。未使用的冲突按现有语言规则处理。
2. 在 [assembly::select](../../../compiler/codegen-wasm/src/assembly/selection.rs) 已有的 Strong／ODR 选择、启动根和可达遍历中收集 C 调用、取址、桥及必要的支持函数。保留原有动态分派、eager 初始化和测试入口。声明检查覆盖整个闭包，导入和导出只来自被保留的引用。链接器不再单独遍历 MIR 或实现第二套可达性。
3. [组装器](../../../compiler/codegen-wasm/src/assembly.rs)返回 GC 模块和实际需要的 C 入口、类型及装载参数。函数编号统一计入 `scoop_host` 与 C 导入，分别处理 memory、table 和 global 的索引空间。B2 开始给出固定区尺寸，B3 开始给出所需表项数。稳定排序只决定相对位置，运行时基址来自当前实例。
4. 无外部 C 根时直接发布纯模块。只在 Scoop 中取址和调用静态函数不引入 C 模块。有外部根时，按闭包内的库需求合并显式文件与搜索目录，按闭包的 `cxx` 要求选择 emcc 或 em++，一次完成 C 最终链接。即使根 Cone 只有 Scoop 源，也能使用依赖要求的 C++ 运行库。
5. 根据 SDK 的公开导出约定，将实际的 Wasm 函数导出绑定到 GC 模块的 C 导入。禁止按 JS 胶水中的内部变量名、压缩名称或函数编号猜符号。产物生成时核对必需导出与物理类型，错误指出来源和预期签名。SDK 管理自己的 JS 依赖。`--dump-plan` 显示库绑定、直接入口、调用约定、实际驱动和输出布局。

**静态库绑定的共用逻辑。** 把 [ProgramInputs](../../../compiler/linker/src/program.rs) 中按逻辑名筛选描述文件、记录观察路径的逻辑和 [bind_outputs](../../../compiler/linker/src/native_input/produced.rs) 中显式文件、种类及冲突处理提取共用。优先采用源码构建给出的显式绑定，通过搜索目录中的描述文件补充剩余需求。相同绑定只保留一次，同一优先级的不同绑定报告双方来源。没有显式文件时按目标搜索，SDK 负责系统库。原生机器对象解码、动态库、平台别名和 runtime 留在原生链接器。[清单](../../../compiler/manifest/src/native/libraries.rs) 当前产生 `Independent` 需求并按身份去重，沿用该语义，不假定清单声明顺序，不新增分组语法。

**按需提取对象。** 把可达的 C 符号和本阶段必需的支持函数列为链接根及必需导出。Cone 内嵌的翻译单元按归档语义交给 [wasm-ld](https://lld.llvm.org/WebAssembly.html)，第三方 `.a` 保持归档。优先验证驱动能原样传递 `--start-lib` / `--end-lib` 和对象顺序。如果 SDK 无法保证该行为，改用有索引的临时静态库。实施时选定一种有效方式。两者都不改变 SLIB 的逐对象存储。

[静态构造实验](INVESTIGATION.md#lazy-objects)表明，直接传递全部 `.o` 再做段回收仍会运行未引用对象的构造函数。由 wasm-ld 处理传递引用、成员提取、重定位和未解析符号。只运行已提取对象的静态构造，每实例一次。不承诺清除同一已提取对象内的构造副作用，也不支持靠无引用的构造函数引入库。避免全量导出、全库强制引入或任意未解析符号转成 JS 导入。

例子中只调用 Float hypot 的根会保留 `scoop_math_hypot_float`。它调用的 `hypotf` 由 C 链接器和 libm 处理。只使用同一 Cone 的纯 Scoop 整数功能时，没有可达 C 引用便无需链接 C 模块。若从源构建该库，生产 SLIB 仍须按清单编译其 C 对象。这两处的工具需求不同。

<a name="publish"></a>
### 4.2 应用目录与宿主

纯 Scoop 保持 `<name>.wasm`。混合程序默认生成 `<name>.web/`，Node 和浏览器读取相同目录。显式 `-o` 指定该次产物的准确路径。结果类型由链接选择决定，JSON 报告区分文件与目录并给出实际入口。已有普通文件和目录类型冲突时报告错误，不把现有项目目录当成可整目录覆盖的应用输出。只构建 SLIB 时维持 `.slib` 和 `.native` 的含义。

| 目录成员 | 责任 |
| --- | --- |
| `app.wasm` | Scoop GC 模块，保留 `scoop_main`、类型、初始化、异常和宿主导入 |
| `native.wasm`、`native.mjs` | Emscripten 一次最终链接生成的 C/C++ 模块与[实例工厂](https://emscripten.org/docs/compiling/Modularized-Output.html)，使用无 main 的库式启动 |
| `app.mjs` | Scoop 提供的装载入口，按相对 URL 定位资源，返回运行结果或可关闭的实例。记录本次链接计算出的区间尺寸与表项数 |
| `resources.json` 与应用资源 | `--web-resource FILE` 可重复，按文件基名部署，启动时读取列表与字节。字体、图标由应用选择。HTML 是示例或应用模板的职责 |

**链接结果。** 缓存使用固定相对名。扩展 [ProgramLinkOutput](../../../compiler/linker/src/link.rs)、[构建记录](../../../compiler/scoop/src/build/executable/record.rs)、CLI 报告和测试运行器，统一传递产物种类、入口和必需文件列表。[默认输出名](../../../compiler/scoop/src/build.rs)延迟到结果类型已知时确定。混合程序的链接结果覆盖`app.wasm`、`native.wasm`、`native.mjs`、`app.mjs` 及其装载配置，显式输出路径只参与必要的发布。

**应用发布。** [源码构建](../../../compiler/scoop/src/build.rs)与两个独立链接入口复用资源部署的路径映射、冲突诊断和更新判断。将缓存中的链接结果与当前资源在临时目录内组合，使用已有输出锁和目录替换，一次发布完整应用。资源不得覆盖模块或入口。仅改外部字体时可直接从已命中的链接结果重新发布，无需读取 SLIB、调用 emcc 或再次组装 GC 模块。运行和测试使用包含本次资源的入口。

宿主装载模块使用 [Module.instantiateWasm](https://emscripten.org/docs/api_reference/module.html#Module.instantiateWasm) 等公开接口取得本次实例，避免进程全局的默认 Module。浏览器用相对 URL 和正确的 `application/wasm`，Node 使用文件路径。两边共用 [host.mjs](../../../runtime/wasm/host.mjs) 的参数、输出、测试事件、退出与错误处理。保留纯模块的同步调用。应用目录先异步加载 ESM 与两个 Wasm 模块，准备完成后才调用同步入口。JS 如需读写 i64 使用 BigInt，常规 Wasm 到 Wasm 调用直接传 i64。

单模块可以后续用 Binaryen 合并，前提是能证明减少了传输或启动开销且保留源位置。默认方案不做二进制拼接、不靠 WAT 文本替换、不要求 Binaryen 合并步骤。WAT 用于核对链接结果。优先通过 `wasm-tools print` 检查两个模块的对应关系。

## 5. 同一应用中的内存、表和生命周期

<a name="memory"></a>
### 5.1 线性地址

纯模块始终使用[现有分配器](../../../compiler/codegen-wasm/src/assembly/linear.rs)。B1 的 math 只跨模块传标量，两个模块各自管理内存，参数、输出、借用和诊断仍访问 Scoop 模块的内存。此时不允许跨模块传数据指针，也不需要重定位取址栈。

**B2 先统一混合程序的地址空间，再开放指针和记录。** 每个混合应用实例使用同一块非共享 memory32，由 Emscripten 模块创建，GC 模块导入并可原样导出。包括 math 在内的所有混合程序一次切换，移除 B1 的临时装载方式，无需模式开关。不同应用实例不共享堆、内存、表或全局状态。以下布局从 B2 开始适用。

选择**在 C 运行库初始化后，为 Scoop 申请一块长期保留的对齐区域**。测量样例里曾把 C 静态段起点写成 131072。该值随程序变化，且 [GLOBAL_BASE 在栈优先布局下被忽略](https://emscripten.org/docs/tools_reference/settings_reference.html#global-base)。使用独立区域能让两种优化配置沿用同一初始化顺序。

1. 组装时沿用 [Statics](../../../compiler/codegen-wasm/src/assembly/statics.rs) 和[诊断数据布局](../../../compiler/codegen-wasm/src/assembly/host.rs)计算相对偏移与最大对齐。固定区域含当前第一页的临时栈、静态字节、初始化路径和诊断数据。以全部实际数据结束位置确定大小。保持 0 为空地址，检查加法、对齐和 memory32 范围。
2. 工厂调用同一 C 分配器取得对齐块，传入不可变 i32 基址。栈顶和下界判断在相对坐标中完成，形成公开地址时加基址一次。静态数据用被动段和 `memory.init` 在用户初始化前放入目标区间。取址、诊断输出和初始化路径游标统一处理偏移，不能混用绝对地址和初始化状态码。纯模块基址为零，保持现有编码。
3. `ReserveLinear / ReleaseLinear` 在混合程序中绑定到同一分配器的窄接口。尺寸参数保持 i64，验证后才转为 size_t，满足至少 16 字节对齐，零长度也有独立非零地址。释放原分配指针。任何扩容都由同一个运行库管理。禁止两个分配器从各自的“堆尾”独立增长。
4. 保留 `withUtf8Bytes` 和数组借用既有协议。嵌套借用同一对象共享偏移，可变别名即时可见，最外层正常或异常退出提交一次。借用不能逃逸。稳定协程区间沿用实际离开作用域时释放的规则。C 自有缓冲区按库约定复制、释放。任何 JS 视图在可能的 [memory.grow](https://developer.mozilla.org/en-US/docs/WebAssembly/Reference/JavaScript_interface/Memory/grow) 或重入之后重取。
5. 区分超出语言可表示范围、库返回的分配失败和引擎资源耗尽。目标分配器应允许可恢复的分配失败返回空指针，PCRE2 适配层将其映射为 `RegexMatchException`，其中 `kind` 为 `RegexFailureKind.Memory`。装载时申请固定区失败则销毁半初始化实例，不执行用户代码。

引入基址全局量会改变模块索引。[帧控制](../../../compiler/codegen-wasm/src/body/control.rs)、[局部地址](../../../compiler/codegen-wasm/src/body/frames.rs)和组装器目前使用固定的全局量 0 表示栈顶。应将这类操作保留为可重定位的成员引用，由最终组装统一解析。相同原则适用于函数指针表与内部派发表。否则先编好的纯 Scoop 库被混合程序重链时会访问错误的全局量或表。

<a name="table"></a>
### 5.2 C 函数表与静态入口

B3 使用[§3.3](#pointer-abi)已经确定的 C ABI 入口。[同签名误调反例](INVESTIGATION.md#table)表明，槽宽度和签名一致仍可能调用到错误函数。纯程序使用自身的静态函数表。混合程序需要跨 C 边界传函数指针时，导入 C 端的 `__indirect_function_table`，保留空槽 0 和已有 C 表项。按本次选中的 Scoop 可取址入口数 N 一次扩表，旧长度作为不可变的起始编号。活动元素段从该编号安装入口。`Fragment::FunctionAddress` 只加一次基数。只接收 C 槽时可有 N = 0。增长失败在启动时报告。Scoop 内部类型化分派表及闭包不参加编号。

[NativeTextLayout](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics.text/src/native/layout.scoop) 的 hit、caret、boxes 等查询和嵌套 visitor 仍受禁止进入 Scoop 的合同约束。B4 的图形和排版可直接消费这些 C 函数指针，无需先开放带捕获的回调。

<a name="callbacks"></a>
### 5.3 托管回调的 MIR 与存储边界

B5 接入窗口、编辑器使用的 [ForeignCallback](../../../sysroot/src/scoop.core/src/foreign_callback.scoop)。现有 [MIR 适配器参数](../../../compiler/mir-lower/src/body/callbacks/adapter/storage.rs)包含 `Ptr<Throwable>`，[失败块](../../../compiler/mir-lower/src/body/callbacks/adapter.rs)通过该地址写回异常。Wasm GC 引用不能存入线性内存，必须在生成适配器时拆开调用语义和结果存储。

| 阶段 | 复用与变更 |
| --- | --- |
| HIR、[MIR 注册与适配](../../../compiler/mir-lower/src/body/callbacks.rs) | 保留具体化签名、上下文参数位置、模式、状态和注册身份。共享适配器生成逻辑，按注册快照创建任务、切换 Context、调用普通闭包、捕获首个异常并在正常或异常出口恢复外层 Context |
| MIR 到 LIR | 在适配器实参来源、成功结果与异常交接处区分存储。原生保留现有五参数存储桥和异常输出槽。Wasm 让闭包、快照和失败的 Throwable 始终以托管引用传递，失败块写入注册项的引擎引用字段，只有 C 可表示的参数、结果及上下文地址进入线性内存 |
| [入口规划](../../../compiler/lir-lower/src/callbacks.rs)和运行时 | 沿用按确切签名指纹和上下文参数位置复用入口的规则。原生保留线程和 GC 协议。Wasm 入口按 C 计划读写实参和结果，经实例内上下文定位注册项。同签名的两个闭包可以共享入口，各自持有状态 |

C API 分别接收函数和上下文。上下文是指向实例内小块的地址，块内只放定位注册项的整数。注册项由引擎可见的引用槽保活。沿用 [语言规范 §14.3](../../specs/SCOOP-SPEC.md) 的 retain、release、Reusable 和 OneShot 语义。普通复制不增加所有权。先停止投递，活动调用退出且最后一份所有权释放后才清空引用、释放上下文。关闭期间忽略迟到的浏览器事件，外部调用者在注销后不得再使用指针。

未被用户代码捕获的 Scoop 异常由适配器保存，按 C 签名返回全零值。同步调用者在 C 返回后查询失败并报告或重抛。编辑器的[偏移映射](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/src/text/editor/semantic_document.scoop)在闭包内主动捕获异常、返回接口约定的 −1，再在外层恢复原异常。两种失败路径分开验收。浏览器主动投递事件时由下节的事件入口负责观察失败。

<a name="lifecycle"></a>
### 5.4 一次初始化、事件投递与关闭

1. **准备。** 可以缓存 `WebAssembly.Module`，每次运行新建实例。按实际需要预装字体等资源。Emscripten 工厂建立 C 模块、内存、表和系统导入，执行已链接的构造函数一次。构造阶段禁止进入尚未就绪的 Scoop，装载层不重复调用构造函数。
2. **启动。** 从 B2 起为混合程序申请 Scoop 固定区，从 B3 起按需预留函数表槽。绑定实际 C 导出和 `scoop_host`，实例化 GC 模块并完成数据初始化。沿用 [Startup](../../../compiler/codegen-wasm/src/assembly/startup.rs) 初始化依赖并调用一次用户入口。初始化失败按已取得资源逆序清理。
3. **挂载。** 命令行与普通测试在入口完成时结束。Web 版 `runUiApplication` 将应用、UiHost、窗口、订阅和回调交给本次挂载的实例持有。`scoop_main` 返回后交还浏览器事件循环。[装载入口](../../../runtime/wasm/app.mjs)的默认函数接受 `{ canvas, argv, write }`。未挂载时返回数值退出码。挂载成功时返回 `{ close, done }`。`close()` 请求结束，`done` 以退出码完成或以错误拒绝。首轮窗口通知在入口返回后投递。
4. **投递。** [宿主](../../../runtime/wasm/host.mjs)对启动和后续事件共用输出、退出码与异常边界。DOM、帧与异步完成只调用已注册的入口，恢复注册时的 Context，返回或抛出后恢复外层 Context。C 返回后由事件入口检查本次投递是否失败，交给已有窗口与 UI 错误处理。无人处理的异常交给宿主错误出口并停止投递。显式退出保留退出码，宿主异常和引擎 trap 分别报告，不重新执行 `scoop_main`。
5. **关闭。** 先阻止新事件，撤销监听，取消帧与异步订阅。回调内请求关闭时推迟到活动调用退出再完成清理。依次关闭组件根、Surface、渲染及窗口资源，撤销剩余注册、释放固定区并丢弃实例。重复关闭无害。若引擎 trap、显式退出或宿主异常已中断 Wasm 激活，宿主撤销外部事件并释放固定区，丢弃实例，不再次进入中断的 Scoop 栈。正常关闭和被回调桥捕获的语言异常都先走窗口清理。引擎 GC 只负责托管引用，不依赖 JS 终结器调用 C 析构。

## 6. 三个实际使用者

### 6.1 math

复用[数学库](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.math)现有外部声明、`native/hypot.c`、纯 Scoop 算法和测试。在清单加入目标，按 `env = "wasmgc"` 选取需要的 libm 和已验证的 fused 测试。当前只按 Darwin、iOS、Linux、HMOS 选择 m。该库由目标 SDK 提供，避免搜索宿主的 libm。编译器不内建 50 个函数名，也不将调用替换为 JS Math。

首个验收程序从命令行参数得到 3 和 4，分别调用 Float 和 Double 重载、带整数指数的函数以及纯 Scoop 运算。打印 `5.0` 并返回 5。再用[数学库规范](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-MATH-SPEC.md)规定的边界测试检验舍入和特殊值。保留原生专用强制回收测试，Wasm 共用数值及对象存活的普通断言。

### 6.2 regex

[正则库](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.regex)现有 12 个外部函数、3 个 C 文件和 5 种按值返回的记录覆盖第二阶段。使用 [PCRE2](https://www.pcre.org/current/doc/html/pcre2build.html) 10.49、8 位 Unicode、静态链接、构建时关闭 JIT。保留 PCRE2 语法、UCP、UTF-8、换行、组、模板与错误规则。沿用[正则规范](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-REGEX-SPEC.md)，不切换到浏览器正则引擎。

- 模式、输入和替换串经 `withUtf8Bytes` 传偏移与显式长度。Scoop 索引为 Long Unicode 标量，PCRE2 偏移以字节计。适配层在转为 `PCRE2_SIZE` 前检查非负、位置和表示范围。保留 `PCRE2_UNSET`、`PCRE2_ZERO_TERMINATED` 的特殊含义。扩容和加法同时受 size_t 和返回 Long 的范围约束。
- 现有 `uint64_t` 模式与 match-data 句柄继续对应 ULong。仅经过 `uintptr_t` 与 C 指针转换。记录中的真实指针和可空结果指针占 4 字节。普通结果复制进 Scoop 后即可释放 C 内存。[实验表](INVESTIGATION.md)列出各字段布局和物理签名。
- 构造先取得编译结果并复制名字表，失败路径释放已取得的 code。将所有权收敛到一个小型目标选源的持有者。原生保留 `release` 兜底，Wasm 要求 `close/use/finally`。关闭先摘除句柄再释放，重复关闭无害。不得静默忽略通用 `release` 块。Wasm 上遗漏 close 的 C 资源可能一直保留到实例销毁。
- 匹配数据按次创建和释放，迭代器只保留 Scoop 状态。替换缓冲区复制后在 finally 释放。重用 `pcre2_next_match` 和现有 byte↔scalar 转换。回调替换在本次匹配及借用退出后执行普通 Scoop lambda，允许重入和异常，无需外部回调能力。同步匹配仍会占用所在事件线程，首版不承诺抢占或超时。

### 6.3 从平台依赖到真实 UI

[UI 清单](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/Cone.toml)依赖 math、platform、charset、graphics、graphics.text、window 和 surface。regex 是 C 互操作的验证顺序，**无需把它加入 UI 的生产依赖**。只选中 C++ 文件仍会遗漏当前受 OS 条件限制的共享 Scoop 目录。

| 模块 | 复用 | Web 端需要落实 |
| --- | --- | --- |
| `scoop.platform` | 单调时间接口、线程归属检查 | 按目标选择资源、归属、时钟、目标描述与词法路径。为图形提供实例所有者，为 Surface 提供单调时钟。隔离阻塞线程、桌面文件系统和原生 `release` |
| `scoop.text.backend`、`scoop.charset` | Unicode 表、字素分段和大小写折叠 | 先按目标选入 [graphemeBoundaries 与 unicodeCasefold](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/src/unicode.scoop) 及其纯 Scoop 依赖。流式转换和 `NativeByteBuffer` 按实际调用另行接入 |
| `scoop.graphics`、`scoop.graphics.text` | Skia 公共 C++、路径补丁、绘制、段落、字形与命中 | Web 字体管理器，显式字体字节、回退和资源释放。只在有平台实现时暴露按路径或系统字体发现。先用 CPU Raster |
| `scoop.window` | 窗口事件、焦点、快捷键、文本输入、ApplicationHandler 与代理投递 | 一个 canvas 对应一个逻辑窗口。处理 CSS 尺寸、DPR、坐标、指针捕获、键盘和窗口关闭。状态更新交回主事件循环 |
| `scoop.surface` | SurfaceHost、SurfaceContent.paint、帧完成、输入命中和失效合并 | 首版按需调用 [requestAnimationFrame](https://developer.mozilla.org/en-US/docs/Web/API/Window/requestAnimationFrame)，从 Raster 复制到 Canvas 2D。静止时停止绘制，尺寸变化重建像素后备 |
| `scoop.ui` | [UiHost](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/src/host/host.scoop)、attach、State、布局、订阅、编辑与语义 | 采用已有外部宿主管理场景的挂载方式。为浏览器选入 UI 集成、输入和关闭实现。避免拉入桌面系统菜单、原生窗口装饰和阻塞主循环 |
| `scoop.ui.component` 及外观 | 组件、样式、图标与示例状态 | 复用离屏阶段的 graphics.svg，补齐 icons.lucide、ui.style、Material 等依赖，用现有组件示例验收 |

**帧与坐标。** 页面给 canvas 设置明确的 CSS 尺寸。窗口按内容区发布逻辑大小和输入位置。物理分辨率为各轴逻辑长乘 DPR 后向上取整。Surface 只在物理尺寸或 DPR 变化时替换 `RasterSurface` 与像素缓冲区。DPR 作为渲染目标比例传给 Skia，命中区域、语义节点和光标位置保持逻辑坐标。各帧从当前线性内存取得 RGBA8 视图，调用 `putImageData`，呈现完成后才发布场景。位图大小为零或页面隐藏时暂停。

**调用栈。** 组件布局和绘制叠加多层闭包与展开后的值类型。给每个临时值独占一个 Wasm 局部槽会使实际 UI 在 Chrome 上耗尽调用栈。原生根规划与 Wasm 发射共用 [LIR 活跃性](../../../compiler/lir/src/dataflow/liveness.rs)，按控制流和异常边计算块的入口和出口。只有分量序列完全相同、活跃区间不相交的值才能[复用槽](../../../compiler/codegen-wasm/src/body/intervals.rs)。参数、取址后的线性存储和指令发射所需的临时槽独立管理。这项优化不需要在浏览器端做二次编译或修改 WAT。

**常驻入口。** 沿用 [runUiApplication](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/platform/desktop/application.scoop) 的组件工厂和字体参数。桌面入口通过 `UiHost.use` 包住阻塞的 [ApplicationOwner.run](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/src/owner/application_owner.scoop)，退出时在 finally 中撤销回调。Web 版将安装、事件处理和拆除分开，按[§5.4](#lifecycle)延长持有时间。沿用 [UI 场景合同](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-UI-SPEC.md)中的挂载、反挂载和错误顺序。

**事件通路。** 浏览器绑定由 window 的目标适配提供。JS 监听器把事件编码为短期 C 参数，经同一函数表和回调上下文进入 ApplicationHandler，再交给 Surface 和 UiHost。Surface 将按键路由的 `preventDefault` 与 `consume` 结果传回窗口，同步取消浏览器相应的默认动作。指针按下时由应用选择焦点，避免默认操作把焦点从 DOM 编辑器移回画布。其他更新沿用已有排队与重入规则。事件携带的字节在返回前复制，异步结果后续独立投递。需要时恢复原有 continuation 并遵守取消。关闭后完成的异步请求不能触发新帧。

**文本和辅助功能。** 输入法使用真实 DOM 编辑元素，处理 composition、[beforeinput](https://developer.mozilla.org/en-US/docs/Web/API/Element/beforeinput_event)、input、选区、焦点与剪贴板。沿用文字层的 UTF-8 字节与 UTF-16 偏移映射，区分字素边界。将 UI 语义树投影为可聚焦、有名称和操作的 DOM 节点，沿用同一份布局与事件派发。真实编辑器持有已提交的文本和标记范围。活动的 textarea 以连接、快照版本和操作序号区分输入，组合结束时合并紧随的重复通知。剪贴板事件直接使用本次 DataTransfer。菜单异步读取只在原编辑器、菜单和实例仍有效时交付，拒绝时通过画布的 `scoopclipboarderror` 事件报告。静态文字进入段落正文，按钮和复选框通过同一语义提供者执行操作。

**完成标准。** [自绘 Counter](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui/examples/custom)运行完整组件树，再验证[标准组件状态示例](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui.component/examples/state)与中文编辑。JS 允许负责宿主和显示，计数器状态、布局、命中、重绘与资源生命周期必须来自真实 Scoop 实现。

## 7. 本轮范围之外

完整 charset 流式转换、`NativeByteBuffer` 和 `captureErrno` 不作为 B1～B6 的通过条件。首次有选中的库需要它们时，再按 §3.2 复用存储桥并补齐平台实现。

普通 wasm32、wasm64、WASI、组件模型、线程与跨线程共享内存、任意 JS 互操作、动态链接、通用回收钩子均不阻塞上述目标。GPU、Worker、JSPI、单模块优化、完整 DWARF、开发服务器和热刷新按实际测量或应用需求另行决定。发布前优先保证调试构建有可读的函数名、可定位的编译及装载错误、最小浏览器示例和可重链的工具链。
