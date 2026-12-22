# HMOS 非 UI 库移植调研

2026-11-29。初始调研基于 `codex/scoop-hmos` 的正式 `aarch64-unknown-linux-ohos` target、core / std / test 和最小 HAP，初始主线基线 `fcbaf4323`。本文整理库的实际依赖、源码与构建入口、设备证据和实施顺序；当前二十七库集合已登记到 `scripts/release.toml`，实现与验收见[基础库接入记录](BASE-LIBRARIES.md)、[HMOS asyncio](ASYNCIO.md)、[TLS / 网络上层](TLS.md)和[终端 / Unix 文件扩展](TERMINAL-OS.md)。首批工具与目标资源状态见[执行方案](EXECUTION-PLAN.md)，UI、图形、窗口、桌面和托盘相关库仍留在 [UI 移植记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)。

platform / concurrent、asyncio 后端、cli / json / math / regex 和 log / log.console 已接通并加入发行集合。PCRE2 的正式 recipe 已完成，math FMA 与 Regex consumer 的验证已闭合，见[基础库接入记录](BASE-LIBRARIES.md)。IDNA / charset / URL / crypto 已接通，原批次的 84 项设备测试和 9 项普通 HAP consumer 通过；文本与 URL 算法现使用普通 Scoop，OpenSSL 保留原生后端；压缩、TLS 系统信任及 HTTP 协议、transport、client / server 均已接通。**HMOS 与 iOS 一样，PCRE2 必须在构建时关闭 JIT。**

## 1. 初始调研实测与适用范围

本节保留正式接入前的实验结果，表内“尚未接入”描述当时状态。当前正式库、资源和 consumer 验证以[基础库接入记录](BASE-LIBRARIES.md)及 [asyncio 验证](ASYNCIO.md)为准。

宿主为 macOS ARM64，Scoop 使用仓库补丁版 LLVM 22.1.8，目标使用 Native SDK 26.0.1.120 / API 26。设备是 ARM64 模拟器，公开 deviceinfo API 返回 `OpenHarmony-7.0.0.105`、API 26，内核为 Linux 5.10.210。普通 HAP 通过当前 `scoop-hmos` 创建与构建，声明 `ohos.permission.INTERNET`，使用 SDK Clang 15.0.4 编译独立 C 探针；Scoop 测试程序使用正式 HMOS target。

| 验证 | 结果 | 能证明的范围 |
| --- | --- | --- |
| 未修改源码的 `scoop.json` release Cone 测试 | 111 项通过 | 正式 target 编译、链接与设备 shell 执行；尚未加入发行集合 |
| 未修改源码的 `scoop.cli` release Cone 测试 | 9 项通过 | 测试通过 `--cone-path` 消费本轮构建的 JSON `.slib` |
| 未修改源码的 `scoop.math` release Cone 测试 | 39 项通过 | 当前选中的测试通过；`test-platform/fused` 尚未选择 `env = "ohos"`，不能算作完整 FMA 验收 |
| `platform` 当前 Linux 集合的原生 C 源码，改用 OHOS SDK 做语法编译 | 40 个文件中 39 个通过 | `native/process.c` 的 `posix_spawn_file_actions_addchdir_np` 缺少 SDK 声明；其余结果不代替链接和运行 |
| `asyncio` 当前 Linux / common 原生源码，改用 OHOS SDK 做语法编译 | 31 个文件通过 | 探针暂借现有 musl `config-host.h`；尚未接通正式 HMOS 配置，不能据此复用 io_uring 后端 |
| PCRE2 10.49，LLVM 22 交叉构建静态库，`PCRE2_SUPPORT_JIT=OFF` | 构建成功 | 独立 CMake 探针，正式 `build_pcre2.py` 仍未接受 HMOS |
| 未修改源码的 `scoop.regex` release Cone 测试，消费上述 PCRE2 | 19 项通过 | 使用正式 Scoop CLI 和 HMOS target；完整 consumer 测试仍待 platform 接通 |
| 上述 PCRE2 的 C 探针，在 shell 和普通 HAP 中执行 | 全部通过 | `PCRE2_CONFIG_JIT == 0`；Unicode、命名捕获、反向引用、后行断言、替换和非法模式错误 |

