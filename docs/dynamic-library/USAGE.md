# Scoop 动态库与共享 GC

一个 Scoop 程序可以分布在多个原生文件中。例如，A 创建 `Packet` 和 `Step` 的私有实现，B 用 `Step` 调用 A，宿主也可以实现同一个接口。三方共享契约库导出的类型、堆和线程登记。可以在调用链中收集并移动对象，也可以在另一个 Scoop 模块捕获异常。

macOS、Linux、Windows、iOS、Android 和 HarmonyOS 支持在编译时声明依赖，也支持**独立构建各个库，在启动时或运行中加载**。同一进程用一份 runtime、一份 core 和一份公共契约库。库一旦登记就保持装载，进程退出时结束。关闭与卸载的设计见[独立模块](MODULES.md)。

## 从一个库开始

```sh
scoop new api --group dev.example --kind dynamic-library
scoop check api
scoop test api --release
scoop build api --release
```

已有项目把 `Cone.toml` 的 `[cone]` 改为以下形式，并在源码里标记要提供给消费者的声明。

```toml
schema = 1

[cone]
group = "dev.example"
name = "api"
version = "0.1.0"
kind = "dynamic-library"
```

这种库无需 `main` 或 `appInit`。默认输出在 `target/<target>/release/dev.example/api/`。指定 `-o` 时，主文件使用给定路径，配套文件放在同一目录。Linux 需要动态链接模式，可显式传 `--link-mode dynamic`。

| 文件 | 用途 |
| --- | --- |
| `api.slib` | 下游 Scoop 工程的编译与最终链接输入。`scoop build --emit-slib` 可单独产出它 |
| `libapi.dylib`、`libapi.so` 或 `libapi.dll` | 动态库本体 |
| `api.h` | C 入口的声明、所用记录布局。作为最终根时还声明 `scoop_library_init` |
| `libscoop_runtime.dylib`、`libscoop_runtime.so` 或 `libscoop_runtime.dll` | 这一组二进制共用的 runtime 与 core |

共享链接使用 runtime ABI 41，升级时须重建所有 `.slib` 和原生模块。构建使用配套编译器、链接器、core 与 runtime。切换到本分支从源码开发时，先按[准备说明](../../scripts/README.md)重建对应目标的 sysroot。构建时为每个独立根选择单独的输出目录。部署时保留共享依赖各一份，加入所需业务库。

macOS 使用 `@rpath` 加载同组库。分目录调试时，优先查找宿主可执行文件旁的 runtime 和契约库，然后查找引用库所在目录。部署时仍建议只保留一份公共依赖。

Linux 上每个输出通过 `$ORIGIN` 查找同目录的 Scoop 模块。原生库依赖按实际引用分配到各个输出，目标系统库目录不写入 RUNPATH。部署时请检查每个 `.so` 的 `readelf -d` 输出，并确保目标机已安装用到的系统库。私有原生库可能带有额外搜索路径，RUNPATH 只用于加载该文件的直接依赖。

## Windows 与移动平台部署

### Windows

选择同一种 x86-64 目标构建宿主、runtime、公共依赖和插件。MSVC UCRT 使用配套 `lld-link`，LLVM-MinGW 支持 UCRT 与 MSVCRT。显式指定 Microsoft `link.exe` 的构建不能链接共享 Scoop 模块。C 宿主链接 MSVC 的 `.lib` 或 MinGW 的 `.dll.a`，部署时只需相应 DLL 和运行时依赖。Scoop 的 `DynamicLibrary` 和 C 的 `scoop_module_load` 都接受 UTF-8 路径。

例如，项目名为 `api` 时，下面的输出目录含 `libapi.dll`、`libscoop_runtime.dll` 以及相应的导入库。宿主和两个插件分开构建后，把一份共享 runtime 和公共依赖放在 EXE 旁。插件可位于子目录，传入绝对路径或带目录的相对路径，如 `./plugins/libone.dll`。裸文件名使用 Windows 默认安全搜索目录。

```sh
scoop build api --release --target x86_64-pc-windows-msvc-ucrt -o dist/libapi.dll
```

### iOS

`aarch64-apple-ios` 和 `aarch64-apple-ios-sim` 分别提供设备和模拟器切片。动态库从文件名去掉末尾的 `.dylib` 得到 framework 名。例如 `libone.dylib` 的安装名为 `@rpath/libone.framework/libone`。将每个插件、一份 `libscoop_runtime` 和各公共库分别打包，在宿主的 Frameworks 目录嵌入并签名。应用加载已随包交付的 framework 可执行文件，传入的路径应包含最后的二进制名。

