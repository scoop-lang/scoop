# Android ARM64

Scoop 从 0.1.11 起提供 `aarch64-linux-android` 目标，生成 Android 11（API 30）及以上版本的 ARM64 原生产物。macOS、Windows 等使用大小写不敏感文件系统的宿主请安装 0.1.12 或更高版本，避免 NDK 头文件重名。ARM64 模拟器和真机共用同一目标。安装目标包后，Scoop 使用工具链自带的 LLVM 与目标包内的 NDK 头文件、链接桩和运行库。开发 Android 界面、制作 APK 和使用模拟器还需要 Android SDK。

如果在工具链支持 Android 之前就缓存了依赖，建议升级至 0.1.13 或更高版本。此前的版本可能因旧的目标列表漏选包内的源码，报告 E2004。升级后可继续使用原来的缓存。包清单中的 `supported-targets` 和 `when` 仍然生效。

## 构建

```sh
scoopup target add aarch64-linux-android
scoop build hello.scoop --release --target aarch64-linux-android -o hello
adb push hello /data/local/tmp/hello
adb shell chmod 755 /data/local/tmp/hello
adb shell /data/local/tmp/hello
```

单文件或 executable Cone 生成动态 PIE，供命令行和设备测试使用。应用使用 `kind = "native-app"`，以 [appInit](../specs/SCOOP-SPEC.md#1244-编译单元与entry) 实现进程级入口。

```sh
scoop build ./app --release --target aarch64-linux-android \
  --soname libscoop_app.so -o libscoop_app.so
```

支持 [dynamic-library 和插件加载](../dynamic-library/USAGE.md#android-与-harmonyos)。应用使用共享 runtime 时，随包放入一份 `libscoop_runtime.so`、各契约库和所需插件。

将共享库和依赖它的 JNI 桥放进 Android 工程的 `src/main/jniLibs/arm64-v8a/`。在加载回调以外调用 [scoop_app_init](../../runtime/include/scoop_app.h)，首次成功后保存函数表。Activity 重建时复用已有表。Java VM 附着和 Scoop 外来线程回调各自有生命周期，不能跨线程复用 `JNIEnv`。

JNI 绑定见 [scoop.jni](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.jni)。完整 APK 的构建、签名和启动步骤见 [UI Gallery Android 示例](https://github.com/scoop-lang/scoop-ui/tree/main/src/scoop.ui.component/examples/shadcn/android)。

## 平台条件和版本

- 源码条件为 `os = "android"`、`arch = "aarch64"` 和 `env = "bionic"`。与 Linux 共用实现时显式选择两个 OS。原生文件可用 `SCOOP_TARGET_OS_ANDROID` 和 `SCOOP_TARGET_ENV_BIONIC`。
- Scoop、C 和 C++ 均以 `aarch64-linux-android30` 编译。API 30 及以上共用一个目标和同一套预编译 runtime、基础库。应用的 `minSdk` 至少为 30。提升应用的 `targetSdk` 或 `compileSdk` 不会改变预编译库的最低版本。新 API 需要在宿主或平台适配层判断可用性，见[版本选择与帧回调示例](INVESTIGATION.md#1-怎样覆盖不同-android-版本)。
- 目标链接使用 Bionic、NDK compiler-rt 与 libunwind。启用 C++ 时附加静态 libc++ 和 libc++abi。动态 PIE 与共享库都按 16 KiB 对齐。打包时仍需检查三方库和 APK 内对齐，见 [Android 页大小要求](https://developer.android.com/guide/practices/page-sizes)。

## 编译器开发与验收

工具链的 Android 系统库只有 `scoop.core` 和 `scoop.test`。开发 sysroot 也使用 `--part system`。应用从 registry 获取其他基础库和 UI 包，包括配套的 Skia 归档。维护这些库时使用对应仓库的 Android 工作区构建步骤，编译器仓库固定的源码快照只用于已有平台的库开发。

按[脚本说明](../../scripts/README.md)准备 LLVM 和宿主工具，设置 `ANDROID_NDK_HOME` 指向 NDK r30 根目录。可用 `--android-ndk` 替代该环境变量。直接使用完整 NDK 构建原生输入时，`--native-sysroot` 指向其中 `toolchains/llvm/prebuilt/<host>/sysroot`。

```sh
export SCOOP_SYSROOT="$PWD/sysroot"
python3 scripts/build_target.py --part target-native --target aarch64-linux-android \
  --sysroot "$SCOOP_SYSROOT" --llvm-prefix "$LLVM_SYS_231_PREFIX"
python3 scripts/prepare_sysroot.py --part system --target aarch64-linux-android \
  --scoop "$PWD/target/debug/scoop" --runtime-builder "$PWD/target/debug/scoop-runtime-builder" \
  --sysroot "$SCOOP_SYSROOT" --cc "$LLVM_SYS_231_PREFIX/bin/clang" \
  --native-sysroot "$SCOOP_SYSROOT/lib/aarch64-linux-android/native/sysroot"
python3 tests/android/verify.py --scoop "$PWD/target/debug/scoop" --sysroot "$SCOOP_SYSROOT"
```

[设备测试](../../tests/android/verify.py)通过 adb 选择设备，多台设备时指定 `--serial`。复用[移动 ELF 用例](../../tests/hmos-native-app)，测试输入和成功标记保留该用例中的鸿蒙字样。先运行带 UTF-8 参数的 Scoop 程序，覆盖移动 GC、catch 和 finally。再由 NDK C 宿主加载共享库，验证初始化成功与失败、重复初始化、C++ 异常、TLS 及预先存在的工作线程回调。

使用解包后的目标和公共头构建一次，同一份可执行文件与共享库在 Google APIs ARM64 的 API 30（4 KiB 页）、API 35（16 KiB 页）、API 36（4 KiB 页）模拟器上均通过设备测试。UI Gallery 与 JNI 示例由对应库仓库维护。