设备能力探针分别在 HDC shell 与普通 HAP 执行，不能互相替代：

| 能力 | HDC shell | 普通 HAP |
| --- | --- | --- |
| `io_uring_setup` | `-1 / ENOSYS (38)` | `-1 / ENOSYS (38)` |
| `epoll` + `eventfd` | 注册、写入、唤醒、读取通过 | 同样通过 |
| `timerfd` + `epoll` | 设定定时器并收到事件 | 同样通过 |
| `pthread_create` / `join`、`getrandom` | 通过 | 通过 |
| 创建与删除临时文件 | 指定 `/data/local/tmp` 成功 | 使用宿主 `context.cacheDir` 成功 |
| `TMPDIR` / `/tmp` | `TMPDIR=/data/local/tmp`；`/tmp` 不可写 | `TMPDIR=/data/storage/el2/base/cache`；`/tmp` 不存在 |
| `/proc/self/exe` | 当前探针 executable | `/system/bin/appspawn` |
| TCP loopback socket | 创建成功，bind 返回 `EACCES` | 声明 INTERNET 权限后 bind / listen 通过 |
| 公开系统库 | 可加载 deviceinfo、net_ssl | 同样可加载；API 26 链验证入口可解析 |

这些结果确认当前模拟器不能运行现有 io_uring 后端，并为 epoll 后端提供了运行依据。它们没有覆盖完整 TCP 收发、DNS、文件异步语义、进程创建、PTY、后台长连接、系统证书政策或真机差异。HAP 中的 PCRE2 探针也不等同于 Scoop 正则库的全部 consumer 测试。

原始命令、编译日志、Cone 测试事件及 HAP 探针结果保存在仓库外的 `/Volumes/Data/home/chenxu/scoop-validation/hmos-library-research-20261129/`，不提交原始日志或二进制。源码语法探针使用 LLVM 22 的 OHOS target / SDK、`-fPIC -fno-emulated-tls -Wextra -Werror -fsyntax-only`；它不会修改正式 Cone 的目标选择。Regex Cone 测试仅显式提供探针构建的 PCRE2 archive / 头文件，没有修改库源码或扩大正式发行集合。

## 2. 库清单与依赖关系

下表省略共同的 core / std；“工作量”描述相对改动范围，不是工期承诺。路径均以 `sysroot/src/<库名>/Cone.toml` 的实际声明为依据。