```sh
scoop build one --target aarch64-apple-ios --release -o device/libone.dylib
scoop build one --target aarch64-apple-ios-sim --release -o sim/libone.dylib
python3 scripts/package_ios_xcframework.py --kind dynamic-library --name libone \
    --bundle-id dev.example.libone --device device/libone.dylib \
    --simulator sim/libone.dylib --output dist/libone.xcframework
```

同样处理 `libscoop_runtime.dylib` 和各契约库。只需一种切片时可省略另一个参数。只有提供 C 入口时才需要用 `--header` 附上对应声明。脚本默认的 `native-app` 模式保留应用头文件和原有的 [ScoopApp 打包流程](../../tests/ios-native-app/README.md)。

### Android 与 HarmonyOS

使用 `aarch64-linux-android` 或 `aarch64-unknown-linux-ohos`。将宿主需要的 `.so`、一份 `libscoop_runtime.so`、各公共库和插件放入同一应用的 ARM64 原生库目录。Android 工程可放入 `src/main/jniLibs/arm64-v8a/`，鸿蒙随 HAP 的对应 ABI 原生库一起部署。JNI 或 N-API 桥先按原约定调用 `scoop_app_init`，再通过应用函数表进入 Scoop。可按系统加载器可见的文件名或实际路径加载插件。命令行调试时可在设备的独立测试目录使用 `LD_LIBRARY_PATH`，应用包无需宿主 SDK 路径。

```sh
scoop build one --release --target aarch64-linux-android -o android/libone.so
scoop build one --release --target aarch64-unknown-linux-ohos -o hmos/libone.so
```

## Scoop 导出边界

```scoop
package dev.example.api

@Export
public class Packet public constructor(public var count: Int)

@Export
public interface Step {
    public fun apply(input: Packet): Packet
}

@Export(abi = "scoop")
public fun runStep(step: Step, input: Packet): Packet = step.apply(input)
```

- `@Export` 用于动态库的 public 类型或顶层函数。函数省略 `abi` 时使用 Scoop ABI。未标记的顶层声明留在当前库内。
- interface 的公开方法全部随类型导出。class、struct、enum、object 的公开方法、属性、适用的公开构造函数、公开 companion object 的公开方法和属性也一起导出。保留 getter 和 setter 各自的可见性。enum 包含所有变体。无需给成员重复标记。
- `Step.apply` 引用的 `Packet` 也必须标记 `@Export`。检查覆盖显式和推导的类型、基类、接口、接收者、构造参数、属性、struct 字段、enum 载荷和嵌套指针或回调参数。类型别名展开后按原声明判断。实现可以用私有类实现已经导出的 `Step`。
- 例外包括 core 的整数、浮点数、Boolean、Char、Unit、String 和固定 ABI 表示的指针、句柄。仍检查 `Ptr<T>`、`GcHandle<T>` 等的实参。库内可以用泛型，导出边界当前不接受一般泛型实例、泛型声明、挂起函数、Any 或托管函数值。

Scoop 宿主在 `Cone.toml` 里正常声明直接依赖。源码用 `import dev.example.api.*` 引入接口并直接调用。可执行根启动时自动登记全部模块，无需手写初始化代码。

```toml
[dependencies]
"dev.example:api" = { version = "0.1.0", path = "../api" }
```

使用预编译库时，将这一项改为 `{ version = "=0.1.0", artifact = "../dist/api.slib" }`。如果构建库时还生成了 `api.native/`，请把它与 `api.slib` 放在同一目录。项目构建会自动读取其中的 `native-outputs.json`，链接配套库并部署资源。独立运行 `scoop link` 时需显式传入 `--library-path ../dist/api.native`。已经编好的 `.so`、`.dll` 或 `.dylib` 不能替代编译期的 `.slib`。

## 独立构建、启动组合与运行中加载

假设 API 导出 `Step` 和 `Packet`，A、B 都使用 API。宿主需要在编译时认识 API，A 和 B 的源码、产物和实现类型都无需出现在宿主依赖图中。只调用标量 C 接口的 Scoop 宿主甚至可以没有动态依赖。用到加载入口时，链接器自动随宿主生成共享 runtime。

### 在插件之间复用普通库

