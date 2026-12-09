# HMOS asyncio 后端与验证

2026-11-29。目标为 `aarch64-unknown-linux-ohos`，Native SDK 26.0.1.120 / API 26。实现复用现有 `LoopOwner`、协程执行器、完成批次、缓冲区借用及 managed blocking pool，增加原生 [epoll 后端](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.asyncio/native/epoll)。合同见[异步 I/O 规范 11.7](../specs/SCOOP-ASYNCIO-SPEC.md#117-hmos-就绪后端)。

## 支持范围与准备

HMOS 的异步基础由 core、std、test、platform、concurrent 和 asyncio 组成；当前完整发行集合见 `scripts/release.toml` 与[基础库接入记录](BASE-LIBRARIES.md)。按[准备说明](../../scripts/README.md)构建预编译资源；应用显式依赖 `scoop:scoop.asyncio:0.1.0`，使用已有的 `eventLoop().run` 或 `asyncRuntime().run`。这些根入口会等待作用域内的任务和资源退出，应该从允许阻塞的宿主调用中进入。

HMOS 源集合提供 timer、文件、目录、DNS、TCP / UDP、SOCKS5 客户端握手和多 worker 的 `AsyncRuntime`。`scoop.platform` 提供所需的路径、流、内存、线程、时钟、随机数和网络；目标身份为 `OperatingSystem.Hmos`。进程、TTY / PTY、TLS / HTTP 和 Scoop UI 留待后续，不向 HMOS 暴露缺少实现的 API。

普通 HAP 在 `module.json5` 声明 `ohos.permission.INTERNET`。可写文件位置使用宿主传入的 files/cache 路径，临时文件沿 `TMPDIR` 的 POSIX 规则；本次 HAP 已由系统设置为应用 cache 目录。SDK 的系统版本、内核 release 和应用版本是不同信息，`systemVersion()` 保持返回内核 release。

首个 `scoop-hmos` 模板仍是最小 ArkTS / NAPI / Scoop 动态库计数器。本次验证的 NAPI 异步工作只负责调用业务测试，不构成新的 ArkTS / UI 宿主适配器。

## 后端边界

- **epoll** 使用 level-triggered 模式。非阻塞 socket 真正返回 `EAGAIN` 后才登记等待；读写方向共享一个 fd 注册。完成某一方向不会丢掉反向等待。TCP 批次可以直接返回实际完成的非阻塞传输。
- **eventfd** 汇合外线程命令及 blocking worker 完成。发布和消费在同一个 mutex 边界内更新提示状态，允许合并唤醒；有限批次未排空时继续 rearm。
- **timerfd** 使用 `CLOCK_MONOTONIC`，保存完整截止时间，按可表示区间等待。零时长直接完成，长时长和取消不提前恢复协程。
- **文件 / 目录 / DNS** 复用原有 blocking pool。取消正在执行的操作仍等真实返回后释放借用，保留已传输的字节和真实错误。
- **关闭与取消** 由 owner 串行处理。取消尚未执行的就绪请求会移除相应订阅；已完成 syscall 的结果不被后来的取消覆盖。关闭先退休请求及 fd，再经原有批次释放稳定存储。

`EventLoopHost` 借用的 `ReadableDescriptor` 是 **epoll descriptor**，因此 socket、timer 和 eventfd 都能使宿主观察到可读。宿主只监听它，不读取或关闭它。只提供 eventfd 会遗漏没有后台收集线程的 socket / timer 通知。

Linux 正式目标继续使用 io_uring；本次 Linux 验证通过私有 C 构建宏选择同一份 epoll 源码，没有新增公开后端选择开关，也不把 HMOS 标成 Linux 或 musl。

## 验证方法

先在 `ssh nuc12` 的 Linux x86-64 上构建同一原生后端，验证文件位于 `~/repos/scoop-hmos-epoll-20261129`。六组原生用例覆盖 timer / 长期限 / 64 项批次、合并与跨线程唤醒、TCP 取消保留数据、背压下的双向等待与关闭、UDP 空包与截断、worker 真实退休。使用 `-Wall -Wextra -Werror`、AddressSanitizer 和 UndefinedBehaviorSanitizer；构建命令见[原生测试说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/test-native/README.md)。

Linux 通过后，同一组 C 用例由 SDK Clang 编译进普通 HAP，在 ARM64 模拟器逐组运行。随后用 Scoop 的 LLVM 22.1.8、正式 HMOS target 和正常预编译 `.slib` 验证 Scoop 层。设备为 `OpenHarmony-7.0.0.105` / API 26，内核为 Linux 5.10.210。

## 验证结果

| 环境与范围 | 结果 |
| --- | --- |
| Linux x86-64，同一 epoll 原生后端 | 6 组全部通过；ASan / UBSan 与泄漏检查无报错 |
| HMOS ARM64，普通 HAP 内原生后端 | 同一 6 组全部通过 |
| HMOS 正式预编译资源 | 6 个基础库及 4 种 runtime 变体准备成功；platform、asyncio 的生产 C 与测试 C 通过目标编译检查 |
| `scoop.platform` | 108 项编译成功；102 项在设备 shell 通过，6 项网络用例在 HAP 通过 |
| `scoop.concurrent` | 80 项在设备 shell 全部通过 |
| `scoop.asyncio` | 186 项编译成功；选取的 98 项在设备 shell 全部通过，另以 HAP 复验 26 项 Scoop 用例 |
| macOS 回归 | 48 项 event-loop、5 项文件路径与 1 项文件传输用例全部通过 |
| 资源准备与打包规则 | 8 项 prepare-sysroot、5 项 package-toolchain 测试全部通过 |
| HMOS API 文档 | platform、concurrent、asyncio 文档生成成功；公开 `OperatingSystem.Hmos` / `AsyncRuntime`，不公开 TTY / PTY 入口 |

HAP 的 32 项 Scoop 用例包括上述 26 项 asyncio 和 6 项 platform 网络用例，分批验证通过。它们复用已有测试方法体，经普通 `native-app` 动态库和 NAPI 异步工作调用；覆盖 IPv4 / IPv6、DNS、TCP / UDP、空包与截断、64 路并发连接、跨执行器 I/O、moving GC、长定时器取消、宿主通知及文件操作。这不是把完整 `scoop test` runner 嵌入 HAP，也不代表全部 186 项 asyncio 用例均已在设备运行。

### 应用权限边界

本模拟器的 HDC shell 在绑定网络 socket 时返回 `EACCES`；声明 `ohos.permission.INTERNET` 的普通 HAP 可完成网络用例。因此网络验收在 HAP 中进行，不用 shell 的权限代替应用权限。

普通 HAP 的 cache 目录中，绝对目标和相对目标的符号链接创建均返回 `EACCES`。文件传输和普通目录删除不依赖符号链接，相关测试已分离该前置条件；原有符号链接移动 / 删除合同继续在桌面测试中覆盖。新增 HMOS 用例接受系统允许的真实操作，或在系统拒绝时断言 `PermissionDenied`、原始 POSIX 错误和未被修改的目标。三项受影响的用例复验均通过，后端保持实际系统错误，没有通过更改系统策略或复制文件替代符号链接。

### 未覆盖范围

本次尚未验证真机、低于 API 26 的 SDK / 系统、完整 asyncio 测试集合及 Scoop UI。TLS / HTTP 和其他未纳入 HMOS 基础集合的库仍按[后续库移植清单](LIBRARY-PORT.md)推进。Linux 验证只针对同一原生 epoll 后端；正式 Linux 目标继续使用 io_uring，本次对它完成了共享 C 源码的编译回归检查。

完整原始日志、测试事件及临时 HAP 工程留在仓库外；本文只维护结果概要和限制。
