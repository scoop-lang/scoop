# Scoop 生成 Android 应用的可行性调研

调研基于 Scoop `4fb75a706`。目标是从一个 Cone 构建可安装、能从桌面启动的 Android 手机应用。以下保留实现前的建议和实验记录。目标已在 0.1.11 中登记，当前使用方法和设备验证见 [Android ARM64](README.md)。

**建议先做 ARM64 的计数器 APK。** 让 Android 管理 Activity 和界面，Scoop 持有计数器并处理点击。先把目标编译、加载、回调和打包做到可以在手机上反复运行。若应用还需要用 Scoop 写控件，再移植 `scoop.ui`。前一步可以独立交付给使用原生 Android 界面的应用。

```text
Scoop native-app + core + runtime ── Scoop / LLVM ──► libscoop_app.so
                                                         ▲
JNI 适配器 ────────────────────────── NDK Clang ────► libscoop_bridge.so
                                                         ▲
Kotlin / Java Activity ─────────────────────── System.loadLibrary("scoop_bridge")

Activity + Manifest + 资源 + 每个 ABI 的两份 .so ── Gradle / AGP ──► APK 或 AAB
```

现有 [native-app 入口](../specs/SCOOP-SPEC.md#1244-编译单元与entry)、[进程级启动](../specs/SCOOP-RUNTIME-SPEC.md#281-native-app-的可返回启动)和 [ELF 导出表](../../compiler/toolchain/src/final_link/elf.rs)已经能表达这个模型。可参考[鸿蒙应用工程](../harmonyos/EXECUTION-PLAN.md)与 [iOS 宿主](../scoop-ios/DESIGN.md)。Scoop 继续生成机器码，Android 构建工具处理宿主的 DEX、资源和签名。无需增加 JVM 后端或通用 Java 绑定生成器。

## 1. 怎样覆盖不同 Android 版本

同一 CPU ABI 通常只需一份按最低 API 构建的原生库。以 Android 11 到 Android 16 为例，建议首版使用下表的组合。能在更高版本安装与应用在该版本上已经通过测试是两件事。

| 维度 | 首版建议 | 影响范围 |
| --- | --- | --- |
| Scoop 目标 | `aarch64-linux-android`，`os = "android"`，`arch = "aarch64"`，`env = "bionic"` | 独立目标目录、源码条件和产物身份。Android 包中对应 `arm64-v8a`。ARM64 真机和 ARM64 模拟器共用。 |
| 原生最低 API | 30，Clang 用 `--target=aarch64-linux-android30` | 决定 Bionic 头文件可用声明、链接桩、TLS 和实际可引用的系统符号。Scoop 的 LLVM triple 同步带 API。 |
| 应用 `minSdk` | 30，允许应用选得更高 | 决定可安装设备的下限，至少覆盖所有必需库的最低要求。 |
| `compileSdk` | 36 | 决定 Android 宿主能编译哪些 SDK 接口。升级它无需重编未变的原生库。 |
| `targetSdk` | 36 | 选择 Android 的兼容行为，随应用适配和上架要求升级。 |
| 真正运行的系统 | 例如 API 30、33 或 36 | 宿主用 `Build.VERSION.SDK_INT` 判断。API 36 起需要区分小版本时可读 `Build.VERSION.SDK_INT_FULL`。 |

这些属性的边界见 [NDK SDK 版本说明](https://developer.android.com/ndk/guides/sdk-versions)、[系统版本查询](https://developer.android.com/reference/android/os/Build.VERSION)和 [Google Play 手机应用的目标版本要求](https://developer.android.com/google/play/requirements/target-sdk)。NDK 的版本号 r30 与 Android API 30 恰好同号，二者独立。安装 SDK Platform 36 即可编译这个宿主，原生 API 30 桩来自 NDK。测试旧系统行为时才需要对应系统镜像或设备。

### 预编译库与多版本复用

- **发行一套基线。** 先为每个已支持 ABI 按 API 30 构建 runtime、`scoop.core`、`scoop.test` 以及按目标提供的原生依赖。应用把 `minSdk` 提到 33 或 36，仍可直接消费这些库。按 API 版本复制整个 sysroot 会给没有用到新 API 的应用带来重复构建。
- **只在实际需要时提高原生下限。** 应用只用 Kotlin 新接口时，Scoop 仍按 30 构建。若某个必需的 Cone 直接强引用 API 33 才有的原生接口，它的构建和最终链接需要相应的 API，应用最低版本也至少是 33。构建输入记录实际原生 API，按所选依赖的最高要求诊断过低的应用下限。用同一目标下的部署版本表达这个差别，参考[现有部署选择](../../compiler/codegen/src/target/deployment.rs)。只有固定基线时可以先用目标本身表达，等确实需要构建其他基线的产物再扩展。
- **新能力可选时保留低版本路径。** 例如最低 API 30 的应用，通知权限从 API 33 起由宿主按系统版本请求。原生新函数在 C 适配层做可用性判断，按需选择 NDK 弱引用配合 `__builtin_available`，或使用 `dlopen` / `dlsym`。若整个系统库都是新版才有，应按需加载该库。仅在 Scoop 里用 `if` 包住普通强引用，旧设备仍可能在装载时失败。[NDK 新 API 用法](https://developer.android.com/ndk/guides/using-newer-apis) · [通知权限](https://developer.android.com/develop/ui/views/notifications/notification-permission)
- **验收用同一 APK。** 在最低版和新系统上安装同一包，覆盖新能力的有无两条路径。引入具体行为变化时补测版本分界点。另测 4 KB 与 16 KB 页环境。支持其他 CPU ABI 时再分别编译，例如 `x86_64`。

### 用 API 33 新增的帧回调做验证

同一份代码在 API 30–32 用 `AChoreographer_postFrameCallback64`，从 API 33 起用 `AChoreographer_postVsyncCallback` 获取更完整的帧信息。两个入口都来自已有的 `libandroid.so`。[Choreographer 函数与引入版本](https://developer.android.com/ndk/reference/group/choreographer)

```c
#include <android/choreographer.h>

void next_frame(AChoreographer *c, AChoreographer_vsyncCallback update,
                AChoreographer_frameCallback64 legacy, void *context) {
    if (__builtin_available(android 33, *)) {
        AChoreographer_postVsyncCallback(c, update, context);
    } else {
        AChoreographer_postFrameCallback64(c, legacy, context);
    }
}
```

只对这个适配文件启用 `-D__ANDROID_UNAVAILABLE_SYMBOLS_ARE_WEAK__ -Werror=unguarded-availability`，最终链接带 `-landroid`。用 NDK r30 的 Clang 和 `llvm-readelf --dyn-syms` 得到以下结果。

| 原生 API | 调用方式 | 实测结果 |
| --- | --- | --- |
| 30 | 直接调用新版 | 编译报错，声明从 Android 33 起可用。 |
| 33 | 直接调用新版 | 编译链接成功，新符号为强引用。 |
| 30 | 上述适配 | 新符号为弱引用，旧符号为强引用。API 36 模拟器实际收到新版回调。 |

所以公共 Scoop API 可以保持一个“请求下一帧”的操作。两条路径共有的结果都能交付，只有新版本提供的数据在旧版明确表示缺失。若业务必须获得新数据，可把它作为要求 API 33 的能力。

### 最低版本为什么先选 30

| 系统范围 | 对当前实现的具体影响 |
| --- | --- |
| API 30 起 | 原生 ELF TLS 可用，Bionic 的 `dl_phdr_info` 也提供加载、卸载计数。与现有回溯实现最接近。 |
| API 29 | 同样支持 ELF TLS。[当前栈回溯](../../runtime/src/stack_trace/linux.c)两处忽略回调的 `size`，直接读 `dlpi_adds` 和 `dlpi_subs`，旧结构没有这两项。若要覆盖 Android 10，按结构大小判断，缺计数时可保留模块、地址和 Build ID，离线符号化。独立的 [GC 映像定位](../../runtime/src/platform/loader/linux_elf.c)只用前四个字段。 |
| API 28 及以下 | Android 尚不提供原生 ELF TLS。需让 Scoop 发射与 C runtime 对同一线程变量使用一致的模拟 TLS，验证外来线程回调、GC、异常和线程退出。确定需要覆盖的设备后再决定是否投入。 |

依据是 [Bionic 的动态链接器变更说明](https://android.googlesource.com/platform/bionic/+/cb76b2629ce94daa7a44c924d3933c271a64a905/android-changes-for-ndk-developers.md)和 [Bionic 的 link.h](https://android.googlesource.com/platform/bionic/+/main/libc/include/link.h)。API 30 是结合现有实现提出的起点，可根据设备覆盖目标调整。

## 2. 已验证的部分

环境为 Apple Silicon、Scoop 0.1.10、Scoop LLVM 23.1.8、NDK r30、SDK Platform 36 和 Android 16 Google APIs ARM64 模拟器。为区分编译、链接和运行，实验分成以下几组。

| 试验 | 结果 | 还需确认 |
| --- | --- | --- |
| 当前 `scoop check` | 对 `aarch64-linux-android` 和 `aarch64-unknown-linux-android` 都报 E2301。 | 需登记目标并准备目标系统库。 |
| macOS 上的真实 Scoop 计数器 | 复用 `scoop-hmos` 计数器模板，release 构建后由 JVM 通过 JNI 调用。初值 0，主线程加到 1，再次初始化返回 1（已初始化），切换到 Java 工作线程加到 2，主线程读回 2。 | 验证了 C 入口和顺序跨线程调用。仍需在 Android ART 上执行 Scoop 代码。 |
| Android ARM64 原生编译 | 用 Linux / 鸿蒙 ARM64 对应的 runtime 源文件组合，关闭 profiling。NDK Clang 和 Scoop Clang 加 NDK sysroot 均编译了 113 个 C / 汇编单元，并分别以 `ld.lld -r` 合并。 | 可重定位合并允许未解析符号，仍需链接 Scoop 生成的类型、代码和系统依赖。 |
| 原生依赖抽查 | `scoop-base-cones` 的 platform 32 个、asyncio 的 epoll 组合 21 个、math 1 个和 `scoop.test` 5 个 C 文件可交叉编译。 | 仍需调整 Cone 选择条件并在应用沙箱中运行。 |
| 模拟器上的 C 测试 | 经 `adb shell` 运行 [runtime/tests](../../runtime/tests) 中的 target_qualification、platform_primitives、float_environment、page_discard、moving_collector、gateway_entry、task_context，7 项通过。 | 部分用例用测试平台模拟栈帧，需再验证真实托管帧。 |
| 模拟器上的 APK | Java Activity 通过 `JNI_OnLoad` 注册方法，加载桥和测试库。测试库包含 runtime 的 Linux OS 和 POSIX primitives 代码。最低 30、目标 36，两次冷启动均在 API 36 收到 VSync 回调，栈边界、TLS 和单调时钟检查通过。 | 这个 APK 只运行 Java、JNI 和 C。未测 API 30–32 回退路径、真机、16 KB 页系统或 AAB。 |

额外把模拟栈帧的测试入口从[仓库默认编译方式](../../compiler/codegen/src/runtime_collector_tests/compile.rs)改为 `-O2`，moving_collector、gateway_entry、task_context 报栈区间非法。记录的模拟帧起点分别高于结束标记 136、352、744 字节。保持 runtime 为 `-O2`，仅对三个测试入口加 `-fno-inline` 后都通过。检查对象是[测试帧构造](../../runtime/tests/nursery_fixture.h)和[线程栈范围](../../runtime/src/thread/current.c)，无需据此关闭应用优化或放宽栈检查。

## 3. 接通 Scoop 到 APK

### 目标、工具链和运行时

1. 在[目标表](../../compiler/target-data/targets.toml)增加独立 Android ARM64 条目。沿用 LP64、ELF、AAPCS64、Itanium/DWARF 和已有 AArch64 栈帧实现。LLVM 与 C 编译都使用 Android triple，保留 Android 专用的 x18。实测 API 28 的 TLS 访问用 `__emutls_get_address`，29 和 30 用 `R_AARCH64_TLSDESC_CALL`。这也是要同步两边部署版本的原因。[Android ABI](https://developer.android.com/ndk/guides/abis)
2. 让 [C bridge](../../compiler/target-data/src/c_bridge.rs)、[Clang 参数](../../compiler/lir/src/c_bridge_toolchain/flags.rs)、[SDK 选择](../../compiler/toolchain/src/clang_sdk.rs)和[最终链接](../../compiler/toolchain/src/final_link)使用同一 NDK 和原生 API。以 `clang --target=aarch64-linux-android30 -shared -###` 的实际结果核对 CRT、系统桩、compiler-rt 和 libunwind。Bionic 提供 pthread，数学函数按需链接 `-lm`，平台接口按需链接 `-landroid`、`-llog`。[NDK 构建系统指南](https://developer.android.com/ndk/guides/other_build_systems) · [链接细节](https://android.googlesource.com/platform/ndk/+/main/docs/BuildSystemMaintainers.md)
3. 核对[链接前符号解析](../../compiler/linker/src/namespace/elf/system.rs)与 NDK 的实际提供方。例如 ARM64 API 30 的 `libc.so` 桩没有直接导出 `atexit`，共享库的 `crtbegin_so.o` 有隐藏定义，而 [receiver profiling](../../runtime/src/receiver_profile.c) 使用它。当前系统符号读取跳过 CRT 对象。验证相关路径时需能解析实际链接的定义，同时让可选弱引用保留弱绑定。
4. 通过[目标准备脚本](../../scripts/build_target.py)构建 runtime 和系统 Cone。调整 [core](../../sysroot/src/scoop.core/Cone.toml)、[test](../../sysroot/src/scoop.test/Cone.toml) 和依赖库的目标声明，选择适用的 UNIX / POSIX 源码。平台库需能识别 Android。临时文件与持久存储用宿主提供的 `cacheDir` 和 `filesDir`，单独验证进程执行、网络权限和证书来源。[应用专属存储](https://developer.android.com/training/data-storage/app-specific)

### 宿主入口和生命周期

- `native-app` 先只用静态依赖，私有 runtime 随 `libscoop_app.so` 链入，对外只导出 [scoop_app_init](../../runtime/include/scoop_app.h)。`libscoop_bridge.so` 用 `DT_NEEDED` 依赖它，仅导出 `JNI_OnLoad`。Activity 加载桥后，通过已注册的普通 JNI 方法调用初始化，避开加载器回调。[JNI 指南](https://developer.android.com/ndk/guides/jni-tips)
- 第一次返回 `OK` 时保存应用函数表。重复初始化不会重新填写输出表。进程存活时复用表，Activity 重建时重新绑定视图，进程重启才重新初始化。分别处理初始化中、失败和参数错误。错误消息按给定长度读取 UTF-8 字节，交给宿主解码。异常在各自语言的边界处理。[Activity 生命周期](https://developer.android.com/guide/components/activities/activity-lifecycle)
- 线程间共享 `JavaVM`，每个线程取得自己的 `JNIEnv`。从 Scoop 线程调 Java 时独立处理 JVM 线程附着。宿主通过 `foreignCallback` 入口回到 Scoop，UI 更新派发到主线程。清理 Activity 引用时保持应用库加载到进程结束。

### 构建与分发

建议 Android 工程使用 Gradle Wrapper。每个构建变体按 ABI 生成两份动态库，把包含 `arm64-v8a/*.so` 的输出目录接到 AGP 的 [jniLibs](https://developer.android.com/reference/tools/gradle-api/9.5/com/android/build/api/variant/Sources)。固定 `ndkVersion` 和应用的三个 SDK 版本。同一库只交给一种打包方式，避免和 CMake 重复收集。[原生库接入](https://developer.android.com/studio/projects/gradle-external-native-builds)

用 `./gradlew :app:assembleDebug` 生成可侧载 APK。发布时用 `:app:bundleRelease` 生成 AAB，配置签名并测试从 bundle 实际生成的设备 APK。[命令行构建](https://developer.android.com/build/building-cmdline) · [App Bundle](https://developer.android.com/guide/app-bundle) · [签名](https://developer.android.com/studio/publish/app-signing)

16 KB 页兼容性要同时检查 ELF 段、APK 内未压缩库的偏移和运行时页大小。本次两份库的全部 `PT_LOAD` 对齐为 `0x4000`，APK 内库偏移为 16384 和 32768，`zipalign -c -P 16 -v 4` 与 `apksigner verify` 通过。模拟器实际为 4096 字节页。发布前还需检查所有第三方库和 AAB 的 `PAGE_ALIGNMENT_16K`，并在 16 KB 设备运行。[Android 页大小指南](https://developer.android.com/guide/practices/page-sizes)

## 4. 建议的交付顺序

1. **命令行验证。** 用目标 sysroot 编译 Scoop 程序，在模拟器通过 `adb shell` 运行。覆盖真实托管代码的分配、移动 GC、栈图、跨帧异常、回溯、线程退出和外来回调。检查系统库能被普通应用直接消费。
2. **计数器应用。** Kotlin 或 Java Activity 触发 Scoop 计数，覆盖初始化失败、屏幕旋转、前后台切换、进程重启和工作线程回调。确认修改 Scoop 代码后 Gradle 重建并安装新 APK。可沿用 `scoop-hmos` 的独立工程工具模式，让 Android 工程负责资源和签名。
3. **版本验收。** 用同一 ARM64 APK 在 API 30、32、33、36 运行。30 验证最低版本，32 和 33 对照帧回调分界，36 验证目标版本行为。负例用直接强引用 API 33 的必需库和 `minSdk = 30`，预期在构建时说明具体依赖及其下限。另用 16 KB 页设备验证启动、分配和回溯。
4. **按应用需要移植 UI。** 原生 Android 界面可直接沿用前三步。若采用 `scoop.ui`，在 `scoop.window`、`scoop.surface`、`scoop.graphics` 接入 SurfaceView、ANativeWindow、渲染上下文和 Choreographer，按 Android ABI 重编 Skia 等依赖。处理 Surface 销毁与重建、屏幕密度、输入法、触摸、返回键和无障碍。[Surface 生命周期](https://developer.android.com/reference/android/view/SurfaceHolder.Callback) · [输入法接口](https://developer.android.com/reference/android/view/inputmethod/InputConnection) · [NDK C++ 运行库](https://developer.android.com/ndk/guides/cpp-support)

## 5. 本机工具

Homebrew 安装 `android-cli`，Android CLI 管理同一 SDK 下的开发和模拟组件。本次使用 SDK Platform 36、Build Tools 36.0.0、Platform Tools 37.0.3、NDK 30.0.16248370、Emulator 37.3.10 和一套 Google APIs ARM64 API 36 镜像。测试包直接用 aapt2、javac、D8、zipalign 和 apksigner 制作。正式工程使用 Gradle Wrapper 的流程待验证。[Homebrew cask](https://formulae.brew.sh/cask/android-cli) · [安装 SDK 组件](https://developer.android.com/tools/agents/android-cli/commands/sdk_install) · [管理模拟器](https://developer.android.com/tools/agents/android-cli/commands/emulator)

下面命令适用于本次已创建的虚拟设备，只连接这一台模拟器时可直接复测已安装的试验包。

```sh
android sdk list
android emulator start Scoop_API_36
adb shell am start -W -n org.scooplang.ndkprobe/.MainActivity
adb logcat -d -s ScoopNdkProbe:I
adb shell getconf PAGE_SIZE
android emulator stop Scoop_API_36
```
