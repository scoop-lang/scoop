# iOS 系统库移植实施计划

首个交付目标是让普通 Scoop 应用在 UIKit 场景内读写 SQLite、发起 HTTPS 请求、下载到应用容器，并能取消传输。随后交付前台 HTTP 服务及适用于移动宿主的 Unix 文件和终端接口。设备目标为 `aarch64-apple-ios`，模拟器目标为 `aarch64-apple-ios-sim`，最低部署版本沿用 iOS 17.0。

2026-11-29 的基线是两个目标各有 32 个预编译系统 Cone。下面跟踪另外 18 个 Cone 的去向，以及已交付的 `scoop.platform`、`scoop.asyncio` 和 `scoop.window.asyncio` 需要补齐或回归的能力。SQLite 和 Markdown 由独立仓库交付，用作真实消费者。两个目标现已各选入 43 个系统 Cone。下方复选框跟踪实现和模拟器验收，签名 iPhone 的验收项目单独记录。[50 个 Cone 的清单与实验结果](LIBRARY-GAPS.md) · [iOS 目标合同](../specs/SCOOP-IMPL-SPEC.md#282-ios-native-app-与-xcframework)

## EventLoop 沿用 Darwin 的 Grand Central Dispatch 后端

iOS 已经选入 macOS 使用的 `native/darwin/{loop,host,request,timer,wait}.c`。每个 loop 有自己的串行 I/O 队列和非阻塞通知管道。UIKit 通过 `attachUIKitScene` 将 `MainDispatchHost` 挂在主队列上，由 dispatch 读事件唤醒 Scoop 处理完成记录。`EventLoopSession`、任务取消和场景断开后的关闭流程已经接通。应用可通过同一循环调度计时器，解析主机名，读写文件和目录，并收发 TCP、UDP。[目标源码选择](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/Cone.toml) · [Darwin 循环](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/loop.c) · [主队列监听](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/host.c) · [UIKit 场景接入](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window.asyncio/platform/ios/application.scoop)

| 接入点 | 实施时的改动 |
| --- | --- |
| Scoop 接口和完成事件 | 两个 Apple 目标共享流、文件、地址、socket 和完成解码实现，保留字节数、EOF、新句柄、目录项、地址、解析错误、数据报及短读写的实际进度。桌面接口里与 `Command`、TTY 和 PTY 关联的部分继续按目标选源。[共享 I/O 解码](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/native_loop.scoop) |
| 文件、目录和 DNS | 复用现有 `BlockingTaskPool` 执行可能阻塞的系统调用，完成后通过已有通知管道唤醒所属 loop。排队时取消可撤回工作，运行中的系统调用由 worker 收尾后再释放借用。UIKit 主线程继续处理事件。[阻塞任务提交](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/loop/native_blocking.scoop) · [文件 I/O](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/common/file_io.c) · [DNS](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/common/resolve.c) |
| TCP、UDP 和关闭 | 复用 Darwin 的非阻塞 socket 路径。TCP 批量读写先尝试系统调用，遇到 `EAGAIN` 再等待 dispatch 读写事件。单次操作取消后，按实际传输量更新缓冲区，解除借用并在所属 loop 恢复一次。关闭端点时，等待在途请求和 source 的取消回调结束，再关闭 fd。将普通 socket 的关闭路径与 `scoop_terminal_close` 的桌面依赖拆开，macOS 继续选入 TTY 和 `TARGET_OS_OSX` 下的进程监听。[端点关闭](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/endpoint.c) · [socket 的读写与取消](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/socket_io.c) · [Apple Dispatch Sources](https://developer.apple.com/library/archive/documentation/General/Conceptual/ConcurrencyProgrammingGuide/GCDWorkQueues/GCDWorkQueues.html) |

前后台切换与场景断开分别验收。切后台再返回时仍在同一场景中继续处理已就绪的结果；场景断开时 `requestClose()` 取消所属任务，宿主继续服务主队列，直至监听移除并收到一次 `onClosed`。前台 HTTPS 下载按上述生命周期处理。需要进程挂起期间继续的系统传输，在有调用方时通过后台 `URLSession` 单独接入。[宿主关闭合同](../specs/SCOOP-ASYNCIO-SPEC.md#114-取消借用与最终关闭) · [现有 iOS 计时与取消用例](../../tests/ios-native-app/asyncio/cone/src/app.scoop) · [Apple 网络 API](https://developer.apple.com/documentation/technotes/tn3151-choosing-the-right-networking-api)

## 实施批次

- [x] **1. 异步资源、字节流和 SQLite。** 在 `scoop.asyncio` 的 iOS 源集合选入 `src/resources.scoop` 和 `src/streams.scoop`，交付 `AsyncCloseable`、`useAsync`、`AsyncByteSource` 和 `AsyncByteSink`。独立的 `scoop.db`、`scoop.db.sql`、`scoop.db.sqlite` 只需其中的资源关闭接口即可消费现有 executor。用安装包构建应用，在容器文件中建表、事务写入，关闭后重开并核对数据。用独立 `scoop.markdown` 解析标题作为已交付文本依赖的对照。[资源关闭](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/resources.scoop) · [字节流](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/streams.scoop) · [SQLite 与 Markdown 实验](LIBRARY-GAPS.md#在两个-sdk-上验证了什么)

- [x] **2. 同步网络和系统随机数。** 此批可与第 1 批并行。`scoop.platform` 选入 `src/net`、POSIX resolver 和四份地址、socket、解析 C 源，补上基于 `SecRandomCopyBytes` 的 iOS 熵源。验收 `IpAddress`、`IpNetwork`、`localhost` 解析、IPv4/IPv6 回环 TCP 半关闭、UDP 报文边界，以及 `SystemRandom` 对空区间和指定区间的填充。[网络 API](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.platform/src/net/) · [平台库规范](../specs/SCOOP-PLATFORM-SPEC.md)

- [x] **3. 压缩、HTTP 协议及异步流适配。** `scoop.compression` 依赖第 1 批的流，`scoop.http` 使用第 2 批的 IP 地址，`scoop.http.asyncio` 消费两者。让现有 CMake 准备脚本为两个 SDK 各自产出 zstd、zlib-ng 和 Brotli 的头文件及五个静态归档；HTTP/1 与 HTTP/2 协议及 HPACK 随普通 Scoop Cone 编译。用安装包核对压缩往返与截断输入、分块输入的 HTTP/1 消息、内存中完整的 HTTP/2 请求和响应，并让异步协议层实际在字节流上收发正文。此批可先于异步 socket 交付。[压缩准备](../../scripts/build_compression.py) · [HTTP 协议规范](../specs/SCOOP-HTTP-SPEC.md)

- [x] **4. 同步 TLS。** 第 2 批完成后即可推进 `scoop.tls`。沿用 `scoop.crypto` 已有 OpenSSL 构建，将同目标的 `libssl.a` 加入组件，并为 iOS 选入已有 Security、CoreFoundation 和 Apple 系统信任后端。用本地 TLS 服务验证显式 CA 成功、主机名错误和不受信根失败；另用设备信任的有效证书验证系统信任成功。[TLS 清单](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/Cone.toml) · [Apple 验证后端](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/native/verification_darwin.c) · [TLS 规范](../specs/SCOOP-TLS-SPEC.md)

- [x] **5. GCD 循环上的异步文件、目录和 TLS。** 在第 1 批基础上开放 `EventLoop.openFile`、读取与写入、文件位置与同步、元数据、目录枚举、临时文件、移动和删除。用容器文件完成读写、重命名和枚举，在读写途中取消或关闭，核对缓冲区进度和句柄释放。第 4 批交付后接入 `scoop.tls.asyncio`，用异步流完成握手并实际读取 CA 文件，覆盖调研中 `openFile` 的首个失败点。[异步文件规范](../specs/SCOOP-ASYNCIO-SPEC.md#91-文件与目录) · [异步 TLS 入口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls.asyncio/src/context.scoop)

- [x] **6. GCD 循环上的异步 DNS、TCP、UDP。** 以第 1、2 批为基础，与第 5 批共享完成解码的改动。接入按主机名连接、IPv4/IPv6 候选连接、既有 SOCKS5 适配、监听与接受、流式读写和 UDP。以回环验证短传输、EOF、UDP 截断；取消一次正等待数据的读，随后关闭场景，核对回调线程、单次恢复与 `onClosed`。在 macOS 回归 socket 关闭及同代码路径的 TTY 会话。[Darwin socket 后端](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/socket_create.c) · [TCP 与取消用例](https://github.com/scoop-lang/scoop-base-cones/tree/main/src/scoop.asyncio/tests/tcp) · [既有宿主验证方法](../../tests/ios-native-app/README.md)

- [x] **7. 前台 HTTPS 客户端。** 集成第 3～6 批，交付 `scoop.http.client`。用独立测试服务让 UIKit 应用请求 HTTPS JSON、解压响应、下载到容器文件，核对磁盘缓存命中和中断后的范围续传。取消一次传输后再次请求，验证旧任务已关闭、新请求仍能完成；另覆盖协商 HTTP/2 的请求。客户端可独立于第 8 批验收。[客户端用法](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/README.md) · [缓存与下载合同](../specs/SCOOP-HTTP-CLIENT-SPEC.md)

- [x] **8. 前台 HTTP 服务端。** 同样消费第 3～6 批，交付 `scoop.http.server`。应用在回环地址的临时端口监听，用独立客户端请求路由与文件响应，验证 HTTP/1、HTTP/2 和有活动连接时停止服务；场景关闭后可重新绑定端口。[服务端入口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/server.scoop) · [连接与停机合同](../specs/SCOOP-HTTP-SERVER-SPEC.md)

## Unix、终端和操作系统专有库

以下工作可以独立于 HTTPS 客户端推进。表中列出主线七个网络与压缩 Cone 以外的其余 11 个 Cone。

| Cone | 状态 | 计划与完成条件 |
| --- | --- | --- |
| `scoop.os.nix` | 已交付并通过真机验收 | 模拟器和签名 iPhone 应用在各自容器的临时目录中核对了 stat 与 lstat 的结果，也创建了 FIFO 并读回其文件类型。其他路径受沙箱权限约束，失败时保留原始 errno。[Unix 文件接口](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.os.nix/src/files.scoop) · [OS 规范](../specs/SCOOP-OS-SPEC.md#unix-文件系统) |
| `scoop.terminal` | 已交付 | 移植内存输入解析、按键事件和 ANSI 命令编码。按目标分开依赖控制终端的 `TerminalSession.open()`、raw mode 与尺寸查询。用移动端消费者解析分段转义序列并写出预期字节，完成最终链接，覆盖调研发现的 TTY 符号依赖。[输入解析示例](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/examples/parse_input.scoop) · [TTY 声明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/platform/desktop/internal/platform/native.scoop) |
| `scoop.terminal.asyncio` | 已交付 | 第 1 批与终端命令子集完成后，交付现有 `AsyncByteSink.queue/execute`。用应用提供的 sink 验证写入顺序和 flush。`AsyncTerminalSession.open()` 依赖 `openTty`，由具备控制终端的目标提供。[异步输出](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal.asyncio/src/output.scoop) |
| `scoop.readline` | 已交付 | 基于终端事件子集移植 `Editor.start` 驱动的编辑会话、历史与显式字节流上的 `readLineFrom`。用按键编辑一行 Unicode 文本，并用输入输出流验证提交与 EOF。自动打开控制终端和挂起进程的入口按桌面目标选取。[编辑器](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.readline/src/editor.scoop) · [终端适配](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.readline/platform/desktop/terminal/terminal.scoop) |
| `scoop.desktop`、`scoop.ui.component.desktop` | 桌面专用 | 桌面窗口命令、Dock 和菜单绑定归现有桌面宿主。移动端文件选择、通知有实际调用方时，从对应 UIKit 场景接入系统服务，分别验收选择或取消、通知动作回调。[移动端接口取舍](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/IOS-PORT.md#三个库的接口取舍) |
| `scoop.tray`、`scoop.ui.component.tray` | 桌面专用 | 系统托盘及其控件按提供托盘的桌面目标交付。iOS 的应用动作由现有窗口和控件承载。[托盘规范](https://github.com/scoop-lang/scoop-ui/blob/main/docs/specs/SCOOP-TRAY-SPEC.md) |
| `scoop.os.linux`、`scoop.os.macos`、`scoop.os.windows` | 各 OS 专用 | 分别按 Linux 事件计数器、macOS 目录事件、Windows 注册表的所属系统交付。iOS 专有能力已有 `scoop.os.ios` 入口。持久文件与缓存目录可先由 Foundation 宿主传入；调用方需要保存凭据时，再为 Keychain 的写入、读取与删除制定库合同。[OS 扩展规范](../specs/SCOOP-OS-SPEC.md) · [iOS 目录桥接](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/ios_directories.m) |

## 每批如何交付

1. 先在所属库规范写明本批 iOS 公开接口、适用条件和错误行为，再改 Cone 源码选择与实现。公开写法随该批同步到声明、示例和编程材料。[编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)
2. 新 Cone 在同一批加入 `system_cones.ios`。需要原生依赖时同步两端准备、组件打包和对应许可。用安装后的 `ios` 组件编译消费应用，确保设备与模拟器分别链接本目标的归档。[发布清单](../../scripts/release.toml) · [开发 sysroot 准备](../../scripts/build_target.py) · [组件打包](../../scripts/package_toolchain.py) · [许可收集](../../scripts/package_licenses.py)
3. 普通库行为复用所属 Cone 的 release 测试。涉及 SDK、UIKit 主队列、应用容器或签名的行为用现有 `native-app` 宿主；改动 Darwin 共用实现时运行对应 macOS 回归。模拟器运行、设备交叉链接和 iPhone 实际运行分别记录。首个完整 HTTPS 下载在签名设备上验收一次，覆盖系统信任、前后台恢复与场景关闭。[宿主测试](../../tests/ios-native-app/README.md) · [设备构建及运行](https://github.com/scoop-lang/scoop-ios#命令)

## 验收记录

实现提交为 `11293361a`。安装两端的预编译组件后，已有的 `--asyncio` 主队列计时与取消宿主，以及 `--ui` 的 XCUITest 控件交互用例，均在同一模拟器通过。[宿主入口](../../tests/ios-native-app/verify.py) · [控件交互用例](../../tests/ios-native-app/interaction/InteractionTests.swift)

- 两个目标各构建 43 个 release 系统库。两套切片分别链接本目标的 OpenSSL、zstd、zlib-ng 和 Brotli。网络应用的 XCFramework 对两端均只导出 `scoop_app_init`。[发行配置](../../scripts/release.toml)
- 从组装并解压的 iOS 组件构建独立消费者。模拟器宿主用 `scoop-database`（`8734043a04`）在应用容器的 SQLite 文件中建表、提交事务，关闭后重开并读回预期的 42。同一应用用 `scoop-markdown`（`bff90d2711`）解析出一级标题。设备切片和宿主均已交叉链接。
- 13 个移植或扩展的系统库在 iOS 模拟器的 release 测试中完成 1,320 个用例，覆盖同步与异步回环网络、短读写与取消、压缩和解析错误、信任失败、磁盘缓存、范围续传、连接停机以及无控制终端的行编辑。macOS 的 asyncio、TLS、HTTP 服务端、terminal 和 readline 等 7 个库另通过 537 个用例，包含桌面 TTY、PTY 和 OpenSSL 互操作。
- iPhone 18 Pro 模拟器（iOS 27.2）中的 UIKit 场景通过 ALPN 协商 HTTP/2，读取 Gzip JSON 并命中磁盘缓存，再经 HTTP/1.1 读取文件。下载在途时切到「设置」，切回同一进程后核对容器中的文件内容。关闭场景时，挂起的 TCP 读在主线程取消，资源释放后收到一次关闭通知。用默认系统信任向 `https://example.com/` 下载成功。容器内 stat、lstat 和 FIFO 创建也成功。[可复跑的宿主及真机参数](../../tests/ios-native-app/README.md#uikit-场景中的-https-与文件)
- [x] **签名 iPhone。** 2026-11-29 在 iPhone 13 Pro Max（iOS 27.2.1）上验证。回环 HTTPS 文件下载进行中切到主屏，再激活同一进程，落盘内容与原文件一致。随后用设备的默认系统信任下载百度首页，两次复测均返回 HTTP 200，写入 17,143 字节，与容器内的文件大小一致。容器内 stat、lstat 和 FIFO 创建成功。关闭场景时，挂起的 TCP 读在主线程取消，收到一次 `onClosed`，应用以状态码 0 退出。[设备复跑步骤](../../tests/ios-native-app/README.md#uikit-场景中的-https-与文件) · [百度测试地址](https://www.baidu.com/)
