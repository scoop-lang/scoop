# HMOS 基础库接入与验证

2026-11-29。正式目标为 `aarch64-unknown-linux-ohos`，宿主使用补丁版 LLVM 22.1.8，目标使用 OHOS Native SDK 26.0.1.120 / API 26。首批 target 和跨宿主工具见[执行方案](EXECUTION-PLAN.md)，平台、并发与 epoll 后端见 [asyncio 验证](ASYNCIO.md)，后续依赖见[库移植清单](LIBRARY-PORT.md)。

## 当前集合

`scripts/release.toml` 已登记十二个库：core、std、test、platform、concurrent、asyncio、cli、json、math、regex、log、log.console。它们由正式 `prepare_sysroot.py` 准备，并复用原有 base / native 组件；默认 `scoop-hmos` 工程模板仍只使用最小动态库桥接。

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
