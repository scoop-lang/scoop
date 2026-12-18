# Wasm GC、C/C++ Cone 与浏览器 UI 调研

2026-12-18。基线为 [#407](https://github.com/scoop-lang/scoop/pull/407) 合并后的 `d554883d8` 和[当时锁定的两个库仓库](../../../sysroot/libraries/versions.toml)。配套阅读[设计](DESIGN.md)和[分阶段计划](IMPLEMENTATION-PLAN.md)。

以下实验在仓库外完成，正式实现及跨浏览器结果见[实施验收](VALIDATION.md)。原版工具链的可用范围见[首版验证记录](../VALIDATION.md)。这里区分正式 CLI、独立 C/C++ 模块和手工接线实验。后两类只能证明局部方案能工作。

## 1. 调研时的边界

| 输入或操作 | 观察 |
| --- | --- |
| 直接构建原版 `scoop.math` | E2110，目标不在清单列表 |
| 在临时清单加目标，用本地 std | E2001，选中的 native 输入被拒绝 |
| 去掉 native 段，保留 Scoop 声明 | 50 处 E1201，均为 C extern |
| 纯 Scoop 应用先产出目标 SLIB，再 `scoop link` | 与直接构建逐字节相同 |
| 传 `--linker emcc` 或把 `hypot.o` 当作 `--dependency-slib` | 分别为 E2001、E2401 |
| 把 Scoop 最终模块交给 wasm-ld | 极简模块不可重定位，带 GC 的样例还涉及链接器不能处理的引用类型 |

现有 [Wasm 成员](../../../compiler/lir/src/wasm/members.rs)以 Scoop 持久身份引用函数、堆类型、数据和初始化入口。LLVM 的 [Wasm 对象](https://github.com/WebAssembly/tool-conventions/blob/main/Linking.md)用符号表和重定位段。两者各自保留原有链接器，在最终模块的实际导入和导出上相接。

局部覆盖依赖来源后，std、text.backend、json、toml、idna、url、cli 都生成了 Wasm SLIB。临时测试副本去掉 27 次主动 GC 调用后，前四库和 cli 共通过 338 项。此数不包含强制回收验证。正式交付仍要处理 registry 目标范围、测试依赖和条件选源。

### 1.1 从现有调用路径确认的约束

| 检查点 | 基线代码与观察 | 对实施的影响 |
| --- | --- | --- |
| 目标归档 | [CLI](../../../compiler/scoop/src/cli/build.rs) 把 `require_native` 绑定到原生后端。[PM](../../../compiler/pm/src/catalog.rs) 仅在该值为真且有当前目标归档时下载 | 即使发布了 PCRE2，现有 Wasm 请求也拿不到它。B1 分开请求，B2 用 registry 实测 |
| 编译器参数 | [子请求](../../../compiler/scoop/src/snapshot/prepared/model/child_request.rs)在没有原生 profile 时仅从 triple 构造目标，且省去对象缓存路径 | B1 需覆盖父子进程传参、显式编译器和最终链接 |
| 前端检查 | [check](../../../compiler/scoop/src/check/compile.rs) 先执行依赖图，再检查根 Cone | 允许未命中的源码依赖编译 C，根检查和热依赖无需 C 工具 |
| 增量构建 | [依赖编译键](../../../compiler/scoop/src/snapshot/prepared/model/cache_key.rs)包含代码指纹，[链接键](../../../compiler/scoop/src/build/executable/key.rs)也记录它 | B1 在两个目标上分开编译与链接输入。字体等外部文件走[资源部署](../../../compiler/toolchain/src/native_output/resources.rs) |
| 库需求 | [清单](../../../compiler/manifest/src/native/libraries.rs)按 ID 汇总独立库需求，[LIR](../../../compiler/lir/src/production/native_requirements.rs)已经归并符号、库绑定和 C++ 需求 | 复用这套语义及指纹投影，不依赖清单条目顺序 |

以上为源码检查结果。各阶段构建和工具调用次数由[验收矩阵](IMPLEMENTATION-PLAN.md#validation)验证。

## 2. 标量与 WAT

环境为 macOS arm64、Node 26.15.0、Emscripten 7.0.5、配套 Binaryen 和 wasm-tools 1.264.0。以下命令中的 `BASE` 指向 `scoop-base-cones` 仓库根，输出目录为临时目录。C 对象和最终模块可分别打印。

```sh
emcc -O2 -Wextra -Werror -c "$BASE/src/scoop.math/native/hypot.c" -o hypot.o
emcc -O2 --no-entry -Wl,--export=scoop_math_hypot_float hypot.o -lm -o hypot.wasm
wasm-tools print hypot.o -o hypot-object.wat
wasm-tools print hypot.wasm -o hypot.wat
```

- 原始对象导入 `env.hypotf`。只链接该入口的模块为 481 字节，包装函数的参数和结果均为 f32。无系统库的小型 C 对照可用带 Wasm 后端的 Clang 和 wasm-ld 直接执行。裸 Clang 环境编译此文件缺少 `math.h`，只链接对象还缺 `hypotf`。
- 从两个浮点源文件收集全部外部名称，诊断构建强制保留全部 50 个导出，得到 35,694 字节、零宿主导入的模块。8 种物理签名逐项吻合。Float hypot、Double hypot、scalbnf 分别得 5、13、8。两种精度的 `fma(MAX_VALUE, 2, -MAX_VALUE)` 均返回该精度的最大有限值，`sin(-0)` 保留负零。
- 原生对照程序真正消费 math。Wasm 版本先编译普通 Scoop 乘法程序，再**手工替换** WAT 调用点。参数来自运行时，两端输出 `Scoop 是 42`、`5.0`，退出码 5。没有测试原版 math 经 Scoop 自动生成外部调用。

下面只展示调用点与函数类型的变化。操作数已按源码顺序压栈，省略不相关的编号和指令。

```wat
;; Original Scoop expression
f32.mul

;; Import in the GC module, call at the expression site
(import "native" "scoop_math_hypot_float" (func $hypot (param f32 f32) (result f32)))
call $hypot

;; In the merged example the same call refers to a local definition
call 44
```

合并实验用 `wasm-merge` 连接两个已组装模块，按实际使用的 GC、引用、多值、异常等特性启用开关。盲目开启全部特性曾得到默认验证器和 Node 无法加载的编码。带 Skia 的单模块为 5,154,255 字节，打印的 WAT 为 56,899,119 字节，重新解析与原二进制逐字节一致。仍需 JS 初始化和字体。编号、大小只描述本次样例，验收应按符号和调用关系定位。

<a name="lazy-objects"></a>
### 2.1 未引用对象的静态构造

用本机 LLVM 22.1.8 的 Clang 和 wasm-ld 做独立对照。以 `--target=wasm32 -O2` 编译两个 C 翻译单元。`used.o` 保存初值为 41 的整数，定义读取它的 `used` 和将它加一的 `bump`。`other.o` 的构造函数调用 `bump`，没有别的对象引用 `other.o` 的定义。

均传 `--no-entry --gc-sections --export=used --export=__wasm_call_ctors`。Node 为每个结果创建新实例，显式调用一次 `__wasm_call_ctors` 再读取 `used()`。

| 对象与额外参数 | 结果 |
| --- | ---: |
| `used.o other.o` | 42 |
| `--start-lib used.o other.o --end-lib` | 41 |
| `--undefined=used --start-lib used.o other.o --end-lib` | 41 |

直接送入对象时，即使启用段回收，未引用对象的构造函数仍执行。按归档语义提取可避免这个副作用。结论仅覆盖本机 wasm-ld 和这两个独立对象，同一已提取对象内的构造函数仍可能执行。B1 需在 emcc 下复验驱动传参和根选择，B3 再用 em++ 检查 C++ 构造。正式装载由 Emscripten 工厂负责构造，不能照搬实验中的手动调用。

## 3. PCRE2 和真实的 32 位 C ABI

用 [build_pcre2.py](../../../scripts/build_pcre2.py) 所选的 10.49 源码和 [regex 的 C 适配层](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.regex/native)做独立实验。以下命令复现严格构建的边界。

```sh
tar -xf "$BASE/vendor/pcre2/pcre2-10.49.tar.bz2"
emcmake cmake -S pcre2-10.49 -B build -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DBUILD_STATIC_LIBS=ON \
  -DPCRE2_STATIC_PIC=ON -DPCRE2_BUILD_PCRE2_8=ON -DPCRE2_BUILD_PCRE2_16=OFF \
  -DPCRE2_BUILD_PCRE2_32=OFF -DPCRE2_SUPPORT_UNICODE=ON -DPCRE2_SUPPORT_JIT=OFF \
  -DPCRE2_BUILD_PCRE2GREP=OFF -DPCRE2_BUILD_TESTS=OFF
cmake --build build --target pcre2-8-static
for unit in compile match replace; do
  emcc -O2 -Wextra -Werror -Ibuild/interface -c "$BASE/src/scoop.regex/native/$unit.c" -o "$unit.o"
done
```

静态库、compile.c、match.c 成功。replace.c 在两处比较上触发 `-Wtautological-constant-out-of-range-compare`。32 位 `PCRE2_SIZE` 永远不超过 `INT64_MAX - 64` 或 `INT64_MAX`，当前检查保护不了 32 位加法。仅为观察后续行为，临时对这一文件加 `-Wno-error=tautological-constant-out-of-range-compare`。正式修复见[计划 B2](IMPLEMENTATION-PLAN.md#b2)。

链接时用 `symbols.json` 列出 12 个适配函数、malloc 和 free。文件是 Emscripten 所需的 JSON 字符串数组，按其导出选项给每个 C 名称加一个前导下划线，例如 `_scoop_regex_compile`。命令中的 replace.o 来自上述临时降级实验。

```sh
emcc -O2 --no-entry -sMODULARIZE=1 -sEXPORT_ES6=1 \
  -sALLOW_MEMORY_GROWTH=1 -sALLOW_TABLE_GROWTH=1 -Wl,--export-table \
  -sEXPORTED_FUNCTIONS=@symbols.json compile.o match.o replace.o build/libpcre2-8.a -o native.mjs
wasm-tools print native.wasm -o native.wat
```

得到 345,245 字节的 Wasm，唯一函数导入是 `env.emscripten_resize_heap`。Clang 布局、LLVM IR 和最终 Wasm 签名可相互对照。以下五个结果的对齐均为 8 字节，隐藏结果地址占首个 i32，直接结果为空。

| C 结果 | 字段偏移（字节，声明顺序） | 大小 | 函数后缀与物理参数 |
| --- | --- | ---: | --- |
| `ScoopRegexCompile` | 0、8、16 | 24 | `compile(i32, i32, i64, i32)` |
| `ScoopRegexName` | 0、8、16 | 24 | `name(i32, i64, i64)` |
| `ScoopRegexRange` | 0、8 | 16 | `group(i32, i64, i64)` |
| `ScoopRegexMatch` | 0、8、16、24、28 | 32 | `match(i32, i64, i32, i64, i64, i32, i32, i32)` |
| `ScoopRegexText` | 0、8、16、24、32 | 40 | `substitute(i32, i64, i32, i64, i32, i64, i32, i32)` |

Node 直接调用 C 导出。模式 `(?<key>中)(a)?` 在 `A\0中🙂` 上匹配，输入含真实 NUL。第 0、1 组均为字节区间 [2,5)，第 2 组未参与，两个偏移均返回 −1。重复 100 次的 `$1` 模板经过扩容后返回 306 字节。非法模式 `中(` 的错误在字节 4。这里验证的是 C 的字节结果，转为 Scoop 标量区间 [2,3) 和错误位置 2 留给正式库测试。

又用手写小模块导入 C 内存、函数表、块基址、表起点和 compile。先由 C 分配一块对齐的区域，在块内初始化模式，再用隐藏结果地址调用 compile。表从 3 项扩到 4 项，旧项保持原值，追加的函数经间接调用返回 42。编译模式后把内存从 17,039,360 字节扩至 23,396,352 字节，再匹配、替换和释放仍成功。此实验未运行 Scoop 的 Regex 类。 这里同时测试了内存与表，正式计划分开交付。B2 的 regex 只需共用内存，B3 才需要跨模块函数指针。

<a name="table"></a>
## 4. 函数表、图形和浏览器

两张独立表各自把第 1 项分给了同签名的加法和减法。将 Scoop 槽号交给 C 后，期望 42 的调用返回 −38，引擎类型检查通过。改用同一张表并分开编号后得到 42。上节的追加实验进一步验证了可在 C 初始化后分配 Scoop 槽，避免假设 C 的表长。

对照 [CanvasKit](https://skia.org/docs/user/modules/canvaskit/) 验证了 CPU 与 WebGL 路径。再按 [Scoop 锁定的 Skia 版本](../../../scripts/release.toml)和已有补丁，用 GN、Ninja、em++ 构建 Skia、SkParagraph、SkShaper、SkUnicode、SVG 及依赖，共 18 个静态库。参考[同版本 CanvasKit 编译参数](https://github.com/google/skia/blob/f326a1e25fc736704063922b9ce76b527b1c5efe/modules/canvaskit/compile.sh)。自建实验直接调用 Scoop 的 C 接口，未引入 CanvasKit 的 JS 绑定。

| Cone | 编过的公共 C++ 文件 | 实际覆盖 |
| --- | ---: | --- |
| scoop.graphics | 14 | CPU Raster、画布、画笔、矩形、像素回读、释放 |
| scoop.graphics.text | 10 | 显式字体、中英文排版、绘制、命中、选区与布局回调 |
| scoop.graphics.svg | 1 | 仅编译对象 |
| scoop.ui | 2 | 文本语义、几何映射与引用计数 |

第一轮最终链接缺少 `emscripten_longjmp`。重编 libpng、FreeType 等 C 依赖时使用 `-sSUPPORT_LONGJMP=wasm -sWASM_LEGACY_EXCEPTIONS=0`，C++ 适配与最终链接使用 `-fwasm-exceptions -sWASM_LEGACY_EXCEPTIONS=0` 后成功。参见 [Emscripten 的 longjmp 约束](https://emscripten.org/docs/porting/setjmp-longjmp.html)。

Chromium、Firefox 和 WebKit 均运行了双模块和合并模块。手工接入的 Scoop GC 程序把两行 UTF-8 交给 C++，由 JS 驱动两帧，内存从 283 页增至 379 页再至 544 页，标记像素从蓝色变白，命中与选区符合预期。使用测试字体和临时字体适配。**仍待验证真实 UiHost、组件树、事件循环、输入法、中文光标换算及应用关闭。** 自建 Skia 实验也不能证明 GPU 性能。

## 5. 从图形和 UI 源码确认的边界

- **静态函数指针。** 当前 [Wasm 取址](../../../compiler/lir-lower/src/function/wasm.rs)指向 Scoop 函数，[间接调用](../../../compiler/lir-lower/src/function/wasm/calls.rs)使用内部计划。上面的标量实验只验证了槽号。B3 还需让同一个预编译库在纯程序和经 C 中转的程序中传递返回记录的函数指针，验证间接结果地址和适配入口。
- **图形的前置依赖。** [图形资源](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.graphics/src/native/resource.scoop)需要拥有者检查。UI 使用的[字素分段和大小写折叠](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/src/unicode.scoop)可调用纯 Scoop 算法。[流式转码](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/src/transcoder.scoop)才涉及 `NativeByteBuffer` 和平台内存接口。B3 先拆分选源，B4 可独立验收离屏绘制。
- **托管回调。** [现有适配器](../../../compiler/mir-lower/src/body/callbacks/adapter.rs)已负责 Context 切换和异常捕获，但[存储接口](../../../compiler/mir-lower/src/body/callbacks/adapter/storage.rs)要把 Throwable 写入原生指针。B5 必须在 MIR 适配器处拆开存储，保留异常引用。C++ 内部 visitor 的成功不涵盖这一点。
- **入口返回后。** 桌面 [runUiApplication](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.ui/platform/desktop/application.scoop)的 `use` 和 [ApplicationOwner.run](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/src/owner/application_owner.scoop) 的 finally 随阻塞循环结束而清理。当前 [host.mjs](../../../runtime/wasm/host.mjs) 只在调用 `scoop_main` 时处理退出。B5 要从浏览器发起第二次及后续投递，验证错误报告、退出和关闭后的迟到事件。
