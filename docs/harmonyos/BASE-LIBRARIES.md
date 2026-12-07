# HMOS 基础库接入与验证

HTTP 协议的早期 nghttp2／llhttp 接入记录保留为历史。当前 HTTP/1、HTTP/2 和 HPACK 已迁入普通 Scoop，正常 HMOS base 配方不再准备或打包这两项，[迁移设计](../http-backend/DESIGN.md)记录本轮实现与验证范围。

2026-11-29。正式目标为 `aarch64-unknown-linux-ohos`，宿主使用补丁版 LLVM 22.1.8，目标使用 OHOS Native SDK 26.0.1.120 / API 26。首批 target 和跨宿主工具见[执行方案](EXECUTION-PLAN.md)，平台、并发与 epoll 后端见 [asyncio 验证](ASYNCIO.md)，后续依赖见[库移植清单](LIBRARY-PORT.md)。

## 当前集合

`scripts/release.toml` 已登记二十七个库：core、std、test、platform、concurrent、asyncio、cli、json、math、regex、log、log.console、idna、charset、url、crypto、compression、http、tls、tls.asyncio、http.asyncio、http.client、http.server、terminal、terminal.asyncio、readline、os.nix。它们由正式 `prepare_sysroot.py` 准备，并复用原有 base / native 组件；默认 `scoop-hmos` 工程模板仍只使用最小动态库桥接。TLS 的系统信任和网络上层见[独立记录](TLS.md)，终端数据处理与 Unix 文件扩展见[支持范围](TERMINAL-OS.md)。

本批 cli / json / log / log.console 复用现有实现。math 加入 OHOS 数学库声明及 fused FMA 测试。regex 使用同一 PCRE2-8 10.49 静态引擎，语法、Unicode、捕获、替换与并发只读合同不变。

后文的十二库、十六库和十八库为各历史批次的实际组件数量；二十三库 TLS 批次的证据见 [TLS 记录](TLS.md)。当前二十七库资源已准备，新增四库的 105 项 release Cone 测试与普通 HAP 的 91 项公开接口复验通过，详见[终端与 OS 验证](TERMINAL-OS.md)。

## 二十七库的三宿主消费

同一个正式 base 归档含二十七库、四种 runtime、原生 archive、头文件与许可证。三个宿主分别解压到含空格的安装目录，配合公共 runtime 头、同一套 OHOS 目标资源和各自可执行的 LLVM 22.1.8 / Command Line Tools 26.0.1.290，在本机经 `scoop-hmos build/run` 构建 HAP；Linux / Windows 通过 SSH 转发 HDC，构建未转交 macOS。每次只由一个宿主连接同一 ARM64 API 26 模拟器。

| 构建宿主 | 综合 HAP | 独立 TLS 对端 | TLS 互通 |
| --- | ---: | --- | ---: |
| macOS ARM64 | 97 / 97 | Python OpenSSL 4.1.0 | 10 / 10 |
| Linux x86-64 GNU (`nuc12`) | 97 / 97 | Python OpenSSL 3.5.5 | 10 / 10 |
| Windows x86-64 | 97 / 97 | Python OpenSSL 3.5.9 | 10 / 10 |

97 个入口由终端 / Unix 文件的 91 项与 TLS / HTTP 的 6 个组合入口组成。10 次独立 TLS 1.2 / 1.3 互通和 HTTP/1.1 / HTTP/2 × 明文 / TLS 四组包含在后 6 个入口内，不重复计为额外 HAP 测试。网络组合还覆盖 DNS / IP、SNI、ALPN、客户端证书、gzip、SSE、Range、WS / WSS。Scoop 使用正式目标 OpenSSL 3.5.9，表内版本是各宿主独立对端的版本。

三个宿主各 6 项工具 Rust / CLI 测试也通过。该矩阵验证源码配套工具消费共享组件，不代替新版整包发行 / 安装验收；另外三类已登记宿主、真机与其他系统版本仍未验收。原始日志与结果位于仓库外 `scoop-validation/hmos-cross-host-20261129/`；远程副本位于各宿主验证日志目录。

## PCRE2 正式资源

`build_pcre2.py --target aarch64-unknown-linux-ohos` 在 macOS、Linux 或 Windows 上使用宿主 LLVM；`--cc` 或 `LLVM_SYS_221_PREFIX` 选择 Clang，相邻 `llvm-ar` / `llvm-ranlib` 生成 ARM64 archive。`--native-sysroot` 指向 OHOS SDK 的 `sysroot`，省略时使用目标 prefix 的 `native/sysroot`。Windows 使用 Ninja。

