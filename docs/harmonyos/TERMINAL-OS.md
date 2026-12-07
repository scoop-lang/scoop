# HMOS 终端数据处理与 Unix 文件扩展

2026-11-29。`aarch64-unknown-linux-ohos` 的正式 base 新增 `scoop.terminal`、`scoop.terminal.asyncio`、`scoop.readline` 和 `scoop.os.nix`，合计二十七个库。实现复用公共 Scoop 源码和现有 POSIX 文件后端；不增加 runtime ABI 或编译器特例。规范见[terminal](../specs/SCOOP-TERMINAL-SPEC.md)、[readline](../specs/SCOOP-READLINE-SPEC.md)和 [OS](../specs/SCOOP-OS-SPEC.md)。

## 公开能力与运行边界

| 库 | HMOS 提供的能力 | 宿主责任与限制 |
| --- | --- | --- |
| `scoop.terminal` | ANSI 命令、颜色与样式、输入字节解析、按键 / 鼠标 / 粘贴事件、显式 `ByteSink` 的 queue / execute | 宿主提供输入输出；控制终端会话、原始模式与尺寸查询仍由桌面目标提供 |
| `scoop.terminal.asyncio` | 显式 `AsyncByteSink` 的 queue / execute，包含短写和异步输出组合 | 不自动打开 HAP 的控制终端 |
| `scoop.readline` | `Editor.start` 事件驱动编辑、`readLineFrom` 显式流、历史、补全、Unicode 布局与 Vi 编辑 | `readLine` 复用移动端标准流入口；输入结束抛 `ReadlineEofException`。ArkTS 输入与显示由宿主驱动，不自动接输入法或 HiLog |
| `scoop.os.nix` | `Path.unixMetadata` 的 stat / lstat 快照与 `Path.createFifo` | 路径必须受当前进程允许；权限失败保留实际 errno，不额外开放进程、信号、TTY 或 PTY |

HMOS 与 iOS 共用 `scoop.readline/platform/mobile/default_line.scoop`。桌面会话与作业控制继续通过原来的目标条件选择。库示例说明和编程材料同步这些边界，默认 `scoop-hmos` 模板仍只有 ArkTS / NAPI 外壳与 Scoop 动态库。

## 设备验证

使用补丁版 LLVM 22.1.8、Native SDK 26.0.1.120 / API 26，在 ARM64 `OpenHarmony-7.0.0.105` 模拟器上执行 release 测试。正式 Cone 经 `scoop test --target aarch64-unknown-linux-ohos --profile release --no-run --message-format json` 构建，以生成的测试目录选择全部非 ignored 用例，再由 HDC 执行并回收完整测试事件。

| Cone | HDC shell 通过数 | 主要覆盖 |
| --- | ---: | --- |
| `scoop.os.nix` | 3 / 3 | FIFO、权限参数、非 UTF-8 错误路径、stat / lstat 与悬空链接 |
| `scoop.terminal` | 63 / 63 | ANSI 输出、颜色、输入协议、按键、鼠标、粘贴及公开 consumer |
| `scoop.terminal.asyncio` | 3 / 3 | 异步命令输出与短写 |
| `scoop.readline` | 36 / 36 | 行编辑、流、历史、补全、布局与 Vi 操作 |

共 105 项通过。普通 INTERNET HAP 另运行 90 个现有公开 API 测试方法体和 1 项标准输入 EOF，共 91 项全部通过。HAP 使用普通 native-app / NAPI 工作线程，消费正式预编译 `.slib`，结果显示在页面中；标准输出 / 错误仍为 `/dev/null`。

105 项中有 14 项 terminal 测试引用库内部助手，仅在所属 Cone 验证；另 1 项创建符号链接的测试仅在 shell 验证，普通 HAP 的 EACCES 已在 platform 批次记录。两类未计入 HAP 的通过数。HAP 不复制生产源码来访问内部 API。

同一原生能力探针在两种环境的结果如下；返回值保留发生失败的第一步：

| 探针 | HDC 非交互 shell | 普通 INTERNET HAP |
| --- | --- | --- |
| 打开 `/dev/tty`，成功后才检查 termios 与窗口尺寸 | open 返回 ENXIO (6) | open 返回 EACCES (13) |
| `posix_openpt`，成功后才配置 PTY | 返回 EACCES (13) | 返回 EACCES (13) |
| `posix_spawn("/system/bin/true")` 并 waitpid | 成功，子进程退出 0 | 成功，子进程退出 0 |
| 在进程 `TMPDIR` 创建 FIFO、检查类型并删除 | 成功 | 成功 |

非交互 shell 的 ENXIO 不代表所有交互终端情境。最小原生 spawn 成功也不等同于 Scoop `Command` 的完整合同已经可用：SDK 缺少 `posix_spawn_file_actions_addchdir_np`，工作目录、重定向和进程组等组合尚未接通。因此 process / TTY / PTY API 仍从 HMOS 源集合排除，不以全局 chdir 或空实现替代。

## 资源与材料验证

正式准备入口生成二十七库及四种 runtime；资源准备、打包、manifest 和 recipe 的 25 项 Python 规则测试通过。新增四库的 HMOS API 文档生成成功。真实 base 组件连同原生 archive、头文件及许可证归档后解压到含空格目录，配合公共 runtime 头和同一 Native SDK 消费。

macOS ARM64、Linux x86-64 GNU 和 Windows x86-64 分别用本机工具消费同一组件，构建综合 HAP，各自 97 个入口全部通过：上述 91 项，加上 [TLS / HTTP](TLS.md) 的 6 个组合入口。后者包含每个宿主独立 OpenSSL 对端的 10 次 TLS 1.2 / 1.3 互通，以及 HTTP/1.1 / HTTP/2 × 明文 / TLS 的 4 组通信，不再重复计成额外 HAP 测试数。宿主版本与资源范围见[基础库记录](BASE-LIBRARIES.md#二十七库的三宿主消费)。

原始测试事件、探针、HAP 工程和日志在仓库外 `scoop-validation/hmos-terminal-os-20261129/` 与 `scoop-validation/hmos-cross-host-20261129/`，文档只记录范围与结果。真机、其他系统版本、交互终端、完整进程支持与 HiLog 后端不由本轮结果推导。
