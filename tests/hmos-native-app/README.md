# HMOS 原生产物验证

这组验证使用正式 `aarch64-unknown-linux-ohos`，检查动态 PIE、C ABI 和 Scoop native-app 的设备运行。目标基础库先按 [准备脚本](../../scripts/README.md) 显式构建；验证不隐式准备 sysroot。宿主需要当前源码构建的配套 scoop / scoopc / scoop-link / scoop-pm、LLVM 23，以及 OHOS SDK 26.0.1.120 和连接的 ARM64 HarmonyOS 设备或模拟器。

```sh
python3 tests/hmos-native-app/verify.py \
  --scoop "$PWD/target/debug/scoop" --sysroot "$PWD/sysroot" \
  --sdk /path/to/command-line-tools/sdk/default/openharmony \
  --llvm /path/to/llvm23/installed --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos
```

macOS 开发构建的 `scoopc` 需要可加载配套 LLVM；使用 [LLVM 准备说明](../../scripts/README.md) 中的 RPATH 设置。Windows 使用 `--scoop <安装根>/bin/sco.exe`。路径通过进程参数传递，设备命令按设备 shell 转义，不使用宿主 shell。

本次 Windows 环境的 HDC 将命令行中的中文参数转换成了 `?`。验证脚本对非 ASCII 设备命令使用 ASCII 的八进制转义传输，再由设备上的 `printf` 恢复 UTF-8；程序仍收到真实的中文参数，无需改变宿主的系统代码页。

默认依次运行以下各组；`--case` 可重复指定，修复局部问题时只运行受影响项：

- `smoke`：UTF-8 argv、GC、异常展开和 finally，消费预编译 core。
- `paths`：在包含空格、中文的深层缓存中构建 debug ELF 程序及调试文件并运行，覆盖 Windows 链接进程的 cwd 限制与长路径发布。
- `aapcs64`：复用编译器正确性用例，在 debug / release 验证 C 聚合参数和返回值。
- `core`：运行 core consumer Cone，核对测试事件及实际用例总数。
- `native_app`：debug / release Scoop 动态库只导出 `scoop_app_init`；SDK 编译的 C 宿主通过 dlopen 调用，与宿主双向回调，在加载前创建的原生线程上调用；同时覆盖 moving GC、C++ 异常和 TLS、鸿蒙 libc 中的数学函数、应用函数表中的失败状态和重复初始化。模块保持加载到进程退出。
- `gc`：复用 GC 正确性用例，检查原生线程 callback TLS 与跨协程挂起的对象存活；只对这些定向用例和 native-app 启用 GC stress。

所有日志和构建产物位于显式工作目录；每次结束清理本次设备临时目录。HDC 的宿主退出状态不代替设备退出状态，脚本另外核对设备 shell 返回码。完整 HAP、ArkTS / NAPI、签名和 UI 不属于本组验证。

2026-11-29 在 macOS ARM64、仓库 LLVM 23.1.8、Native SDK 26.0.1.120 和 HarmonyOS 7 / API 26 ARM64 模拟器完成上述全部分组：core 142 个用例通过，AAPCS64 与 native-app 的 debug / release 均通过。共享库的唯一导出为 `scoop_app_init`，`DT_NEEDED` 只有 `libc.so`，SONAME 为 `libscoop_app.so`，RUNPATH 为 `$ORIGIN`。

Linux x86-64 GNU 与 Windows x86-64 使用各自 LLVM 23.1.8 消费同一份 base / native 归档，分别构建 release PIE 与带 C++ 的 native-app；其产物在同一模拟器通过 UTF-8 argv、GC、异常 / finally、宿主回调和初始化成功 / 失败检查。Windows 另行通过 `paths` 分组及深层缓存中的 debug native-app，覆盖 `.exe` 工具选择、响应文件、长路径发布与链接工作目录。core 全量与 AAPCS64 的结果仅计入 macOS 的上述完整分组，没有在其他宿主重复计数。

## HAP 设备验证

以下测试通过传给 `--scoop` 的驱动调用独立的 [scoop-hmos](https://github.com/scoop-lang/scoop-hmos)。先执行 `scoop install scoop:scoop-hmos`，Windows 使用 `sco install scoop:scoop-hmos`。在已允许安装未签名 HAP 的模拟器上运行以下命令，可检查计数器交互、Hvigor 增量构建和失败退出。

```sh
python3 tests/hmos-native-app/verify_device.py \
  --scoop "$PWD/target/release/scoop" --sysroot "$PWD/sysroot" \
  --tools-root /path/to/command-line-tools --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-counter
```

[窗口](window/README.md)、[图形](graphics/README.md)、[异步](asyncio/README.md)和 [UI 模板](template/README.md)等用例共用这套设备调用。三平台的历史验收见[执行方案](../../docs/harmonyos/EXECUTION-PLAN.md)。