CMake 明确采用交叉编译配置，compiler target 为 OHOS，头库来自指定 sysroot；CPU 为 `generic`，使用 PIC 与原生 ELF TLS。`PCRE2_SUPPORT_JIT=OFF` 是构建配置，不依赖运行时尝试失败。发行生产节点在准备 `.slib` 前构建该静态库，base 归档包含 `libpcre2-8.a`、`include/pcre2.h` 和 PCRE2 许可。SDK 的宿主工具不进入目标资源包。

按[脚本说明](../../scripts/README.md)先准备 Native SDK / PCRE2，再准备正式 sysroot。未变化输入复用原生产物；本次复用验证保留真实源码、工具和输出，确认输出 mtime 未变化。

## 设备验证

模拟器为 ARM64 `OpenHarmony-7.0.0.105` / API 26。全部使用 release，普通库测试在设备 shell 执行并核对完整测试事件：

| Cone | 通过数 | 本批重点 |
| --- | ---: | --- |
| `scoop.json` | 111 | 解析、数据模型、序列化与错误 |
| `scoop.cli` | 9 | 消费正式 JSON 资源 |
| `scoop.math` | 40 | 包含 OHOS 的 fused FMA 溢出语义 |
| `scoop.regex` | 19 | 消费正式 PCRE2 资源 |
| `scoop.log` | 10 | 日志门面、并发与 provider |
| `scoop.log.console` | 4 | 格式化、调用位置与标准流写入 |
| math consumer | 2 | 预编译数学库消费 |
| regex consumer | 3 | 预编译公开 API、Unicode 快照与多线程只读查询 |

共 198 项通过。普通 HAP 另外复验 6 项：直接查询正式 archive 的 `PCRE2_CONFIG_JIT == 0`、上述 3 项 Regex consumer 方法体、FMA 和 ConsoleLogProvider 集成。HAP 使用正常 Scoop 动态库与 NAPI 异步工作，不把测试 runner 嵌入业务库。

该 HAP 的 `/proc/self/fd/1` 和 `/proc/self/fd/2` 均指向 `/dev/null`；日志调用与格式化通过，标准流不会自动成为 HiLog。鸿蒙专用日志后端按后续独立工作处理，不属于本批验收。

资源准备与打包规则的 16 项 Python 测试通过；十二库、四种 runtime、PCRE2 归档 / 头文件及许可已由实际 base 组装入口生成组件。将该归档解压到含空格的安装目录，配合公共 runtime 头和同一 Native SDK，重新构建 / 安装 HAP，6 项复验仍全部通过。原始日志与测试事件保留在仓库外；不再使用的临时工程和旧组件在各批完成后清理。

该批新增依赖脚本在 macOS ARM64 实测；扩展库的 Linux / Windows 消费已由上面的二十七库矩阵补齐，其他三类宿主、完整发行 CI、低于 API 26 的系统和真机不据此标为已验收。原有三宿主最小 HAP 验证范围保持见执行方案。

## 文本与 crypto 正式资源

第二批接通 Rust 文本后端、uriparser 1.0.2 和 OpenSSL 3.5.9。此段保留原设备验收背景；当前文本与 URL 算法已迁移到普通 Scoop，URI 原生准备入口不再使用。三个 recipe 均接受独立 HMOS target，实际构建宿主可为 macOS、Linux 或 Windows；发行仍由 macOS ARM64 节点生产一次，其他宿主的应用消费同一份目标资源。Windows 的 CMake 使用 Ninja，OpenSSL 使用 MSYS Perl / Make / shell，普通应用不需要这些维护依赖。

Rust 使用 `aarch64-unknown-linux-ohos` 的 `no_std + alloc` 后端、目标 CPU 和 PIC；本次维护构建使用 Rust 1.99.0，实际 target 和标准库已安装。URI / PCRE2 共用 OHOS CMake 参数，Clang target、SDK sysroot、PIC、原生 TLS 和 LLVM archive 工具均显式选择；配置探测只编译静态目标，不执行 ARM64 程序。uriparser 的 `reallocarray` 符号检查在这种探测下会误报，因此为 HMOS 关闭该项，使用上游已有的 checked allocation 路径。

