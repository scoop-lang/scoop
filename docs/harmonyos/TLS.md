# HMOS TLS 与网络上层

2026-11-29。目标为 `aarch64-unknown-linux-ohos`，Native SDK 26.0.1.120 / API 26，设备为 ARM64 `OpenHarmony-7.0.0.105` 模拟器。前置资源是正式 OHOS OpenSSL 3.5.9、[epoll 后端](ASYNCIO.md)及[基础库](BASE-LIBRARIES.md)。本批把 tls、tls.asyncio、http.asyncio、http.client、http.server 加入 base，目标集合扩至二十三库。

## 系统信任

`scoop.tls` 在 HMOS 链接 SDK 的 `libnet_ssl`，使用公开的 `OH_NetStack_CreateAndVerifySortedCertChain` / `OH_NetStack_FreeCertChain`。生产调用传入实际 DNS 名称、叶证书与对端中间证书，`caCert == NULL`；系统选择预置／用户 CA 和应用 `network_config.json` 中的信任根、域名及证书固定策略。不复制 Linux 的 CA 路径，不把对端根证书提升为信任锚。

实测原生接口不选择 TLS 服务端证书用途，并允许部分通配符。适配层因此对系统返回的已验证链逐项检查 serverAuth 用途，再按会话的 `NO_PARTIAL_WILDCARDS` 规则检查名称。它不重新运行完整链验证。测试覆盖 clientAuth-only 叶证书、带 clientAuth 限制的中间 CA、合法服务端链和部分通配符，避免补检查只约束叶证书。

继续使用现有 `WantVerification` 工作对象：保留证书、名称参数和上下文引用，在同步路径或 executor worker 中完成系统调用，再把结果移交同一握手。native certificate callback 内不挂起；关闭、取消、迟到完成和输入所有权不增加另一套状态机。系统错误保留原始代码，不能自动换成显式信任或忽略名称。

当前 API 26 接口把 hostname 按 DNS 解释，会以 `2305062` 拒绝合法 IP SAN。因此 HMOS 的 `TlsTrustSource.System` 当前支持 DNS；IP 连接显式选择 `TlsTrustSource.Store`，仍完整验证链、serverAuth 与 IP SAN。该限制也写入 [TLS 规范](../specs/SCOOP-TLS-SPEC.md#82-信任来源)和公开声明；后续 SDK 修复需重新设备验收。

## 隔离策略验证

普通 HAP 只声明 INTERNET 权限，在应用资源内配置测试 CA；没有修改设备真实信任设置，也没有依赖公网站点。原生接口探针确认了用途与 IP 的差异，随后用正式 Scoop provider 验证：

- 应用信任根下 TLS 1.2 / 1.3 握手成功，正确公钥固定通过，错误固定被系统拒绝。
- 名称、过期证书、缺失中间证书、未知根及错误用途都被拒绝；对端提供根证书不能自行建立信任。
- 显式 Store 保持独立的信任来源和 IP SAN 验证，不是系统失败后的自动回退。
- 证书包含受控 loopback AIA、OCSP、CRL 地址；完整链成功、缺失中间证书失败，监听器收到的连接数为零，验证保持离线。

普通 HAP 中共 57 项通过：TLS 的 27 个测试方法体、异步 TLS 的 23 个测试方法体，以及 7 项应用策略与离线探针。异步 TLS 的内部取消用例使用原生产源码和原测试方法体构建到验证 HAP；其内部状态没有改为公共 API。覆盖 TLS 版本、ALPN、身份保留、短读写、大数据、并发、取消、close_notify、原始 EOF、worker 中的系统验证及验证未完成时的清理。

原生策略调研同时核对了 OpenHarmony `communication_netstack` 的 `c8586cd76da91b90b34b1d700fd000c44ec24e14` 与 `communication_netmanager_base` 的 `d589afb7ebaa5057d2ecc009e6bcf2e3fb4f2ab0`；上游源码只用来解释行为，结论以上述设备实测为准。

## 测试边界

HMOS 不包含 platform.process；需要在目标端启动 Python / OpenSSL 的桌面互通测试移入 `scoop.tls/test-platform/desktop`，公共测试仍在 `tests`。CA 文件测试使用独立的公共测试目录辅助代码，不依赖进程 API。HMOS 专用策略测试在 `test-platform/hmos`，没有把未执行的桌面进程用例算成通过。

本批所有测试使用 release。六个 Cone 的 651 项测试声明全部构建成功；这不代表全部测试都在设备 shell 执行。实际运行范围为：

| 验证 | 结果 | 覆盖 |
| --- | --- | --- |
| TLS / 异步 TLS 与隔离策略 HAP | 57 项通过 | 上述 50 个测试方法体及 7 项策略探针 |
| 预编译网络库 consumer HAP | 85 项通过 | tls.asyncio 1、http.asyncio 13、http.client 71；原 consumer 方法体消费正式 `.slib` |
| HTTP server release Cone | 88 项 shell 测试通过 | 路由、解析、文件、压缩选择、multipart 和请求处理；网络用例从 shell 分组排除 |
| 独立 TLS 对端 | 10 次双向互通通过 | 宿主 OpenSSL 4.1.0，经 HDC 端口转发连接普通 HAP；TLS 1.2 / 1.3、DNS / IP、SNI、ALPN、保留的客户端身份、关闭握手 |
| HTTP server / client HAP | 4 组通过 | HTTP/1.1 与 HTTP/2，各自覆盖明文 / TLS、路由参数、gzip、SSE、文件 Range；HTTP/1 另覆盖 WS / WSS |

85 项 consumer 包含认证刷新与取消、代理、缓存、Cookie、下载、请求上下文、multipart、SSE、WebSocket、压缩和资源生命周期；普通 HAP 声明 INTERNET 权限。独立对端与 HTTP server 组合共用另一个 HAP 的 6 个入口，使用已有公开接口。原始日志、测试事件与受控对端程序保留在仓库外；旧 HAP 工程与组件在后续综合验证完成后清理。

正式 base 组装与归档入口生成二十三库、四种 runtime、原生资源和许可；将归档解压到含空格的新安装目录，补入公共 runtime 头并使用同一 Native SDK，重新构建安装上述 6 入口 HAP，全部通过。资源准备与打包的 16 项 Python 规则测试通过。

后续二十七库综合验证复用这 6 个入口，与终端 / OS 用例组成 97 入口 HAP；macOS、Linux 和 Windows 各用本机工具消费同一目标归档并在模拟器通过，每个宿主的独立 TLS 对端 10 次互通均成功，版本与范围见[三宿主消费矩阵](BASE-LIBRARIES.md#二十七库的三宿主消费)。

桌面进程用例调整目录后，macOS ARM64 的 29 项 TLS release Cone 测试全部通过，包含独立 OpenSSL 客户端／服务端、客户端证书、不同签名密钥、系统与显式信任、文件加载及同步流回归。

搬迁后的复验还在 TLS 已完成握手、等待应用数据时切到后台，再返回前台。`aa dump` 确认 FOREGROUND → BACKGROUND → FOREGROUND，进程 PID 保持不变；延迟发送的数据、关闭握手及后续 HTTP 组合正常完成。这只覆盖短暂切换，不声称可以绕过系统的长期后台运行限制。

本记录证明当前 API 26 模拟器上的行为；真机、其他系统版本、长期后台策略，以及用户／管理员修改真实设备信任设置的组合尚未验收。UI 与鸿蒙日志后端仍是后续工作。
