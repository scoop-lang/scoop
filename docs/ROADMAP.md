# Scoop 实现路线图

Scoop 尚未发布首个版本。语言、库和工具随主线一起演进。开发按纵向功能推进，每项能力从源码写法贯通到产物消费、链接与执行。公开行为、运行时边界及编译阶段的输入输出分别由三份规范定义。[语言规范](specs/SCOOP-SPEC.md) · [运行时规范](specs/SCOOP-RUNTIME-SPEC.md) · [编译器与产物规范](specs/SCOOP-IMPL-SPEC.md)

## 当前能力

| 领域 | 已有能力与维护入口 |
| --- | --- |
| 语言与编译 | 类型检查、值类型、模式匹配、泛型单态化、协程、异常、C FFI。编译器支持多 Cone 工程和跨产物链接。[语言规范](specs/SCOOP-SPEC.md) · [编译器与产物规范](specs/SCOOP-IMPL-SPEC.md) |
| 运行时 | 分代 Immix、精确栈根、线程协作、异常与原生栈，以及 runtime image 注册。[运行时规范](specs/SCOOP-RUNTIME-SPEC.md) · [实现入口](../runtime/README.md) |
| 系统库 | core 与 std 提供类型、容器和编码协议。平台、异步 I/O、网络及图形系统以独立 Cone 交付。各库规范列出公开合同与平台条件。[系统库源码](../sysroot/src/) · [领域规范](specs/) |
| 开发工具 | 构建、包管理、测试、格式化、文档生成、LSP、编辑器和原生调试工具可从安装包使用。[包管理规范](specs/SCOOP-PACKAGE-SPEC.md) · [编辑器工具](../tooling/README.md) · [调试交付范围](debugging/IMPLEMENTATION.md) |
| 目标与发行 | 编译器登记了 macOS、iOS、Linux 和 Windows 目标。Linux 支持 x86_64 和 ARM64。ARM64 的 GNU 宿主可构建 GNU 与 musl 程序，GNU 目标另有桌面库。[Linux ARM64 验收](linux-arm64/VALIDATION.md) · [目标合同](specs/SCOOP-IMPL-SPEC.md) · [发行配置](../scripts/release.toml) · [构建与验证](../scripts/README.md) |

## 后续工作

- 编译器性能优先处理真实工程中耗时或内存占用最大的阶段。冷编译、缓存命中和最终链接分别测量。[编译性能记录与后续优先级](compiler-performance/PROGRESS.md)
- 程序执行性能按工作负载比较，GC、代码生成和内置库的改动分别保留正确性覆盖。[基准入口](../benchmark/README.md) · [已启用的优化](program-performance/ENABLED-OPTIMIZATIONS.md)
- 编辑器、调试器、桌面及控件库分别记录其功能边界。DataGrid 在独立仓库实施，各平台的实际支持与验收以所属文档为准。[语言服务](language-service/PROGRESS.md) · [桌面与控件规范](specs/SCOOP-UI-COMPONENT-SPEC.md) · [DataGrid 设计](ui/data-grid/DESIGN.md)
- iOS Gallery 与新建应用在 macOS 上使用 `scoop ios` 生成 Xcode 工程。开发者可从共享 scheme 运行，也可在终端构建、安装并启动模拟器或真机应用。[工具用法](../tooling/scoop-ios/README.md) · [工具设计](scoop-ios/DESIGN.md) · [Gallery 示例](../sysroot/src/scoop.ui.component/examples/shadcn/README.md) · [iOS 移植方案](ui/IOS-PORT.md)
- 鸿蒙 ARM64 模拟器已通过动态原生程序、GC、异常、C ABI 与 core 的定向实验；普通 HAP 也已显示现有 Skia 图形与中文排版，验证触摸和前后台恢复。正式 OHOS target 与完整 UI 后端尚未实现，边界见 [鸿蒙运行验证](harmonyos/VALIDATION.md) 和 [UI 移植验证](harmonyos/UI-PORT.md)。
- 鸿蒙正式 `aarch64-unknown-linux-ohos` target 和 core / std / test 已实现，macOS 上通过 ARM64 模拟器的原生产物与最小 HAP 验证；`scoop-hmos` 首模板连接 ArkTS / NAPI 外壳和 Scoop 动态库。各宿主公共目标资源交付、Linux / Windows HAP 验收及其余非 UI base 继续推进，Scoop UI 适配留后续。[执行方案](harmonyos/EXECUTION-PLAN.md) · [target 与基础库清单](harmonyos/TARGET-PLAN.md)
- 仍待实施或明确的工作集中记录在[待办清单](TODO.md)。

首次发布前的代码审查记录了编译阶段的数据所有权、错误诊断、系统库查找成本与 fixture 的维护边界。[首次发布前代码审查](RELEASE-REVIEW.md)

## 历史记录

M1 至 M62 的设计、阶段验收、实验数据、原完整路线图、已完成的 JSON 库调研及 Windows／原生调试的历史进度与验收保存在相邻的 `../scoop-doc-archive/docs/`。历史版本也可从 Git 查阅。仍在使用的生成器协议和 JSON 消息定义保留在当前仓库。[归档时的文档目录](https://github.com/scoop-lang/scoop/tree/aa937c52e02120837e78c9a0c8b9572fd318e3a1/docs) · [生成器协议](generator-protocol/PROTOCOL.md)
