# Linux 工具链与应用部署

## Scoop 0.1.2 的基线

| 用途 | 最低验证环境 | 使用条件 |
| --- | --- | --- |
| GNU 宿主工具链与安装器 | Ubuntu 22.04，glibc 2.35 | 安装器 0.6.1。编译和链接需要系统开发文件，可安装 `build-essential`。 |
| GNU 命令行程序 | Ubuntu 20.04，glibc 2.31 | 构建时选择 20.04 的同架构 C sysroot。C++ 和其他原生依赖也要适配目标系统。 |
| musl 命令行程序 | musl 1.2.2 构建环境 | 默认静态链接。显式动态模式需要部署机提供对应架构的 musl 加载器。 |
| 异步 I/O 与桌面 | 另按所用库的要求 | 仍要求 Linux 6.1 和可用的 io_uring，或相应桌面组件所需的 GTK 4.18 与 libadwaita 1.4。 |

### 部署到 Ubuntu 20.04

在 22.04 上安装对应的 GNU 目标。为 `FOCAL_SYSROOT` 准备目标架构的 `libc6`、`libc6-dev`、`linux-libc-dev`、`libgcc-s1`、`libgcc-9-dev`、`libstdc++6` 和 `libstdc++-9-dev`。把各 deb 的目录结构解到同一根下，将其中指向绝对路径的库链接改为指向该根内文件的相对链接。可参考[发行验证脚本](../../scripts/check_linux_deployment.sh)。

```sh
scoop build ./my-app --release --native-sysroot "$FOCAL_SYSROOT" -o ./my-app-linux
readelf -W --version-info ./my-app-linux
```

直接使用发行包中的 runtime。默认链接会使用本机开发文件，即使编译器在 22.04 上构建，也不能保证应用在 20.04 上运行。切换 `--native-sysroot` 路径时会自动选择对应的构建缓存。如果原地替换同一路径下的 SDK，需清理受影响的缓存。发布前在目标环境验证最终程序和实际加载的动态库。普通 GNU 链接为 LLVM libunwind 显式提供 `-lpthread` 和 `-ldl`，C++ 继续用配套驱动和 libgcc_s。

### amd64 原生重建与验证