例如，A、B 和宿主都需要解析 JSON。分别依赖同一份普通 `library` 即可，无需为它生成共享库。也可以先构建一次 `common.slib`，再在 A 和 B 的 `Cone.toml` 中引用同一个文件。

```toml
[dependencies]
"probe:common" = { version = "=0.1.0", artifact = "../common.slib" }
```

每个宿主或动态库各有自己的普通依赖实例。一个模块通过多条路径依赖同一普通库时，只初始化一次。若 API 也依赖 JSON，调用 API 的方法会使用 API 的那份 JSON。编译器保留跨动态库调用，即使使用 `--export-ir full` 也不会把这个方法的普通实现内联到宿主。两个插件的普通依赖即使来自同一份 `.slib`，其私有类型、反射身份、`Context` 键、单例、companion 和顶层状态也各自独立。重复加载同一插件仍使用它已有的状态。

跨模块传值时使用契约库导出的类型。需要共享的单例可以放进契约动态库，也可以由宿主持有并通过接口传递。参见[同一份预编译库供两个插件使用的示例](../../tests/fixtures/compiler-correctness/plugin-isolation/)。

### 构建与部署

1. 用相同目标和配套工具链构建 API，给宿主和两个库使用同一份 `api.slib`。也可以通过相同的源码依赖得到相同产物。A、B 可分别在自己的构建目录里运行 `scoop build`，各自只依赖 API。
2. 部署宿主和一份 `libscoop_runtime`、一份 `libapi`，再把 A 和 B 的根共享库放在同一目录。保留所有实际使用的传递依赖。原生加载器通过带产物指纹的 image 符号绑定精确的公共依赖，缺少符号会导致装载失败。复制两份包含相同状态的静态库不能实现共享。
3. 可以在启动时选一组库，也可以等到需要时加载。库的导出按所属模块查找。加载过的库可重复获取，初始化副作用只执行一次。装载失败不会给出业务句柄。已执行用户初始化后发生的失败会保留登记，拒绝重试该批次，已经正常运行的库可以继续工作。

### Scoop 宿主

A 可以用一个无参 C 工厂把私有实现交给其他模块。将普通 Scoop ABI 函数留给编译时依赖，按名称查找的入口需显式选择 C ABI。

```scoop
@Export(abi = "c", name = "new_step")
public fun newStep(): GcHandle<Step> {
    @Unsafe { return getGcHandle(stepper()) }
}
```

宿主可以在 `main` 开头用 `DynamicLibrary.start(paths)` 一次登记一个 `Array<String>` 中的库。下面的例子在程序运行中分别装载两个库。路径按进程工作目录解析。

```scoop
val a = DynamicLibrary.load("./libproducer.so")
@Unsafe {
    val step = a.create<Step>("new_step")
    val input = a.create<Packet>("new_packet")
    Inbox.publish(input)
    gcCollect()
    val b = DynamicLibrary.load("./libconsumer.so")
    val use = b.function<FunPtr<(GcHandle<Step>, GcHandle<Packet>) -> Int>>("use_packet")
    println(use(getGcHandle(step), getGcHandle(input)))
}
```

`create<T>` 要求无参数、cdecl、返回新强句柄。它消费一次句柄，按实际对象检查 T，类型不匹配会抛出 `ClassCastException`。取到对象后可以直接使用 `step.checked(input)` 等 Scoop 成员。`function` 的类型参数必须写完整的 `FunPtr<...>`，匹配实际 cdecl 签名。调用者负责这个约定，运行时不会根据名称推断参数布局。缺少导出抛 `IllegalArgumentException`，装载或初始化失败抛 `IllegalStateException`。

### 只链接 runtime 的 C 宿主

包含 SDK 的 [scoop_modules.h](../../runtime/include/scoop_modules.h)，在 ELF 或 macOS 上用 `-lscoop_runtime` 链接。Windows 链接 `libscoop_runtime.lib` 或 `libscoop_runtime.dll.a`。需要函数类型时也可直接包含生成的业务头文件。下面的调用放在 C 的 `main` 里。省略 `scoop_module_start` 时，第一次 `scoop_module_load` 会自动启动 runtime。

```c
const char *paths[] = {"./libproducer.so", "./libconsumer.so"};
if (scoop_module_start(paths, 2) != SCOOP_MODULE_OK) return 1;
void *a, *b;
if (scoop_module_load(paths[0], &a) || scoop_module_load(paths[1], &b)) return 2;
uint64_t (*make)(uint64_t *) = scoop_module_symbol(a, "make_packet");
int32_t (*use)(uint64_t, uint64_t) = scoop_module_symbol(b, "use_packet");
if (!make || !use) return 3;
uint64_t step;
uint64_t packet = make(&step);
return use(step, packet) == 42 ? 0 : 4;
```

