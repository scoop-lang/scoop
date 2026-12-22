# iOS 系统库的移植缺口

HTTP 的旧 native 依赖描述属于下文历史基线；当前源码与发行配方使用普通 Scoop 的 HTTP/1、HTTP/2 和 HPACK，[迁移设计](../http-backend/DESIGN.md)记录本轮实现与实际验证平台。

本文保留移植前的调查结果。现行两个 iOS 目标各交付 43 个系统 Cone，移植范围与模拟器、真机的验收结果见[实施计划](LIBRARY-PORT-PLAN.md#验收记录)。

2026-11-29 核对 `main`（`d1417f602`）。`sysroot/src` 下有 50 个顶层系统 Cone，iOS 组件为设备和模拟器各选入同样的 32 个。本机已安装的 `0.0.0-dev.20261129`（`78b5c6c96`）两端也各有这 32 份 `.slib`。该基线下的普通应用能处理文件、JSON、URL 和密码学数据，最大的缺口是异步文件、网络及其上层的 HTTP 客户端。[系统库清单](../../scripts/release.toml) · [目标准备](../../scripts/prepare_sysroot.py) · [iOS 组件打包](../../scripts/package_toolchain.py)

## 已交付的 32 个 Cone

下表省略共同的 `scoop.` 前缀。两个目标分别是 `aarch64-apple-ios` 和 `aarch64-apple-ios-sim`，默认部署下限为 iOS 17.0。

| 数量 | Cone | iOS 应用可用的范围 |
| ---: | --- | --- |
| 15 | `core`、`std`、`test`、`cli`、`charset`、`concurrent`、`crypto`、`idna`、`json`、`log`、`log.console`、`math`、`os.ios`、`regex`、`url` | 两端均有预编译产物。本轮用安装包链接同一个 `native-app`，在模拟器实际核对了 JSON 字段、正则匹配、国际化域名的 URL 解析及 SHA-256 摘要。`os.ios` 的现有公开入口是 UIKit 应用的 `isProtectedDataAvailable()`。[iOS 扩展](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.ios/src/app.scoop) |
| 2 | `platform`、`asyncio` | `platform` 提供同步文件、目录、字节流与缓冲、线程同步、时间及应用目录。`asyncio` 提供事件循环、executor、挂接主队列、定时与取消。iOS 的 `EventLoop` 当前只有 `executor`、`sleep` 和 `schedule`。两个库的源码选择决定了下游能编译哪些接口。[平台清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/Cone.toml) · [异步清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/Cone.toml) · [iOS EventLoop](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/platform/ios/event_loop.scoop) |
| 15 | `graphics`、`graphics.svg`、`graphics.text`、`icons.lucide`、`surface`、`window`、`window.asyncio`、`ui`、`ui.component`、`ui.style` 和 `ui.style.{fluent,liquidglass,macos,material,shadcn}` | 已有 Gallery、窗口和控件的模拟器与真机记录。Gallery 的延时任务使用上述事件循环。[UI 移植及验收](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/IOS-PORT.md) · [宿主验证入口](../../tests/ios-native-app/README.md) |

## 组件外的 18 个 Cone

| 数量 | Cone | 实际缺口与使用场景 |
| ---: | --- | --- |
| 1 | `compression` | 内存、同步流和异步流在同一 Cone。当前编译先报缺少 `AsyncCloseable`、`AsyncByteSink` 等类型。两个目标还需准备 zstd、zlib-ng 和 Brotli 及其头文件。[Cone 清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.compression/Cone.toml) · [压缩后端](../../scripts/compression_backends.py) |
| 2 | `http`、`http.asyncio` | 协议层的 Cookie 域处理引用 `platform.net.IpAddress`，当前导入失败。HTTP/1 随源码编译 llhttp，HTTP/2 链接 nghttp2，EventStream 的 CRC32 链接 zlib-ng。异步协议层需要普通异步字节流和压缩，可以先于 TCP 客户端交付。[协议层清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/Cone.toml) · [Cookie 域实现](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/src/cookie/domain.scoop) · [CRC32 入口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/native/eventstream.c) · [异步协议清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.asyncio/Cone.toml) |
| 2 | `tls`、`tls.asyncio` | 同步 TLS 的 IP 对端名同样引用 `IpAddress`。OpenSSL 的 iOS 准备脚本已生成 `libcrypto.a` 和 `libssl.a`，组件目前只装前者。系统信任后端及 Security、CoreFoundation 的清单条件只选 macOS。异步 TLS 的 CA 文件重载还调用 `EventLoop.openFile`。[OpenSSL 准备](../../scripts/build_openssl.py) · [TLS 清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/Cone.toml) · [CA 文件入口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls.asyncio/src/context.scoop) |
| 2 | `http.client`、`http.server` | 两端都消费上述协议、压缩和 TLS 库。客户端另需异步 DNS/TCP、代理连接、重试抖动用的 `SystemRandom`，以及磁盘缓存、断点下载用的异步文件和目录。服务端还需要监听、接受连接及文件响应。前台请求可以用独立测试服务验收，实施客户端不用等待服务端移植。[客户端清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/Cone.toml) · [重试延时](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/src/retry/delay.scoop) · [磁盘缓存](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/src/cache/disk.scoop) · [服务端清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/Cone.toml) |
| 1 | `os.nix` | 当前只为 macOS/Linux 选择源码。现有 C 后端的 `stat`、`lstat` 和 `mkfifo` 通过了两个 iOS SDK 的语法检查。若应用需要 Unix 元数据或 FIFO，还需在应用容器中验证成功路径与实际错误。[Unix 文件实现](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.nix/native/files.c) · [公开接口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.nix/src/files.scoop) |
| 3 | `terminal`、`terminal.asyncio`、`readline` | `terminal` 在模拟器目标可从源码编出 `.slib`，但调用 `TerminalSession.open()` 的应用链接时缺少 `_scoop_platform_terminal_close`。终端会话、异步 TTY 和行编辑依赖终端设备或作业控制。内存里的 ANSI 命令与输入解析可由终端模拟器类应用按需复用。[终端原生声明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/platform/desktop/internal/platform/native.scoop) · [内存输入解析示例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/examples/parse_input.scoop) · [Readline 规范](../specs/SCOOP-READLINE-SPEC.md) |
| 4 | `desktop`、`tray`、`ui.component.desktop`、`ui.component.tray` | 桌面窗口集成、系统托盘及相应组件。移动端文件选择或通知有不同的宿主入口，已有 UI 方案记录了按实际调用方接入的范围。[移动端接口取舍](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/IOS-PORT.md#三个库的接口取舍) |
| 3 | `os.linux`、`os.macos`、`os.windows` | 各自提供 Linux 事件计数器、macOS 目录事件和 Windows 注册表，按所属操作系统交付。[操作系统扩展规范](../specs/SCOOP-OS-SPEC.md) |

## 在两个 SDK 上验证了什么

实验使用 Xcode 27.2、arm64 和最低部署版本 17.0。原型在仓库外选择已有源码、准备依赖，沿用现有编译器、runtime 和 `native-app` 的 C ABI，以 release 配置构建。通过 `simctl spawn` 在 iOS 27.2 模拟器进程执行宿主，设备切片验证到宿主链接。

| 实验 | 调整与观察 |
| --- | --- |
| 同步网络 | 在 `platform` 的临时清单中为 iOS 选入 `src/net`、`platform/posix/resolve.scoop` 与四份原生源 `socket_addresses.c`、`socket_open.c`、`socket_io.c`、`resolve.c`。现有 Scoop API 在模拟器解析 `localhost`，通过 IPv4 和 IPv6 回环分别完成 TCP 收发与半关闭、UDP 报文收发。对应设备宿主也链接成功。Apple 将 BSD socket 列为复用跨平台代码的可行途径。[平台网络源码](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.platform/src/net/) · [Apple TN3151](https://developer.apple.com/documentation/technotes/tn3151-choosing-the-right-networking-api) |
| SQLite 与 Markdown | 独立库 `scoop.db` 在原组件上首先报找不到 `AsyncCloseable`。仅将 `scoop.asyncio` 的 `src/resources.scoop` 选入 iOS，原有 `scoop.db`、`scoop.db.sql`、`scoop.db.sqlite` 即可一起构建。模拟器在内存库中建表、插入 41、查询 `a + 1` 得到 42，并用 `useAsync` 关闭资源。独立的 `scoop.markdown` 直接消费已安装的系统库即可在模拟器解析一级标题。两种宿主都完成了设备链接。[异步资源接口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/resources.scoop) · [数据库源码基线](https://github.com/scoop-lang/scoop-database/tree/8734043a0405e0731b286d65d36184743b21977d/packages) · [Markdown 源码基线](https://github.com/scoop-lang/scoop-markdown/tree/bff90d27116c55c4aea824b7083fa60dd978c5b2/scoop.markdown) |
| 压缩和 HTTP 编解码 | 在同步网络和异步资源关闭的基础上，再选入 `scoop.asyncio` 的 `src/streams.scoop`。沿用仓库固定的上游源码、补丁和静态库配置，用 CMake 的 `iOS`、对应 SDK、arm64 和 17.0 构建 nghttp2、zstd、zlib-ng、Brotli。两端均生成所需的六个原生归档，分别抽取对象核对 Mach-O 平台与部署版本。`compression`、`http`、`http.asyncio` 均生成两端的 `.slib`。模拟器完成 zstd、gzip、Brotli 的字节往返，解出 HTTP/1.1 请求并读到结束事件，也从 nghttp2 客户端读到 HTTP/2 连接前言。[异步字节流](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/streams.scoop) · [压缩准备脚本](../../scripts/build_compression.py) |
| 同步 TLS 与系统信任 | 在目标开发库中使用已有的 `libssl.a`，为 iOS 选入已有 Apple 验证源与两个系统 framework。模拟器通过 TCP 连接本地 TLS 服务。显式信任测试 CA 且名称为 `localhost` 时握手成功，错误的主机名得到验证失败，使用系统信任时同一张自签证书也被拒绝。在同一原型上构建 `tls.asyncio`，首个错误定位到 `context.scoop` 的 CA 文件重载，iOS 的 `EventLoop` 缺少 `openFile`。[Apple 验证后端](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/native/verification_darwin.c) · [Apple 信任评估接口](https://developer.apple.com/documentation/security/sectrustevaluatewitherror%28_%3A_%3A%29) |

异步传输还有两处需要改源码。iOS 的完成事件当前只解码计时成功和 POSIX 错误，文件和网络还会返回字节数、EOF、新句柄、地址和数据报。现有 Darwin 后端的文件、socket 与 dispatch 等 18 份候选 C 源通过了两个 SDK 的语法检查，但共享端点关闭函数仍引用 `scoop_terminal_close`。接入文件和网络时应按实际资源类型关闭，并保持 UIKit 主循环上的取消、唤醒及资源回收。[基线 iOS 完成事件](https://github.com/scoop-lang/scoop/blob/d1417f6028637dc245367f9bd5bc93b9640f6769/sysroot/src/scoop.asyncio/platform/ios/completion.scoop) · [已有 I/O 完成事件](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/native_loop.scoop) · [Darwin 端点关闭](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/endpoint.c)

系统随机数是另一处小改动。现有 `random.c` 在两个 iOS SDK 上均编译失败，缺少 `<sys/random.h>`。改用 `SecRandomCopyBytes(kSecRandomDefault, …)` 的 C 探针在两端链接成功，在模拟器请求 32 字节得到成功状态。它可以在原有 `SystemRandom` 接口下提供 iOS 熵源。`crypto.secureRandomBytes` 已有独立的 OpenSSL 实现。[平台熵源](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/random.c) · [crypto 随机接口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.crypto/src/digest.scoop) · [Apple 随机数接口](https://developer.apple.com/documentation/security/randomization-services)

还有两项与存储直接相关的 iOS 专有接口。当前目录桥接提供应用主目录和临时目录。应用给持久数据库选 Application Support、给可清理的下载选 Caches 时，可由宿主用 Foundation 取得目录再传入 `Path`。登录凭据的 Keychain 读写目前也需要宿主接入 Security。它们与已有 50 个 Cone 的目标移植分开计数。[iOS 目录桥接](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/ios_directories.m) · [Apple 文件存储位置](https://developer.apple.com/documentation/foundation/using-the-file-system-effectively) · [Apple Keychain Services](https://developer.apple.com/documentation/security/keychain-services)

## 建议的移植顺序

各批的依赖、GCD 后端调整、验收条件及进度见 [iOS 系统库移植实施计划](LIBRARY-PORT-PLAN.md)。

1. **先交付可独立使用的存储和同步网络。** 为 iOS 选入异步资源关闭和字节流、同步网络，补上 `SystemRandom`。以应用容器内的 SQLite 文件关闭再打开、IPv4/IPv6 回环收发和随机缓冲区填充验收。SQLite 可以先于整个网络栈交付。
2. **交付压缩、协议和同步 TLS。** 将两种 SDK 的原生构建接入准备脚本，在 iOS 组件中加入六个归档、`libssl.a` 及对应 Cone。用安装包构建消费应用，复验压缩、HTTP 消息和 TLS 验证，再补完整 HTTP/2 请求与响应、系统信任成功的握手。[iOS 准备入口](../../scripts/build_target.py) · [打包入口](../../scripts/package_toolchain.py)
3. **贯通前台 HTTPS 请求与下载。** 接入异步文件、目录、DNS 和 TCP，复用现有 Darwin 后端和 UIKit 事件循环。验收应用用 `scoop.http.client` 请求 HTTPS JSON、解压响应、下载到容器文件，并取消一次传输。用本地测试服务覆盖证书错误和取消后关闭。需要应用退到后台甚至挂起后仍能继续的系统下载时，Apple 提供独立的 background `URLSession`。[客户端用法](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/README.md) · [Apple 网络 API 与后台传输](https://developer.apple.com/documentation/technotes/tn3151-choosing-the-right-networking-api)
4. **按调用方补监听和平台扩展。** 有嵌入式服务需求时验证 `http.server` 在前台绑定回环地址、接受请求和停止。UDP 异步收发、Unix 文件扩展及移动端系统服务各自按实际用例验收。需要 SDK、宿主生命周期或设备交互的部分可沿用现有 iOS 宿主。[宿主用例](../../tests/ios-native-app/README.md)