OpenSSL 的配置名为 `linux-aarch64`，实际 C 编译使用 OHOS triple / sysroot 和原生 TLS；保留上游汇编、线程、默认 provider 与既有静态构建选项，不引入动态 provider module。base 组件包含文本 / URI / PCRE2 archive、所需头文件、OpenSSL `libcrypto.a` / `libssl.a` 及各依赖许可；不携带含构建目录的 OpenSSL pkg-config 元数据。crypto 提供随机数、算法、密钥、JWS/JWK 和显式 X.509 TrustStore；该批未覆盖的 TLS 系统信任现已单独接通，见 [TLS 验证](TLS.md)。

第二批在同一 ARM64 模拟器运行 release Cone 测试：

| Cone | 通过数 | 覆盖 |
| --- | ---: | --- |
| `scoop.idna` | 11 | IDNA、Punycode、公开 consumer 与并发 |
| `scoop.charset` | 21 | 编码、流、Unicode、NFC、URL 组合与并发 |
| `scoop.url` | 22 | 解析、构造、序列化、resolve、codec 与网络主机转换 |
| `scoop.crypto` | 25 | 随机数、摘要、MAC、AEAD、密钥、签名、证书及 JWS |
| crypto consumer | 5 | 公开产物、所有权、默认参数、显式信任及 JWS 组合 |

共 84 项通过。普通 HAP 另复验 9 个已有 consumer 方法体：IDNA、charset、两个 URL consumer 和五个 crypto consumer；全部通过，包括普通应用环境下的随机数和密钥生成。没有将系统 CA 信任计入显式 TrustStore 验证。

28 项相关 Python 规则测试完成，26 项通过、2 项依平台条件跳过。正式 base 组装入口生成十六库及全部原生资源和许可；将组件搬迁到含空格目录，补入公共 runtime 头并配合同一 Native SDK 后重新构建安装 HAP，9 项仍全部通过。其他宿主的新增资源消费已随最终集合统一验收。原始测试事件和日志位于仓库外。

## 压缩与 HTTP 协议资源

第三批接通 nghttp2 1.70.0、zstd 1.5.7、zlib-ng 2.3.3 和 Brotli 1.2.0，正式 base 扩至十八库。`build_nghttp2.py` 与 `build_compression.py` 接受 `--native-sysroot`，复用 OHOS CMake 配置；需要配置 C++ / ASM 的上游项目同样选择目标 Clang，不借用宿主编译器。Windows 选择 Ninja 和实际宿主的 patch 工具。CPU 为 `generic`，保持 PIC、原生 TLS 以及 zlib-ng 的运行时指令探测。

Zstd 的上游字典训练器使用 SDK 缺少的 `qsort_r`。Scoop 规范不提供训练 API，因此 HMOS recipe 使用上游 `ZSTD_BUILD_DICTBUILDER=OFF`，保留全部压缩 / 解压与预共享字典能力。nghttp2 保留完整协议核心；llhttp 与 public suffix 数据按原来的 Cone 输入编译。base 同时打包各静态库、完整头文件及许可，不包含上游应用、测试或构建目录元数据。

同一 API 26 ARM64 模拟器上的 release 验证：

| 库 | shell | 普通 HAP | 结论 |
| --- | ---: | --- | --- |
| `scoop.compression` | 48 / 49 | 剩下 1 项真实 TCP 上传 / 下载、gzip / zstd 与取消 consumer 通过 | 全部 49 项已在适用环境执行；包含字典、同步 / 异步生命周期和边界 |
| `scoop.http` | 314 / 314 | HTTP/1、HTTP/2 未发送流拒绝 / GOAWAY 确认、WebSocket 压缩帧 consumer 复验通过 | 内存协议与内容处理测试全部通过 |

普通 HAP 合计 8 项，还包含五种格式的多线程增量编码、同步文件流和 RawDeflate 消息；声明 INTERNET 权限，文件使用应用 TMPDIR。测试直接消费正式组装后置于含空格目录的十八库 base 组件、公共 runtime 头与同一 Native SDK，全部通过。HAP 执行已有 consumer 方法体，未嵌入完整测试 runner；没有将 HTTP 协议验证计为 TLS 或 HTTP transport 已完成。

27 项相关 Python 规则测试完成，25 项通过、2 项按平台条件跳过。本批所需原生资源均已在 macOS ARM64 真实交叉构建；扩展后的 Linux / Windows 消费已在整组资源完成后统一验收，其他宿主和真机限制保持不变。