2026-12-19 在 Ubuntu 22.04.5 容器中，从 [scoop-support](https://github.com/scoop-lang/scoop-support) 的 LLVM 22.1.8 源码和项目补丁完整重建 LLVM、Clang、LLD、LLDB、libunwind 和 compiler-rt profile。使用 Clang 14、CMake 3.22、SWIG 4.0.2 与 CPython 3.13.18。Scoop 0.1.2 候选包包含 GNU 和 musl 目标。

- 解包换目录后通过 SDK 和工具链烟测。在只增装 build-essential 与 musl-tools 的 22.04 环境中，用已发布的 scoop-install 0.6.1 从本地清单安装 GNU 工具链并追加 musl。随包 Python 与共享库在内的宿主工具最高需要 GLIBC_2.35。22.04 自带的 patchelf 0.14.3 在重写 liblldb 的依赖后导致 ncurses 版本解析错误，改用 0.19.3 重新打包后通过。
- 验证 API 查询、LSP 初始化、LLDB 命令行以及 GNU 和静态 musl 的 DAP 源码断点、回溯、GC 后的局部变量和继续执行。GNU 和 musl 各通过 161 项 core 消费者测试与 5 个适用的 CLI fixture。GNU 动态、musl 动态和静态的异常展开测试通过。
- 在同一项目中交替使用 22.04 默认配置和 20.04 sysroot。修复前，切换后可能复用要求 GLIBC_2.34 的默认程序。修复后，默认缓存和显式 `--cache-dir` 下的跨 Cone 用例均随配置切换，最高符号版本依次为 GLIBC_2.34、2.17、2.34、2.17。后两次均未重新调用编译器。
- 将同一批程序分别放到 Ubuntu 20.04.6 容器和运行 Ubuntu 5.4.0-216 内核、glibc 2.31 的 QEMU 虚拟机执行。使用 20.04 sysroot 的跨 Cone C 互操作、GC 与异常、C++ 清理、平台库文件与线程及传输组合用例，以及静态 musl 程序均通过。平台库使用随仓库固定的 scoop-base-cones 源码。默认链接的 GNU 对照程序需要 GLIBC_2.34，在 20.04 上按预期无法启动。
- 以上范围不含第三方 registry 原生归档、完整桌面或旧内核异步 I/O。发行工作流分别在 x86_64 和 AArch64 上从实际安装目录复测宿主及 GNU 部署。

## 0.1.1 的实际依赖

原始对照使用 [Scoop 0.1.1](https://release.scoop-lang.org/versions/0.1.1.toml)、scoop-install 0.6.0 和 scoop-support v22.1.8-2。检查了两个架构各 123 个带 glibc 引用的宿主 ELF，用 `readelf -W --dyn-syms` 和 `readelf -W --version-info` 区分符号引用、版本需求与弱引用，并实际运行入口。amd64 的执行验证在原生 Linux 上完成，ARM64 使用本地原生架构容器。

| 组件 | 观察结果 |
| --- | --- |
| `scoop`、`scoopc`、`scoop-link`、PM、LSP 与独立安装器 | 引用 `pidfd_spawnp`、`pidfd_getpid` 的 GLIBC_2.39 版本。amd64 的版本需求带 WEAK，22.04 能启动部分命令但有警告。ARM64 的版本需求没有 WEAK，Debian 12 上安装器和主命令都无法启动。 |
| 随附 LLVM、Clang 和 libstdc++ | 需要 GLIBC_2.38。amd64 的 `scoopc` 在 22.04、Debian 12 均启动失败。 |
| LLDB 与 DAP | `liblldb` 引用 `sqrtf@GLIBC_2.43`，另有终端接口要求 2.42。两个架构在 24.04 上均重现。 |
| GNU runtime | 发行归档的 `runtime.a` 引用 `__isoc23_fscanf` 和 `__isoc23_strtoul`。同一测试在 24.04 生成的 GNU 程序要求 GLIBC_2.38，放到 22.04 运行失败。只改目标 sysroot 也会在链接时缺符号。 |

## 早期应用验证（0.1.1）

以 24.04 为编译宿主，先使用原包，再用 `--native-sysroot` 选择旧版开发文件，并用 `--runtime-root` 编译同一提交的 runtime。后者用到了源码树的 vendor 与配套 LLVM unwind 头。保留发行包的 core、libunwind 和编译器。所有程序使用 release。测试用临时目录，未改编译器或 runtime 源码。

下例复现 22.04 的核心用例。构建目录内的 `program` 和 `machine` 来自同一份 [cli-program](../../tests/fixtures/driver/linux/cli-program/) 拷贝。开发用 Scoop sysroot 需包含 `vendor/{libbacktrace,ryu}` 和 `lib/<triple>/unwind/include`，目标 C sysroot 使用同架构的 22.04 开发头、启动对象、GCC 和系统库。最后将程序放到目标系统执行。

```sh
scoop build ./program --release --native-sysroot "$JAMMY_SYSROOT" \
  --runtime-root "$SCOOP_SOURCE/runtime" -o "$PWD/cli-jammy"
readelf -W --version-info ./cli-jammy
```

- [跨 Cone 用例](../../tests/fixtures/driver/linux/cli-program/program/src/main.scoop)调用原生 C，执行显式 GC、异常抛出和捕获。[C++ 用例](../../tests/fixtures/compiler-correctness/native-cxx/values/)验证混合编译和退出清理。[平台库组合用例](https://github.com/scoop-lang/scoop-base-cones/tree/7302c1a207ef97b448bfbeb607b865b6825248b04f7af7f9465aeaab6df34c71/src/scoop.platform/test-posix/consumer/platform-integration)在临时可执行 Cone 中调用原测试正文，覆盖文件、随机数、线程、子进程、TCP、UDP 和数据传输。
- 22.04 开发环境生成的三个用例最高引用 GLIBC_2.34，在 22.04 和 Rocky 9 的 amd64、ARM64 容器运行通过。amd64 的平台库用例也在 Debian 12 上通过。这不能推导出宿主工具也能用 2.34，实测 22.04 amd64 自带的 `libgcc_s.so.1` 引用了 GLIBC_2.35。
- [GNU 非 C++ 链接](../../compiler/toolchain/src/final_link/linux.rs)在 libunwind 后列出 libc、libm、pthread 和 libgcc。旧环境还需由 libdl 提供 `dladdr` 和 `dlsym`，它们自 [glibc 2.34 起并入 libc](https://sourceware.org/pipermail/libc-announce/2021/000032.html)。用临时 C 驱动追加 `-ldl` 后，20.04 的两个架构均通过。C++ 走自己的驱动和 libgcc_s。amd64 若在 20.04 本机开发，系统 GNU ld 2.34 还不接受[链接探测](../../compiler/toolchain/src/final_link/linux/probe.rs)用的 `--dependency-file`。22.04 的 ld 2.38 支持该参数。
- amd64 用 18.04 开发文件生成的核心用例最高引用 GLIBC_2.17，在 18.04 和 CentOS 7 容器均能运行。平台库在 18.04 编译失败，[进程实现](https://github.com/scoop-lang/scoop-base-cones/blob/7302c1a207ef97b448bfbeb607b865b6825248b04f7af7f9465aeaab6df34c71/src/scoop.platform/native/process.c#L117)使用 `posix_spawn_file_actions_addchdir_np@GLIBC_2.29`。CentOS 7 容器共用宿主的新内核，未验证 3.10 内核。
- 24.04 的 musl 1.2.4 工具链在两个架构都能构建静态和显式动态核心用例，二者在 22.04 的 musl 1.2.2 上运行通过。静态用例也通过了 Rocky 9 和 20.04。musl 目标仍不支持 C++ 和 GTK 桌面。

## 内核验证

用 QEMU 启动发行版 amd64 内核，配最小 initramfs、对应 glibc 和回环网络。单独执行 [tasks](https://github.com/scoop-lang/scoop-base-cones/blob/7302c1a207ef97b448bfbeb607b865b6825248b04f7af7f9465aeaab6df34c71/src/scoop.asyncio/examples/tasks.scoop) 与 [tcp_echo](https://github.com/scoop-lang/scoop-base-cones/blob/7302c1a207ef97b448bfbeb607b865b6825248b04f7af7f9465aeaab6df34c71/src/scoop.asyncio/examples/tcp_echo.scoop)，并调用库的[实际 ring 初始化和能力检查](https://github.com/scoop-lang/scoop-base-cones/blob/7302c1a207ef97b448bfbeb607b865b6825248b04f7af7f9465aeaab6df34c71/src/scoop.asyncio/native/linux/ring.c)。其中 20.04 的开发头缺少 liburing 所用的 `linux/openat2.h`，异步程序另配 22.04 的 Linux UAPI 头，保留 20.04 的 glibc。

| 内核 | GNU 核心和静态 musl | 平台库组合用例 | 两个异步示例 |
| --- | --- | --- | --- |
| Ubuntu 4.15.0-213 | 通过 | 未测 | 未测 |
| Ubuntu 5.4.0-216 | 通过 | 通过 | 均失败，能创建队列，但没有 NODROP，也取不到操作探测结果 |
| Debian 5.10.0-32 | 通过 | 通过 | 均通过 |
| Ubuntu 5.15.0-208 | 通过 | 通过 | 均通过 |
| Debian 6.1.0-50 | 通过 | 通过 | 均通过 |

在 5.4、5.10、5.15、6.1 上分别复用了同一套 20.04 和同一套 22.04 程序。5.10 是本次通过的最低测试点。下调[异步规范](https://github.com/scoop-lang/scoop-base-cones/blob/main/docs/specs/SCOOP-ASYNCIO-SPEC.md)前仍要测文件、取消竞态、PTY、压力场景和 ARM64。容器策略也可能禁用 io_uring。普通 GC 使用 [MADV_FREE](../../runtime/src/platform/os/linux.c)，该操作[自 Linux 4.5 提供](https://man7.org/linux/man-pages/man2/madvise.2.html)，没有据此推算整套系统的内核下限。

## 桌面与发行改动

- [Debian 13 的 GTK](https://packages.debian.org/trixie/libgtk-4-dev) 和 [libadwaita](https://packages.debian.org/trixie/libadwaita-1-dev) 已达到当前门槛。Ubuntu 24.04 实测是 4.14.5 和 1.5.0，22.04 软件源提供 4.6.9 和 1.1.7。暂不建议为 22.04 的系统桌面降级。
- 在 24.04 amd64 将临时副本的 GDK 版本宏上限改为 4.14 后，窗口、桌面、托盘和 Surface 的 50 个原生源文件中，只有[键盘标签查询](https://github.com/scoop-lang/scoop-ui/blob/7e0042fe9d56703247d8bf30a357b1896bb74429dd2b01fc4caac01db1000d94/src/scoop.window/native/linux/key_labels.c#L17)缺少 [GTK 4.18 引入的接口](https://docs.gtk.org/gdk4/method.Device.get_active_layout_index.html)。临时走已有的按键事件布局分支后，50 个文件都能编成对象。首次按键前或外部切换布局后，缓存值可能过期，仍须满足[快捷键标签语义](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-WINDOW-SPEC.md)。未测试完整 Skia、X11、Wayland 和辅助功能。
- registry 中的原生依赖和 Skia 等第三方 C++ 归档仍需按各自的 ABI 与系统依赖验证。工具链和 SDK 在现代 runner 上使用 22.04 容器构建，以避免依赖[即将退役的 Ubuntu 22.04 runner](https://github.com/actions/runner-images/issues/14254)。