| 库或库组 | 生产依赖 / 原生后端 | 必须完成的移植工作 | 相对工作量 |
| --- | --- | --- | --- |
| `scoop.cli`、`scoop.json` | 纯 Scoop | 已加入 HMOS 资源准备与发行；CLI 测试消费正式 JSON | 本批已实现，9 / 111 项设备测试通过 |
| `scoop.math` | `native/hypot.c`、C 数学函数 | 已接通 ohos 的 FMA 测试及数学库声明，并加入发行 | 本批已实现，40 项及 2 项 consumer 通过 |
| `scoop.platform` | POSIX C 与目标相关 Scoop 源码 | 已接通文件、线程、系统信息、随机数和网络；OS 为 Hmos，process / TTY / PTY 留待后续 | 本批已实现，验证见 asyncio 记录 |
| `scoop.concurrent` | platform | 复用既有实现，80 项 HMOS release Cone 测试通过 | 本批已实现 |
| `scoop.log`、`scoop.log.console` | platform；console 还依赖 log | 已加入发行并验证标准流输出；HAP 标准流指向 `/dev/null` | 本批已实现；鸿蒙日志后端明确留待后续 |
| `scoop.regex` | PCRE2-8 | 已接通 JIT 关闭的正式静态库、Cone / consumer 与发行 | 本批已实现，19 项及 3 项 consumer 通过 |
| `scoop.idna` | Rust 文本后端 | 已接通 OHOS Rust 静态库、许可证与消费者 | 已实现，11 项设备测试通过 |
| `scoop.crypto` | JSON、OpenSSL libcrypto | 已接通随机数、算法、密钥、显式证书信任及 JWS/JWK | 已实现，25 项及 5 项 consumer 通过；保持内存库 |
| `scoop.charset` | platform、Rust 文本后端 | 已接通 portable 编码 / Unicode 后端和流能力；测试包含 URL 组合 | 已实现，21 项设备测试通过 |
| `scoop.url` | Scoop URI／IRI、IDNA | 使用普通 Scoop 结构解析、IP 校验、相对引用与公开 consumer | 原实现 22 项设备测试通过；本次迁移需配套重建后重测设备 |
| `scoop.asyncio` | platform、concurrent、OS 事件后端 | 已接入 epoll / eventfd / timerfd；文件、目录和 DNS 复用 blocking pool | 本批已实现，验证及限制见 asyncio 记录 |
| `scoop.compression` | platform、**asyncio**；zstd / zlib-ng / Brotli | 已构建独立 OHOS 依赖，同步与异步接口在同一 Cone 验收 | 已实现；运行范围见基础库接入记录 |
| `scoop.tls` | crypto、platform、OpenSSL libssl / net_ssl | 已接通内存引擎、显式 Store 和 API 26 System；系统信任支持 DNS，IP 显式选择 Store | 已实现；系统版本范围见 TLS 验证 |
| `scoop.tls.asyncio` | tls、asyncio | TLS 传输、取消、关闭和系统验证 worker 流程已验证 | 已实现 |
| `scoop.http` | platform、IDNA、URL、charset、crypto；普通 Scoop 协议／HPACK、zlib-ng／public suffix | 已接通协议核心与内容处理，测试消费 compression | 已实现 |
| `scoop.http.asyncio` | http、asyncio、concurrent、compression | 已验证流、背压、取消及协议与连接的 consumer 组合 | 已实现 |
| `scoop.http.client`、`scoop.http.server` | 上述 HTTP / TLS / 压缩链及 JSON 等 | 普通 HAP 已验证 consumer、监听、HTTP/1、HTTP/2、TLS、文件与流组合 | 已实现；覆盖范围见 TLS 验证 |
| `scoop.terminal`、`scoop.readline` | platform；readline 还依赖 charset | 已提供 ANSI、输入解析、显式流、宿主驱动编辑、历史与补全；控制终端由桌面提供 | 已实现；63 / 36 项 Cone 测试及 HAP 公开接口通过 |
| `scoop.terminal.asyncio` | terminal、asyncio | 已接通显式 AsyncByteSink 的 queue / execute 与短写 | 已实现，3 项 Cone / HAP 测试通过 |
| `scoop.os.nix` | platform、POSIX native | 已接通文件元数据与 FIFO；真实路径权限保留 errno，不开放进程 / 信号 API | 已实现，3 项 Cone 与 2 项 HAP 公开接口通过 |
| `scoop.os.linux` / `macos` / `ios` / `windows` | 各 OS 专属 API | 不扩大为 HMOS 源集合；需要实际鸿蒙公共 API 时再决定相应库入口 | 不随基础移植自动增加 |

生产依赖与测试依赖必须分别处理。例如 HTTP 与 compression 存在测试层面的相互使用，可以先构建生产产物再运行测试，不是生产 Cone 的循环依赖；不能通过跳过这些测试把协议库提前标为完整支持。IDNA、URL、Regex consumer 的线程 / 平台测试也应复用接通后的 platform。

## 3. 原生依赖与各宿主 toolchain 的工作

### 3.1 共享入口

PCRE2、OpenSSL 和 compression 已提供独立的 HMOS recipe；文本与 URL 使用普通 Scoop 系统库构建，区分目标 OHOS 和实际构建宿主。[脚本目标目录](../../scripts/target_catalog.py)通过 `HMOS_NATIVE_TARGETS` 显式接入已完成的 recipes；`NATIVE_TARGETS` 的桌面 / UI 集合保持独立，不能只扩大目标清单就声称所有依赖可用。

