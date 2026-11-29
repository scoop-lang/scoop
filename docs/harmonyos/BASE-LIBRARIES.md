# HMOS 基础库接入与验证

2026-11-29。正式目标为 `aarch64-unknown-linux-ohos`，宿主使用补丁版 LLVM 22.1.8，目标使用 OHOS Native SDK 26.0.1.120 / API 26。首批 target 和跨宿主工具见[执行方案](EXECUTION-PLAN.md)，平台、并发与 epoll 后端见 [asyncio 验证](ASYNCIO.md)，后续依赖见[库移植清单](LIBRARY-PORT.md)。

## 当前集合

`scripts/release.toml` 已登记十六个库：core、std、test、platform、concurrent、asyncio、cli、json、math、regex、log、log.console、idna、charset、url、crypto。它们由正式 `prepare_sysroot.py` 准备，并复用原有 base / native 组件；默认 `scoop-hmos` 工程模板仍只使用最小动态库桥接。

本批 cli / json / log / log.console 复用现有实现。math 加入 OHOS 数学库声明及 fused FMA 测试。regex 使用同一 PCRE2-8 10.49 静态引擎，语法、Unicode、捕获、替换与并发只读合同不变。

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

资源准备与打包规则的 16 项 Python 测试通过；十二库、四种 runtime、PCRE2 归档 / 头文件及许可已由实际 base 组装入口生成组件。将该归档解压到含空格的安装目录，配合公共 runtime 头和同一 Native SDK，重新构建 / 安装 HAP，6 项复验仍全部通过。原始日志、测试事件和临时 HAP 工程保留在仓库外。

本批新增依赖脚本在 macOS ARM64 实测；Linux / Windows 的本批资源消费矩阵、其他三类宿主、完整发行 CI、低于 API 26 的系统和真机不据此标为已验收。原有三宿主最小 HAP 验证范围保持见执行方案。

## 文本与 crypto 正式资源

第二批接通 Rust 文本后端、uriparser 1.0.2 和 OpenSSL 3.5.9。三个 recipe 均接受独立 HMOS target，实际构建宿主可为 macOS、Linux 或 Windows；发行仍由 macOS ARM64 节点生产一次，其他宿主的应用消费同一份目标资源。Windows 的 CMake 使用 Ninja，OpenSSL 使用 MSYS Perl / Make / shell，普通应用不需要这些维护依赖。

Rust 使用 `aarch64-unknown-linux-ohos` 的 `no_std + alloc` 后端、目标 CPU 和 PIC；本次维护构建使用 Rust 1.99.0，实际 target 和标准库已安装。URI / PCRE2 共用 OHOS CMake 参数，Clang target、SDK sysroot、PIC、原生 TLS 和 LLVM archive 工具均显式选择；配置探测只编译静态目标，不执行 ARM64 程序。uriparser 的 `reallocarray` 符号检查在这种探测下会误报，因此为 HMOS 关闭该项，使用上游已有的 checked allocation 路径。

OpenSSL 的配置名为 `linux-aarch64`，实际 C 编译使用 OHOS triple / sysroot 和原生 TLS；保留上游汇编、线程、默认 provider 与既有静态构建选项，不引入动态 provider module。base 组件包含文本 / URI / PCRE2 archive、所需头文件、OpenSSL `libcrypto.a` / `libssl.a` 及各依赖许可；不携带含构建目录的 OpenSSL pkg-config 元数据。当前 crypto 提供随机数、算法、密钥、JWS/JWK 和显式 X.509 TrustStore；TLS 的系统信任仍是后续独立工作。

第二批在同一 ARM64 模拟器运行 release Cone 测试：

| Cone | 通过数 | 覆盖 |
| --- | ---: | --- |
| `scoop.idna` | 11 | IDNA、Punycode、公开 consumer 与并发 |
| `scoop.charset` | 21 | 编码、流、Unicode、NFC、URL 组合与并发 |
| `scoop.url` | 22 | 解析、构造、序列化、resolve、codec 与网络主机转换 |
| `scoop.crypto` | 25 | 随机数、摘要、MAC、AEAD、密钥、签名、证书及 JWS |
| crypto consumer | 5 | 公开产物、所有权、默认参数、显式信任及 JWS 组合 |

共 84 项通过。普通 HAP 另复验 9 个已有 consumer 方法体：IDNA、charset、两个 URL consumer 和五个 crypto consumer；全部通过，包括普通应用环境下的随机数和密钥生成。没有将系统 CA 信任计入显式 TrustStore 验证。

28 项相关 Python 规则测试完成，26 项通过、2 项依平台条件跳过。正式 base 组装入口生成十六库及全部原生资源和许可；将组件搬迁到含空格目录，补入公共 runtime 头并配合同一 Native SDK 后重新构建安装 HAP，9 项仍全部通过。其他宿主的新增资源消费在后续统一验收。原始测试事件、日志与 HAP 工程位于仓库外。