`scoop_module_symbol` 只查当前库显式导出的 C 函数，缺失返回 `NULL`。使用非默认约定时，按生成头文件的原型声明函数指针。`scoop_module_start` 与 `scoop_module_load` 的状态独立于旧的单根初始化入口。

| 返回值 | 含义 |
| --- | --- |
| 0 | 可用，包含重复请求 |
| 2 | 正在启动或加载，稍后重试 |
| 3 | 用户初始化失败 |
| 4 | 参数不合法 |
| 5 | 原生装载失败，包括文件或必需符号缺失 |
| 6 | 模块描述符、ABI 或 runtime 实例不匹配 |
| 7 | 同名 Cone 提供方或类型身份冲突 |

普通调用不能放在原生加载器回调中。进程结束前不要释放已登记代码。返回的句柄由 runtime 持有，不能交给 `dlclose`。

## 已知全部依赖的 C 宿主

```scoop
package dev.example.api

@Export
@CLayout
public struct Pair64(val x: Long, val y: Long) {
    public fun swapped(): Pair64 = Pair64(y, x)
}

@Export(abi = "c", name = "pair_swap")
@CallingConvention("cdecl")
public fun swap(p: Pair64): Pair64 = p.swapped()
```

C 入口属于单独选择的 ABI。上例的 C 原型为 `Pair64 pair_swap(Pair64 arg0)`。C 函数名默认取声明名。同一次最终链接中 C 符号必须唯一。不同的独立根可以通过各自的模块句柄查找同名 C 入口。导出类型本身不生成 C 函数。仅选择 C ABI 的函数不能从其他 Cone 当作 Scoop 函数导入。若两边都需要调用同一逻辑，可以写两个顶层函数复用同一实现。

