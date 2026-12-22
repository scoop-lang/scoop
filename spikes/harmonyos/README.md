# HarmonyOS ARM64 运行实验

本实验使用 OHOS SDK 的 libc、CRT、libunwind 和 compiler-rt，在 ARM64 鸿蒙设备或模拟器上运行 Scoop 程序。Scoop 的语言编译仍显式借用现有 `aarch64-unknown-linux-musl` 的 ELF/AAPCS64 实现；实验生成的 C compiler wrapper 将原生编译目标改为 `aarch64-linux-ohos`，并使用 `-fno-emulated-tls` 与 Scoop 的原生 ELF TLS 保持一致。

这不是正式 OHOS target。所有 `.slib`、runtime、缓存及日志放在独立实验目录；其中仍带 Linux target identity 的产物只供本实验使用，不能发布到正常 Linux sysroot。编译器、runtime 和系统库的正式实现均未修改。验证结果与移植边界见[验收记录](../../docs/harmonyos/VALIDATION.md)。

普通 HAP 中的 Skia / GLES、中文、触摸及前后台实验见 [UI 复现步骤](ui/README.md)；正式 UI 后端所需工作见 [UI 移植验证](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)。

## 准备工具

要求 macOS ARM64 宿主、已安装的 HarmonyOS command-line-tools、仓库配套 LLVM 23.1.8，以及 `hdc list targets` 中可连接的 ARM64 设备。本次在 `127.0.0.1:5555` 的模拟器验证；运行前按实际列表选择设备。

在仓库根构建同一 revision 的配套命令。下例采用本次机器上已有的 LLVM SDK 路径；`SCOOP_LLVM_PREFIX` 应指向自己的配套 SDK：

```sh
SCOOP_LLVM_PREFIX="$HOME/repos/scoop-dep/build/package-aarch64-apple-darwin/llvm/installed"
LLVM_SYS_231_PREFIX="$SCOOP_LLVM_PREFIX" \
RUSTFLAGS="-C link-arg=-Wl,-rpath,$SCOOP_LLVM_PREFIX/lib" \
cargo build --release --locked \
  -p scoop -p scoopc -p scoop-linker -p scoop-pm --bins
```

Scoop 的 LLVM 23 与 Rust 自带的 LLVM 版本独立。使用 rpath 配置 Scoop 命令的动态库路径；不要用指向 LLVM 23 的 `DYLD_LIBRARY_PATH` 启动采用另一 LLVM 版本的 rustc。

## 运行

```sh
"$HOME/repos/command-line-tools/sdk/default/openharmony/toolchains/hdc" list targets

python3 spikes/harmonyos/validate.py \
  --sdk-root "$HOME/repos/command-line-tools/sdk/default/openharmony" \
  --llvm-prefix "$SCOOP_LLVM_PREFIX" \
  --work-dir "$HOME/scoop-validation/harmonyos" \
  --device 127.0.0.1:5555
```

`--tools-dir` 可选择另一组配套 Scoop 命令，默认 `target/release`。更换 SDK 或 native compiler 配置时使用新的实验目录。脚本直接引用仓库源码，复用同一实验目录的系统库与编译缓存；不会复制完整 sysroot。

脚本执行以下验证，并将静态链接或平台库构建失败单列为失败结果：

1. OHOS 原生 C 的 pthread 与 TLS，分别使用 SDK 默认 emulated TLS 和原生 ELF TLS。
2. 构建实验用 core、std 和 test 库。
3. release 动态／静态 Scoop 程序的中文及含空格 argv、GC、异常捕获与 finally。
4. 既有 AAPCS64 互调用例的 debug／release 模式，覆盖浮点聚合、间接调用及栈参数。
5. 既有跨 Cone TLS／外部线程 callback 与协程挂起用例，分别运行普通 GC 和定向 moving-GC stress。
6. core consumer 测试 Cone，通过设备上的 `scoop.test` 事件文件核对实际完成数量与失败记录。
7. 单列 `scoop.platform` 的编译结果，记录 SDK 接口差异。

静态链接与平台库编译是移植探测项，失败后继续执行可用的动态程序测试，不计入已通过项。脚本正常结束表示所有必需的动态运行检查已完成；是否具备静态链接与平台库能力，应读取 `results.json` 中各自的状态。完整范围以验收记录为准。

设备程序放在 `/data/local/tmp/scoop-harmonyos-validation/`。`hdc shell` 的进程状态不一定等于远程程序状态，因此脚本显式读取远程退出码并检查预期输出。宿主 `--work-dir/logs/` 保存命令、完整输出及测试事件，`results.json` 保存简短结果。原始日志和二进制不提交到仓库。
