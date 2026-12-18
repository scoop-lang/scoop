# Wasm GC 与 C/C++ 互操作验收

[设计](DESIGN.md) · [计划](IMPLEMENTATION-PLAN.md) · [可行性实验](INVESTIGATION.md)

## B1　scoop.math

2026-12-18 在 Apple Silicon 上以本地构建的配套工具、目标系统库、Emscripten 7.0.5、Node 26.15.0、Chrome 159 和 wasm-tools 1.264.0 验证。基础库分支提交 `7b721cd`。使用临时 `SCOOP_HOME`，以 `scoop pm publish --registry local` 写入 std 0.1.0 与 math 0.1.4。离线消费使用 `[registry] default = "local"`，无源码覆盖。公共 registry 尚未发布。

- math 的 release 测试 40 项和 consumer 测试 2 项通过。源码包列有 `native/hypot.c`。完整测试程序有 50 个 C 导入。
- 独立应用用命令行参数个数计算 `hypot(3f, 4f)`。直接运行及复用相同 SLIB 的两种重链在 Node 和本机 Chrome 的 HTTP 子目录各运行两实例，均输出 `5.0` 并返回 5。应用 WAT 只导入 `scoop_math_hypot_float`。
- [混合构建用例](../../../tests/wasm/interop/fixture.toml)验证显式驱动、根检查与依赖生产、冷/热运行、跨翻译单元引用、未用构造、两个独立重链命令和去除 C 调用后的单模块输出。[原生用例](../../../tests/fixtures/driver/native-implementation/fixture.toml)共用源码。两端改变 C 正文及私有头后均仅重编生产者，根 SLIB 不变，链接结果和进程输出更新。
- 开发环境的复现命令见[工具说明](../../../scripts/README.md#wasm-gc-开发环境)。自动化浏览器跨引擎、公开发布与独立安装复验另行记录。

## B2　scoop.regex

在同一环境使用基础库分支 `4e1372e`，通过独立本地 registry 安装 std 0.1.0、math 与 regex 0.1.4。先检查再离线构建，随目标归档提供禁用 JIT、启用 Unicode 的 PCRE2-8。公共发布作业需要选择含 Wasm 目标及配套脚本的 Scoop 版本，尚未执行远端发布。

- Wasm 和原生各通过 19 项库测试。consumer 分别通过 2 项和含多线程用例在内的 3 项。长度和增长边界分别用 emcc 与 Apple Clang 严格编译并运行。
- math 与 regex 组合应用和两个独立重链结果都在 Node、Chrome 中各运行两个实例。hypot 得到 5.0，含 NUL 的输入中命中「中」的标量区间 [2,3)，可选捕获未参与。扩容后的替换长 306 字节，错误模式的标量偏移为 2。
- [记录 ABI](../../../tests/wasm/records/fixture.toml) 验证按值副本、嵌套记录、单字段浮点、窄整数、布尔、嵌套借用、内存增长后取址及异常清理。[归档更新](../../../tests/wasm/archives/fixture.toml) 仅替换静态库，输出由 41 变为 42，根 SLIB 指纹不变，未调用 scoopc。

## B3　C++ 与函数指针

- [跨 Cone 专测](../../../tests/wasm/pointers/fixture.toml) 先构建纯 Scoop 程序，随后用相同的提供者 SLIB 构建混合程序。后者只编译 C++ 库和应用。多字段记录的静态入口、C 返回的入口及记录字段的函数指针均能往返。只接收 C 槽的程序同样通过。
- Node 和 Chrome 各开两个混合实例。每次构造计数保持 1，未选对象对缺失函数的引用未参与链接。C 槽、Scoop 槽与再次使用的 C 槽依次返回 −38、42、−38。C++ 在边界内捕获异常并返回 −7。原生 FFI 等回归共 17 组通过。
- 基础库分支 `d8bf508` 以 0.1.4 在本地 registry 暂存 platform、text.backend 与 charset。Wasm 定向测试覆盖单调读数、线程归属、完整大小写映射及组合字素标量边界。原生端在本地源码工作区运行，分别通过 140、7 和 36 项测试。

## B4　Skia 离屏图形

- 基础库 `a8309f4`、UI 库 `4b5b4f0`。由 graphics 单独携带 28 MiB 的 Wasm Skia 静态归档，graphics.text 和 graphics.svg 共用它。Wasm 图形、文字、SVG 测试分别通过 32、26、14 项，含原生布局命中和带函数指针的选区 visitor。Apple Silicon 相应测试分别通过 104、68、16 项。
- [离屏程序](https://github.com/scoop-lang/scoop-ui/tree/codex/wasmgc-web/examples/wasm-graphics)从本地 registry 离线消费 std、math、platform 和三个图形包。Node、Chrome HTTP 子目录各开两个实例。两帧中 `Scoop 是` 的末尾字节偏移为 9，选区有一个矩形，红色圆心的绿通道为 0，色块从黑变白。在额外的本地测试中，两帧间创建并关闭 4096 × 4096 的 RasterSurface，原布局及第二帧仍可正常读取。
- 此程序 GC 模块约 152 KiB，C++ 模块 5.3 MiB，两个 JS 文件合计约 72 KiB，原始字体约 43 KiB。仅将 Roboto 替换为 Variable 后，文字区统计由 80640 变为 48918，JS、两个 Wasm 及资源列表逐字节相同，无编译和链接子进程。[混合构建](../../../tests/wasm/interop/fixture.toml)覆盖两种重链命令与资源增删改。链接器单测覆盖重名、复制失败保留旧输出和恢复发布。

## B5.1　托管回调

- 两个目标重建系统库后通过 HIR 的 25 项协议测试、原生 MIR 适配器单测以及本机适用的 51 组回调相关 fixture。Wasm 专测 5 组、23 个进程通过。
- [托管回调](../../../tests/wasm/callbacks/fixture.toml)在纯程序中反复建立并释放 100 次 Unit 回调。混合程序在 Node 和 Chrome 各开两实例，均得到 41、−1 和 done。覆盖同一入口的独立闭包、注册快照、重入和退出后的 Context、OneShot 观察者、活动中释放、首次失败与应用主动返回 −1、非首位 context 及 C 记录的正常与全零结果。
