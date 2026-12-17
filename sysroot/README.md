# Sysroot 示例

本目录的 `src/` 维护 core 和 test。std 和 platform 由 scoop-base-cones 维护。基础与 UI 示例来自两个库仓库的固定提交。先按[检出说明](../scripts/README.md)检出两个库仓库，再使用下列入口。

每个正式库 Cone 的 `examples/` 都包含可运行示例和中文说明。示例使用公开 API；单文件仅隐式依赖 core，在文件头用 `//! dep: group:name:version` 声明其他直接依赖。父库按自己的 `sources` 编译生产源码，默认目录为 `src/`。

完整示例和独立测试项目登记在父库 `Cone.toml` 的 `[[examples]]` 与 `[[test-cones]]` 中。在仓库根目录选择项目：

```sh
scoop run sysroot/libraries/ui/src/scoop.ui.component --example shadcn --release
scoop test sysroot/src/scoop.test --example assertions --release
scoop check sysroot/libraries/ui/src/scoop.window --test-cone clicks --release
scoop test sysroot/src/scoop.core --test-cone consumer --release
```

用 VS Code 打开父库即可编辑示例和独立测试项目。项目共用父库的 `Cone.lock` 和默认构建目录，各自使用自己的依赖。`scoop test <父库> --test-cones` 执行当前目标适用的独立测试项目，其中的图形测试会打开原生窗口。

移动目标资源不包含工程模板。在需要创建或构建宿主工程的机器上，用 `scoop install scoop:scoop-ios` 安装 [iOS 工程工具](https://github.com/scoop-lang/scoop-ios)，或用 `scoop install scoop:scoop-hmos` 安装 [鸿蒙工程工具](https://github.com/scoop-lang/scoop-hmos)。命令安装到用户目录，开发 sysroot 继续提供编译目标和公共头文件。

[scoop-example](https://github.com/scoop-lang/scoop-example) 单独发布，安装后可离线浏览主题、按关键词检索或按主题名阅读。

```sh
scoop install scoop:scoop-example
scoop example --list
scoop example --search "JSON 序列化"
scoop example language/option
scoop example language/compiler-inputs
scoop example language/imports
scoop example http/get
```

完整内容由[主题索引](https://github.com/scoop-lang/scoop-example/blob/main/share/scoop/examples/catalog.toml)组织，命令同时提供程序、运行方式、结果、说明和相关主题。`--format source` 输出原文，多文件时用 `--file` 选择；`--format json` 便于 AI 或其他工具读取。先把显示文件保存到可写目录，再按正文运行。

## 运行准备

使用已安装的 Scoop 时，直接使用配套的 `scoop` 和 sysroot。在本仓库中，先按[准备脚本说明](../scripts/README.md)构建配套工具并准备开发 sysroot，再从仓库根目录执行：

```sh
export PATH="$PWD/target/release:$PATH"
export SCOOP_SYSROOT="$PWD/sysroot"
mkdir -p "$PWD/target/examples/scratch"
export TMPDIR="$PWD/target/examples/scratch"
```

进入所选 Cone 的 `examples/` 后，按照其 README 运行，例如：

```sh
cd sysroot/libraries/base/src/scoop.json/examples
scoop run --release typed.scoop
```

所有示例使用 release。单文件按精确版本从缺省 registry 获取普通库，忽略邻近的父 Cone 清单。单文件示例的编译输出默认放在当前目录的 `target/`，也可用 `--target-dir` 指定位置。`scoop.test` 的两个完整示例都是带测试的 library Cone。

## 示例索引

| Cone | 示例主题 | 运行条件 |
| --- | --- | --- |
| [scoop.core](src/scoop.core/examples/README.md) | 值类型、模式匹配、Option、数组、字符串、编译期资源与块级 import | 按主题保存文件后运行 |
| [scoop.std](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/examples/README.md) | 集合、文本与字节、日期与时长 | 独立运行 |
| [scoop.math](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.math/examples/README.md) | 标量算术、大整数、十进制舍入、显式随机源素数 API | 独立运行 |
| [scoop.cli](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.cli/examples/README.md) | 位置参数、选项、帮助、枚举和重复选项 | 按说明传参 |
| [scoop.test](src/scoop.test/examples/README.md) | 断言、异常、测试前后置钩子 | `scoop test` |
| [scoop.platform](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/examples/README.md) | 临时文件、目录、线程与原子计数 | 临时文件自动清理 |
| [scoop.log](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.log/examples/README.md) | 自定义 provider、写出失败与 best-effort fallback | 独立运行，可关闭子进程 stderr |
| [scoop.log.console](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.log.console/examples/README.md) | 入门、级别与惰性求值、格式与位置、异常、配置替换 | stdout／stderr 输出 |
| [scoop.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/examples/README.md) | 并发任务、取消、本机 TCP echo | 使用系统分配的回环端口 |
| [scoop.window](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window/examples/metal/README.md) | AppKit 窗口、输入法、独立 Metal renderer 与显式 native lease | macOS 图形桌面及 Metal 设备 |
| [scoop.window.asyncio](https://github.com/scoop-lang/scoop-ui/blob/main/src/scoop.window.asyncio/examples/README.md) | 窗口标题定时更新、应用任务与 I/O 一同退出 | macOS 图形桌面 |
| [scoop.charset](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.charset/examples/README.md) | 严格/有损转码、NFC、字素簇 | 独立运行 |
| [scoop.idna](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.idna/examples/README.md) | 国际化域名、原始 Punycode | 独立运行 |
| [scoop.url](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.url/examples/README.md) | 相对解析、组件构建、query 与表单 | 独立运行 |
| [scoop.json](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.json/examples/README.md) | 类型 codec、不可变值树 | 独立运行 |
| [scoop.regex](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.regex/examples/README.md) | 捕获、匹配、替换、分割 | 独立运行 |
| [scoop.crypto](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.crypto/examples/README.md) | SHA-256、增量摘要、HMAC | 独立运行 |
| [scoop.compression](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.compression/examples/README.md) | zstd/gzip 内存操作、文件流 | 临时文件自动清理 |
| [scoop.tls](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls/examples/README.md) | 同步 TLS 服务端与客户端 | 临时证书、两个终端 |
| [scoop.tls.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.tls.asyncio/examples/README.md) | 异步 TLS、CA 文件加载、关闭握手 | 临时证书、两个终端 |
| [scoop.http](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http/examples/README.md) | HTTP/1 内存编解码、增量 SSE | 独立运行 |
| [scoop.http.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.asyncio/examples/README.md) | TCP 上的 HTTP/1 请求与响应 | 两个终端 |
| [scoop.http.client](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.client/examples/README.md) | GET、类型化 JSON POST | 与 server 示例配对 |
| [scoop.http.server](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/examples/README.md) | 路由、JSON、SSE、SPA | 前台服务，Ctrl+C 结束 |
| [scoop.terminal](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal/examples/README.md) | ANSI 样式、输入协议解析 | 样式需支持 ANSI 的终端 |
| [scoop.terminal.asyncio](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.terminal.asyncio/examples/README.md) | 异步按键、尺寸、定时输出 | 真实 TTY |
| [scoop.readline](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.readline/examples/README.md) | 历史提示、Vi、多行输入和补全 | 交互终端或重定向输入 |

网络示例默认只使用本机回环地址，不需要外网。TLS 示例现场生成短期证书，不附带固定私钥。`consumer-tests` 目录作为父库名为 `consumer` 的独立测试项目登记。`test-native` 和测试数据 Cone 由使用它们的测试项目通过依赖引用。