C 入口使用普通顶层函数，表达式函数需写出结果类型。签名还要满足 [C FFI 规则](../specs/SCOOP-SPEC.md#138-ffi-abi)。参数和返回值可用 C ABI 标量、指针、合法的 `@CLayout` 值或 GC 句柄，禁止直接传递托管引用。默认调用约定是 `cdecl`。ARM64 可选 `aarch64_vector_pcs`，x86-64 可选 `ms_abi` 或 `sysv_abi`。直接包含生成的头文件，让 C 编译器看到对应属性和布局。

用一个动态库作根，在其 `[dependencies]` 中列出全部参与者。根可以是业务库，也可以只有一行 package 声明，例如[示例的 bundle](../../tests/fixtures/compiler-correctness/dynamic-library/bundle/Cone.toml)。构建这一个根即可。在普通装载完成后调用根的 `scoop_library_init()`，成功后才可调用各库的 C 入口。不要在 loader 回调里初始化。

```c
#include "bundle.h"
#include "api.h"
#include "producer.h"
#include "consumer.h"

int main(void) {
    if (scoop_library_init() != 0) return 1;
    Pair64 pair = pair_swap((Pair64){1, 2});
    if (pair.x != 2 || pair.y != 1) return 2;
    uint64_t step;
    uint64_t packet = make_packet(&step);
    return use_packet(step, packet) == 42 ? 0 : 3;
}
```

`scoop_library_init` 返回 0 表示首次成功，1 表示已经初始化，2 表示正在初始化，3 表示初始化失败。宿主需要传自定义表或获取应用回调表时，可继续用 [native-app](DESIGN.md) 作根，调用 `scoop_app_init`。同一组只启动一次。

示例中 `make_packet` 用 `getGcHandle` 建立两个强引用，宿主把不透明的整数句柄交给 `use_packet`，后者各调用一次 `releaseGcHandle` 取回对象并释放句柄。两端需要约定所有权，释放后不要再次使用。C 入口支持从外部线程进入 Scoop，必须在 Scoop 内处理可能逃出 C 入口的异常。初始化完成前调用或让异常越过 C 边界会终止程序。运行期间保持全部模块装载到进程退出。

## 在 macOS 和 Linux 运行独立构建示例

从[测试目录](../../tests/fixtures/compiler-correctness/dynamic-library/)将 `api`、`producer`、`consumer`、`broken`、`conflict`、`late` 和 `independent.c` 复制到同一个工作目录。在该目录执行以下命令。`SCOOP_SYSROOT` 指向配套的 SDK。示例在两个平台上都把按路径加载的根命名为 `.so`。由链接器生成的依赖保留平台默认文件名。

```sh
mkdir -p prebuilt installed
scoop build api --release --link-mode dynamic -o prebuilt/libapi.so
scoop build late --release --link-mode dynamic -o installed/late
for name in producer consumer broken conflict; do
    mkdir -p "artifacts/$name"
    scoop build "$name" --release --link-mode dynamic -o "artifacts/$name/lib$name.so"
    cp "artifacts/$name/lib$name.so" installed/
done
cc -std=c11 -O2 -pthread -I "$SCOOP_SYSROOT/include" independent.c \
    -L installed -lscoop_runtime -Wl,-rpath,"$PWD/installed" -o installed/foreign
cd installed
./late
./late startup
./foreign
./foreign both
./foreign reverse
```

前两次运行输出 `Scoop late load OK`，后三次输出 `Independent result=42`。`late` 只依赖预编译 API，`foreign` 只链接共享 runtime。二者都能在生产者已经创建对象、触发过 GC 后加入消费者。`broken` 的初始化会抛异常，`conflict` 与生产者坐标相同但版本不同，示例通过它们验证加载失败后仍能调用已有模块。

## 在 macOS 和 Linux 运行已知依赖示例

[测试目录](../../tests/fixtures/compiler-correctness/dynamic-library/) 包含两种宿主、三个业务库和一个负责启动的根。将 `api`、`producer`、`consumer`、`app`、`bundle`、`host.c` 和 [threading.h](../../tests/fixtures/language/callback/threading.h) 复制到同一个工作目录，在该目录执行以下命令。

```sh
scoop run app --release --link-mode dynamic
mkdir -p native
case "$(uname -s)" in
  Darwin) ext=dylib ;;
  Linux) ext=so ;;
esac
scoop build bundle --release --link-mode dynamic -o "native/libbundle.$ext"
cc -std=c11 -pthread -I native host.c -L native -lbundle -lproducer -lconsumer -lapi \
    -Wl,-rpath,"$PWD/native" -o native/host
./native/host
```

预期依次看到 `Scoop host result=42` 和 `C host result=42`。

宿主也可以在启动前使用 `dlopen` 和 `dlsym`。[loader.c](../../tests/fixtures/compiler-correctness/dynamic-library/loader.c) 先用 `RTLD_LOCAL` 装载两个业务库，再装载同一组的根，调用一次 `scoop_library_init`。两个业务库的装载先后可以交换。该示例按测试配置把根的输出路径固定为 `libbundle.so`。

仓库的 [fixture](../../tests/fixtures/compiler-correctness/dynamic-library/fixture.toml) 还启用定向移动 GC，并验证跨库异常、接口默认实现、反向接口调用、非默认调用约定、外部线程和导出诊断。[binary](../../tests/fixtures/compiler-correctness/dynamic-library/binary/Cone.toml) 单独演示用 `artifact` 消费预编译的动态库。

## 验证范围

[双插件用例](../../tests/fixtures/compiler-correctness/plugin-isolation/fixture.toml)只编译一次 `common.slib`，由两个独立插件、桥接库和宿主复用。Scoop 宿主按需加载，C 宿主通过 `native-app` 批量加载。两种顺序都检查私有状态、类型身份、共享接口、重复加载与移动 GC。

| 验证环境 | 结果 |
| --- | --- |
| Windows x86-64，MSVC UCRT、LLVM-MinGW UCRT 与 MSVCRT | 两类宿主及中文插件路径通过。C 宿主使用各目标的导入库 |
| iOS ARM64 | 设备和模拟器分别构建，六个 XCFramework 均包含两种切片。模拟器运行通过，未在 iPhone 上执行 |
| Android ARM64 API 35 与 HarmonyOS ARM64 模拟器 | Scoop 与 C 宿主运行通过。ELF 依赖使用同目录搜索路径，Android 所有加载段均按 16 KiB 对齐 |
| macOS ARM64 与 Linux x86-64 | 两类宿主回归通过 |

[移动端交叉链接用例](../../tests/fixtures/compiler-correctness/native-link/mobile-modules/fixture.toml)可在开发机检查宿主、插件和配套库的发布结果。运行 `python3 tests/run_fixtures.py --target <triple> --compile-only --filter mobile-shared-modules`。该命令只验证编译和链接，模拟器运行需要另外部署对应目标的应用或测试宿主。