- [x] 非 UI 依赖构建脚本已区分实际宿主与目标。不要把 target 的 OS 当成 `platform.system()`，也不要把 `Hmos` 伪装成 `LinuxMusl`；需要补的是现有脚本的实际复用，不是新建通用交叉编译框架。
- [x] 复用各宿主 LLVM 22.1.8 的 Clang / LLD / llvm-ar / llvm-ranlib；显式传 OHOS compiler target、native sysroot、目标头库、PIC 和原生 TLS。CMake / OpenSSL recipes 已采用此配置，Rust 使用独立 OHOS target / PIC；配置测试不能执行 ARM64 目标程序或误用宿主头库。
- [x] [发行配置](../../scripts/release.toml)的 HMOS CPU 已改为工具接受的 `generic`，Armv8-A 的说明留在规范。
- [x] [打包入口](../../scripts/package_toolchain.py)已按 Native SDK → 原生依赖 → 二十七库的顺序接通，静态库、头文件和许可进入 base。仅在 `release.toml` 添加库名还不够。
- [x] 已随各批实际完成的库扩展 `system_cones.hmos`，归档对应静态库、头文件、`.slib` 与许可证；继续复用现有 base / native 组件。

保持当前“一处生产 HMOS 资源、各 host 消费相同结果”的发行方式。增加库不要求 macOS / Linux / Windows 的应用开发者分别编译 OpenSSL、安装 Perl 或重建 Rust 后端。六类 host 的目标选择与资源安装已接入首批工作；macOS ARM64、Linux x86-64 GNU、Windows x86-64 已各用源码配套工具消费同一二十七库归档，综合 HAP 的 97 个入口及独立 TLS 对端验证均通过，见[三宿主矩阵](BASE-LIBRARIES.md#二十七库的三宿主消费)。新版整包与另外三类 host 的实测欠项继续保留，详见[目标清单](TARGET-PLAN.md#3-各宿主的具体清单)。

### 3.2 各依赖 recipe

| 依赖与当前固定版本 | 当前入口 | HMOS 工作与验证 |
| --- | --- | --- |
| PCRE2 10.49 | [build_pcre2.py](../../scripts/build_pcre2.py) | 已接通 OHOS 交叉编译，**显式 `PCRE2_SUPPORT_JIT=OFF`**；正式资源与普通 HAP 的配置 / 解释器 / 并发行为通过 |
| OpenSSL 3.5.9 | [build_openssl.py](../../scripts/build_openssl.py) | 已按 ARM64 ELF 配置接入真正的 OHOS compiler / sysroot / archive 工具；crypto、libssl、显式 Store 与独立对端均已验证；System 另由 net_ssl 适配 |
| Rust 文本后端 0.1.0 | [build_text_backends.py](https://github.com/scoop-lang/scoop/blob/263cbe8f997f33fc643d8755150b4122799778c4/scripts/build_text_backends.py)、[build_rust_text.py](https://github.com/scoop-lang/scoop/blob/263cbe8f997f33fc643d8755150b4122799778c4/scripts/build_rust_text.py) | 已用 `aarch64-unknown-linux-ohos` Rust target、CPU 和 PIC 构建 `no_std + alloc` 后端；静态库和许可证已进入 base，IDNA / charset 的设备及 HAP consumer 通过 |
| URI／IRI | `scoop.url` 普通 Scoop 正文 | 解析、IP 校验、相对引用、序列化与 IDNA 快照；uriparser 的准备脚本、静态库与头文件已退役 |
| zstd 1.5.7、zlib-ng 2.3.3、Brotli 1.2.0 | [build_compression.py](../../scripts/build_compression.py) | 已准备 OHOS archive 与完整头文件，保持 CPU 基线 / PIC 与预共享字典；关闭 Scoop 未公开的 Zstd 训练器，同步和异步组合随 Cone / HAP 验收 |
| public suffix 数据 | HTTP Cone 的 vendored 输入 | 随库原生输入与数据一起编译 / 打包，核对条件与许可证；不另建宿主服务或目标运行时依赖 |

Rust 文本后端的较早 UI 实验已有 OHOS 静态编译依据，见[UI 记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-PORT.md)。实验曾借用 Linux musl 产物目录，正式移植必须改用 HMOS 目标目录；不能把旧实验或热缓存命中当作正式库的消费验收。

### 3.3 正则的明确约束

`scoop.regex` 的生产 manifest 和 C 适配没有必须改成鸿蒙专用算法的部分。当前 `native/compile.c` 会尝试 `pcre2_jit_compile`，`native/match.c` 使用公共 `pcre2_match`；关闭 JIT 的 PCRE2 仍提供失败返回的 JIT stub 和完整解释器。

- HMOS 与 iOS 的 PCRE2 **构建配置必须为 JIT OFF**。不能以运行时 JIT 失败后回退作为交付方式，也不依赖应用取得可执行内存权限。
- 不改变正则语法、Unicode 行为、捕获、回溯、替换或错误映射；无需换引擎或另做降级 API。
- 除构建配置断言外，既有 release Cone 和预编译 Regex consumer 的并发只读等测试已通过。HAP 使用同一正式 archive，普通测试不增加 GC stress。
- 同步[正则规范](../specs/SCOOP-REGEX-SPEC.md)、[库说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.regex/README.md)与实际支持范围。规范约束不意味着 HMOS 资源已随包交付。

## 4. platform：按实际能力接入

主要入口：[Cone.toml](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/Cone.toml)、[系统身份](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/src/system/target.scoop)、[原生身份](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/target.c)、[平台规范](../specs/SCOOP-PLATFORM-SPEC.md)。

HMOS 已选入线程 / 同步、时钟、内存、环境查询、路径与文件、随机数和网络的 Scoop / native 文件及对应测试。process 与终端能力排除在当前源集合外。各目标通过既有 manifest 条件表达支持范围。

本次接入后的合同与后续问题：

1. `OperatingSystem.Hmos` 已在平台规范、Scoop 枚举、C 映射与测试中接通；不因内核来自 Linux 而报告 Linux。
2. 临时目录优先消费目标进程现有 `TMPDIR`。实测 HAP 已提供自己的 cache 路径；`/tmp` 回退在该 HAP 中不存在。应用文件 / 资源的定位使用宿主提供的 `filesDir` / `cacheDir` 等实际路径，不假定 HOME、cwd 或可执行文件旁就是应用可写目录，不硬编码本轮设备路径。
3. `executablePath()` 的现有合同是进程主程序，HAP 中 `/proc/self/exe` 返回 appspawn 与这个合同一致，不能拿它寻找 `libscoop_app.so` 或 HAP 资源。POSIX `systemVersion()` 的现有合同是 uname release，因此会得到 Linux 内核版本；如以后要改为鸿蒙发行版本，应先另行修改合同，不能在接入时悄悄改变语义。诊断探针可通过公开 deviceinfo API 区分 OS 版本与 SDK API。
4. 网络功能须在声明 INTERNET 权限的普通 HAP 内验证。shell 的 bind 权限结果不能代替应用结果；本次已在 HAP 复验所选 DNS、IPv4 / IPv6、错误映射和真实收发用例，完整范围见 asyncio 验证记录。
5. `native/process.c:117` 调用 SDK 未声明的 `posix_spawn_file_actions_addchdir_np`。进程工作目录不能通过全局 `chdir` 回退。先确定普通 HAP 对进程功能的需求与支持范围，再实现正确的目标 spawn 路径或从该目标源集合排除相应公开 API；PTY / job control 一起单列验证。
6. `scoop.log.console` 可以复用标准流，但标准流并不自动等价于 HiLog。需要系统日志集成时，单独定义实际 sink；不为基础移植扩大日志框架。

后续 L6 已将 `scoop.os.nix` 的文件元数据与 FIFO 接入，并分别在 shell / HAP 验证；TTY、PTY 与最小原生 spawn 的运行证据和边界见[终端 / Unix 文件扩展](TERMINAL-OS.md)。`scoop.os.linux` 仍不选入 HMOS，不通过修改 OS 身份开放 Linux API。

## 5. asyncio：epoll 后端已接通

当前 [Linux ring](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/linux/ring.c)要求 io_uring 初始化成功、`IORING_FEAT_NODROP`，以及 ACCEPT / CONNECT / RECV / SEND / RECVMSG / SENDMSG / READ / WRITE / FSYNC / TIMEOUT / ASYNC_CANCEL / POLL_ADD 等 opcode。本轮连 `io_uring_setup` 都返回 ENOSYS，因此“扩大 when.os，再复用 liburing”不能交付当前基线。

现已在原有 backend 划分内增加 HMOS 的 epoll 实现，使用 eventfd 唤醒和 timerfd 定时器。Linux 继续使用 io_uring，Darwin 继续使用 GCD / dispatch source。详细生命周期、源码选择、Linux 先行验证与模拟器结果见 [HMOS asyncio](ASYNCIO.md)。

- [x] 接通独立的 HMOS 配置、native 源集合和 common 后端分支；不借用 musl 配置头。
- [x] 实现 loop 等待 / 唤醒 / timer，以及非阻塞 socket 的接受、连接、读写与 poll 状态转换。
- [x] 复用现有 common 与 blocking worker 能力承接文件、路径、DNS 等操作。普通文件在 epoll 下不具备 io_uring 的异步完成语义，不能机械映射每个请求。
- [x] 保持现有完成一次、取消、迟到完成、close、worker 引用存活期与 Scoop coroutine / GC 合同。不要把异步移植扩展成另一套调度或通用 worker 框架。
- [x] 完成 Linux 原生用例、模拟器原生复验及所选 release Cone / HAP 组合；逐项范围与环境权限限制见验证记录，不将未执行的用例或真机标成已验收。

当前 `scoop.compression` 的同步与异步流在同一个 Cone，生产依赖包含 asyncio。异步依赖和 zstd / zlib-ng / Brotli 目标资源已接通，同步 / 异步组合结果见基础库接入记录；仅构建原生 archive 不代表完整库可发布。若以后确有独立同步压缩的交付需求，应明确设计源码 / Cone 边界，再实施拆分；本轮不增加这项改造。

## 6. TLS：系统信任独立于 OpenSSL 编译

OpenSSL 的内存密码与 TLS 引擎可以独立准备；`scoop.crypto` 不需要系统文件 / 网络依赖，显式 `TrustStore` 可继续使用现有 OpenSSL 验证。默认 `TlsTrustSource.System` 必须按[现有 TLS 规范](../specs/SCOOP-TLS-SPEC.md#8-m54-身份与系统信任)适配，不能复制 Linux 的 CA 路径，也不能用空 TrustStore 或跳过验证代替。

Native SDK API 26 的系统信任接口选择如下：

- `network/netstack/net_ssl/net_ssl_c.h` / `libnet_ssl.so` 的 `OH_NetStack_CreateAndVerifySortedCertChain`，自 API 26.0.0 提供、Stage Model 使用。它接受完整待验证链和 hostname，`caCert == NULL` 使用系统与应用信任配置；返回链由 `OH_NetStack_FreeCertChain` 释放。正式 provider 已使用该接口。
- 同一库 API 12 的 `OH_NetStack_GetCertificatesForHostName` 只能作为进一步调查的入口；不能仅凭“取出证书”宣称等价于系统的完整 TLS 信任政策。更早的单证书校验接口也不能直接代替完整链与名称验证。
- `device_certificate/certmanager/cm_native_api.h` 是访问用户 / 私有凭据的证书管理接口，并带相应权限；它不是此处默认系统根信任的直接替代。

受控证书链已验证 serverAuth、DNS / IP、时间、中间证书、未知 CA、应用信任根 / 固定策略及离线行为。API 26 缺少用途选择，适配层对已验证链补查 serverAuth 与严格通配符；它仍会拒绝合法 IP SAN，因此按已确定的范围先支持 DNS System，IP 显式使用 Store。没有把对端中间证书提升为信任锚，也没有额外 AIA / OCSP / CRL 网络请求。真实用户／管理员信任配置和其他系统版本仍未验收，详细证据见 [TLS 验证](TLS.md)。

实现复用现有装载 / 验证工作与 `WantVerification` 流程：同步调用或 executor worker 执行系统验证，完成后继续同一握手；native certificate callback 内不挂起，不在同一路径机械重复两遍完整链验证。API 基线、名称范围与失败行为已同步 TLS 规范、目标 provider、Cone 系统链接声明和测试。

系统信任测试用隔离测试配置，不修改开发设备的真实信任设置，不依赖公网站点作为成功条件。系统验证失败保留原生原因，不能自动换成更宽松的验证方式。

## 7. 建议实施批次与交付判据

| 批次 | 工作 | 完成判据 |
| --- | --- | --- |
| L1：低依赖库 | cli / json / math，PCRE2 关闭 JIT 的正式 recipe 与 regex；补齐准备 / 发行入口 | 所属测试在 HMOS 通过，math 包含 fused 测试；platform 已可用，Regex consumer 仍须实际验收 |
| L2：平台基础与共享原生资源 | platform 的实际支持子集，concurrent、log、log.console；Rust 文本与 OpenSSL 的目标 recipe | HMOS 身份正确，HAP 目录 / 线程 / 随机数 / 网络原语通过；各依赖生成真正的 OHOS archive |
| L3：文本与内存协议能力 | IDNA、charset、URL、crypto；构建 HTTP 协议库 | 所属测试和可运行 consumer 通过；HTTP 依赖 compression 的完整测试随 L5 闭合 |
| L4：异步后端 | HMOS epoll / eventfd / timerfd、阻塞工作、请求与取消生命周期 | 现有 asyncio API 的实际支持集通过所属测试与 HAP 验收，无 io_uring 依赖 |
| L5：压缩、TLS 与网络上层 | compression；TLS System 适配；tls.asyncio、http / http.asyncio、client / server | 使用受控 CA、loopback 和明确权限的 HAP，完成协议、取消、关闭、前后台及依赖组合验收 |
| L6：终端与 OS 扩展 | terminal、readline、terminal.asyncio、确有需求的 Unix / HMOS 原语 | shell / HAP 的支持范围分别明确，TTY / PTY / spawn 各自有运行证据 |

原生依赖准备与 platform 调整可以分别推进；TLS 系统政策调研也可以先于 L4。批次表达依赖和交付边界，不要求串行等待所有低风险工作，更不把 UI 引入其中。

L1–L6 的本轮支持集合均已实现：平台 / 并发、标准流日志、文本 / crypto、epoll 后端、压缩 / TLS / HTTP 上层，以及宿主驱动的终端数据处理和 Unix 文件扩展。各批实际执行的测试范围见[基础库记录](BASE-LIBRARIES.md)、[asyncio](ASYNCIO.md)、[TLS](TLS.md)和[终端 / OS](TERMINAL-OS.md)。process / TTY / PTY 仍从 HMOS 源集合排除；鸿蒙专用日志后端已明确留待后续，不作为当前标准流日志库的交付前提。

每批遵循 spec 先行及[编程材料更新工作流](../scoop-programming/UPDATE-WORKFLOW.md)：修改实际受影响的规范、manifest、脚本、库说明与示例；新增普通 API 行为测试放所属 Cone，跨产物 / ABI / CLI 才使用必要 fixture。三类已实测 host 已复用同一份二十七库 HMOS 资源完成消费验证，不逐个应用重建依赖。真机、其他宿主和完整发行包的未验收项单独保留。
