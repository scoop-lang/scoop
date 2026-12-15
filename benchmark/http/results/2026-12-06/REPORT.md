# HTTP 服务端对照，2026-12-06

本机四 worker、64 连接下，Scoop 的五种负载吞吐为 Go net/http 的 **71%～80%**，每请求 CPU 时间为 Go 的 **1.70～2.38 倍**。Gin 与 net/http 大体接近，Axum 在本轮五种负载中吞吐最高、每请求 CPU 最低。单 worker 的缓存响应更接近 Go：1 KiB 达到 Go 的 **87%**，64 KiB 为 **82%**；JSON 为 **63%**，请求体回显为 **51%**。

另观察到 Scoop 的高并发连接切换问题：预热后立即重建 256 个连接时，原 SDK 复现程序三次均以端点创建 EINVAL 退出。补充调查定位到 Darwin 接受已被客户端 reset 的连接时，socket 初始化与地址读取失败；ResourceUseException 包装了同一个 server failure 的两次报告。后续源码已修复 TCP 创建与地址快照竞态，见下文修复验证；原安装 SDK 与本轮性能样本保持原状。正式稳态矩阵统一给四个实现加入 0.5 秒阶段间隔，间隔不计入吞吐与 CPU；稳态成绩不能覆盖立即突发重连场景。

![吞吐与 CPU](overview.png)

## 环境与口径

| 项目 | 本轮配置 |
| --- | --- |
| 主机 | Apple M3 Ultra，24 性能核＋8 能效核，512 GiB RAM |
| 系统 | macOS 27.2.1，Darwin ARM64，本机 TCP 回环 |
| Scoop | `0.0.0-dev.local.20261206062644274768`，revision `611acacf400879d14a1a12a4f161b1773e3ffc07+modified` |
| Scoop 构建 | 直接调用 `~/.scoop/bin/scoop`，安装中的预编译系统库与 runtime，release／LLVM 22.1.8 |
| Go | 1.27.4，默认优化；Gin 1.12.0，`gin.New()`，无访问日志 |
| Rust | 1.100.1，Axum 0.8.9，Tokio 1.54.1，Hyper 1.13.0，默认 release |
| 负载工具 | wrk 4.2.0，oha 1.17.0，客户端 8 线程；单连接 wrk 使用 1 线程 |
| 测量 | 独立服务器进程，预热 2 秒，测量 8 秒，阶段间隔 0.5 秒，固定随机顺序交错 |
| 协议 | HTTP/1.1 keep-alive，每连接一个在途请求；统一正文、Content-Type、Content-Length、固定 Date |

均使用正常 GC，没有 stress、race、profiler、PGO、压缩、TLS、数据库或额外业务 middleware。CPU 包含整个服务进程的 user＋system 时间，100% 为一个核；worker 数不限制 GCD、GC 或 Go runtime 的辅助线程。macOS 未绑核。RSS 是计时窗口每 100 ms 采样的最大值。

五种负载为每请求创建 13 B 文本响应、复用 1 KiB／64 KiB 字节响应、每请求编码 45 B 三字段 JSON，以及读取并回显完整 1 KiB 请求体。Scoop 缓存项复用完整 HttpResult；其余实现复用正文。响应表示与框架的正常执行成本均进入测量，结果是语言、runtime、协议和框架的组合性能。详细程序与复跑命令见[基准说明](../../README.md)。

本轮 **236 个正式样本、166,879,646 个完成请求**，另有 **42,576,056 个预热请求**。通常每格三个独立进程；四 worker／64 连接 JSON 和四 worker／256 连接大响应因补充 CPU 观察，各有四个请求样本。汇总包含全部完成请求，误差线为进程最小／最大值，不是置信区间。

## 吞吐

单位为 **请求/秒，中位数**。最后一列为 Scoop／net/http。

**单 worker，64 连接**

| 负载 | Scoop | Go net/http | Gin | Axum | Scoop／Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| 文本 13 B | 72,553 | 107,636 | 105,091 | 147,708 | 67% |
| 缓存 1 KiB | 90,609 | 103,948 | 99,136 | 145,461 | 87% |
| 缓存 64 KiB | 43,548 | 52,956 | 52,280 | 74,753 | 82% |
| JSON 45 B | 64,775 | 103,128 | 97,363 | 145,363 | 63% |
| 回显 1 KiB | 48,043 | 93,588 | 87,365 | 131,898 | 51% |

**四 worker，64 连接**

| 负载 | Scoop | Go net/http | Gin | Axum | Scoop／Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| 文本 13 B | 94,221 | 122,294 | 122,612 | 135,196 | 77% |
| 缓存 1 KiB | 97,680 | 122,308 | 121,121 | 132,345 | 80% |
| 缓存 64 KiB | 39,702 | 52,533 | 53,612 | 66,440 | 76% |
| JSON 45 B | 93,146 | 121,307 | 120,659 | 133,939 | 77% |
| 回显 1 KiB | 83,621 | 118,329 | 117,379 | 126,774 | 71% |

**四 worker，256 连接**

| 负载 | Scoop | Go net/http | Gin | Axum | Scoop／Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| 文本 13 B | 98,240 | 124,458 | 121,427 | 133,392 | 79% |
| 缓存 1 KiB | 96,736 | 123,134 | 121,462 | 133,001 | 79% |
| 缓存 64 KiB | 22,973 | 30,263 | 30,065 | 36,906 | 76% |
| JSON 45 B | 97,666 | 122,433 | 122,265 | 131,104 | 80% |
| 回显 1 KiB | 96,921 | 116,865 | 119,010 | 125,918 | 83% |

更多连接没有普遍提高吞吐。轻量请求在 64／256 连接下接近；大响应四者在 256 连接下均明显降低。这里的最高值只指测试配置，不能作为某框架的绝对容量。

## CPU 与内存

**四 worker、64 连接，μs CPU／请求，中位数**

| 负载 | Scoop | Go net/http | Gin | Axum | Scoop／Go |
| --- | ---: | ---: | ---: | ---: | ---: |
| 文本 13 B | 45.26 | 22.71 | 22.89 | 15.88 | 1.99× |
| 缓存 1 KiB | 46.17 | 22.79 | 23.15 | 16.47 | 2.03× |
| 缓存 64 KiB | 77.53 | 45.59 | 45.65 | 26.57 | 1.70× |
| JSON 45 B | 54.94 | 23.12 | 23.56 | 16.08 | 2.38× |
| 回显 1 KiB | 48.95 | 24.33 | 24.97 | 19.72 | 2.01× |

CPU 区间并不完全稳定，例如 Scoop 四 worker JSON 为 **43.72～55.32 μs／请求**。缓存 1 KiB 从一 worker 改为四 worker，Scoop 吞吐只提高约 8%，每请求 CPU 从 **13.06 增到 46.17 μs**；Go 从 **9.60 增到 22.79 μs**，吞吐提高约 18%。本机回环、多线程调度和框架执行共同进入结果，未采集 profiler，不能据此把全部差额归因于 GC、锁或某个编译优化。

**四 worker、64 连接 JSON 的进程指标，中位数**

| 实现 | 采样 RSS 峰值 | 观测线程峰值 |
| --- | ---: | ---: |
| Scoop | 47.67 MiB | 17 |
| Go net/http | 19.58 MiB | 9 |
| Gin | 21.70 MiB | 9 |
| Axum | 6.72 MiB | 5 |

RSS 包含代码、metadata、线程与原生缓冲等，不是存活堆或净分配量；各 runtime 使用默认 GC，没有设置等堆大小。

## 延迟与并发

**同为 20,000 req/s、四 worker、64 连接，oha 校正后 P99，单位 ms**。括号为三个进程的最小／最大值；实际完成速率均约为 19,991～19,997 req/s。

| 负载 | Scoop | Go net/http | Gin | Axum |
| --- | ---: | ---: | ---: | ---: |
| 缓存 1 KiB | 2.027（1.878～2.135） | 1.340（1.337～1.506） | 1.292（1.250～1.412） | 1.368（1.363～2.241） |
| JSON 45 B | 1.790（1.694～1.795） | 1.234（1.093～1.689） | 1.251（1.244～1.451） | 1.530（1.245～1.735） |

P50 大体在 0.6 ms。oha 从预定发起时刻计算校正延迟，包含发起调度等待；这组值不能当作纯服务处理时间，也不能与 wrk 满载闭环的 P99 混合比较。三次短测不足以建立长期尾延迟排名。

**四 worker、1 KiB 缓存响应，不同连接数的吞吐中位数**

| 连接 | Scoop | Go net/http | Gin | Axum |
| --- | ---: | ---: | ---: | ---: |
| 1 | 23,297 | 35,125 | 35,014 | 43,590 |
| 16 | 84,652 | 112,086 | 108,668 | 132,502 |
| 64 | 97,680 | 122,308 | 121,121 | 132,345 |
| 256 | 96,736 | 123,134 | 121,462 | 133,001 |

单连接的 P50／P99 分别约为 Scoop **41／71 μs**、Go **27／44 μs**、Gin **27／49 μs**、Axum **21／37 μs**。增加到 256 连接，轻量响应的 wrk P99 约为 3.5～4 ms，而吞吐接近 64 连接。客户端八线程观测 CPU 通常约两核，未出现明显 CPU 跑满。

![延迟与并发](latency-concurrency.png)

## 异常、验证与限制

- **连接切换 EINVAL**：原版 Scoop 校准中观察到退出；加入异常记录的相同 release 应用，在连续 `wrk -c256 -d1s` 后立即 `wrk -c256 -d3s` 的三次复现中均退出。primary／cleanup 都是 `I/O endpoint create failed (native code 22)`。等待 0.5 秒的三次诊断对照正常；统一阶段间隔后的正式矩阵无服务进程退出。证据位于仓库外 `diagnostics/immediate-reproduction.json`、`diagnostics/reproduction.json` 与源码、日志。
- **两次延迟越界**：Scoop 四 worker／64 连接 JSON 有一次，Axum 四 worker／256 连接大响应有一次。两次的连接、读写、HTTP 状态错误为零，响应已完成；[wrk 4.2 源码](https://github.com/wg/wrk/blob/4.2.0/src/wrk.c#L324) 在 `stats_record` 越界时增加 timeout。本轮直方图上限为 5 秒，计时使用 gettimeofday 墙钟，实际根因未定位。分位与直方图最大值不包含越界观测，不能作为全部请求的尾延迟上界。
- 最初零错误断言使上述两个窗口没有保存 CPU 快照。随后分别追加一组四实现的 JSON／大响应样本，**原记录未替换**。全部四个请求样本参与吞吐中位数；Scoop 四 worker／64 连接 JSON 和 Axum 四 worker／256 连接大响应的 CPU 各有三个可用窗口，其他补充配置有四个。
- 独立 256 客户端核验 **20,592 个响应**，正式采样前后核验 **6,580 个响应**，合计 **27,172 个**，检查正文、JSON 值与长度、GET／HEAD／POST／空正文和长连接复用。wrk 压力阶段不逐个核验正文。
- Scoop fmt／release check、gofmt／go vet、Cargo fmt／release clippy 和 Ruff 0.16.10 通过；四个服务器完成 release 构建、链接和实际运行。修改范围是基准源码、复跑脚本和报告，未运行全仓 Rust／CLI fixture。
- 本机没有硬绑核，P／E 核调度和桌面活动未隔离。没有比较优化前的 Scoop，也没有测 Linux、真实网卡、TLS、HTTP/2 或长期服务；不能据此计算某项优化的收益或外推其他平台。

## ResourceUseException 补充调查

2026-12-06 在同一台机器、同一安装工具链上调查。真正的首个失败是 Darwin 接受连接后的初始化：`accept()` 已返回有效 fd，但客户端已 reset 该 TCP 连接；[socket_open.c](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.platform/native/socket_open.c) 随后重复设置 `SO_NOSIGPIPE`，得到 `EINVAL(22)`。[Darwin accept_ready](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/native/darwin/socket_create.c) 将它报告为 `I/O endpoint create failed`；HTTP owner 的 `listener.accept()` 因此抛出异常，停止接受并退出。

原逻辑只在准备失败、关闭 fd 之前增加诊断的库副本，三次真实 wrk 复现均记录 `errno=22`、`SO_ERROR=54`（macOS 的 `ECONNRESET`）、`getpeername errno=22`。独立 C 程序用 `SO_LINGER={1,0}` 产生 reset，三轮共接受 1,951 个连接：`accept` 和 `fcntl(FD_CLOEXEC)` 均正常，`setsockopt(SO_NOSIGPIPE)` 全部失败为 22。另三轮跳过已继承的该选项后，1,714 个接受 fd 的准备均正常；所有这些 fd 的 `SO_NOSIGPIPE` 已为 1。地址探测一轮中，774 个连接的本地地址读取均正常、对端地址读取均失败为 22。上述计数针对已接受 fd；客户端连接失败单独记录。

[公开 XNU 源码的 sosetoptlock](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/uipc_socket.c) 对收发都已关闭的 socket 返回 EINVAL，与本机探针观察一致。公开源码仅用作机制参考；本机行为由 C 探针与实际失败 socket 的诊断确认。

`ResourceUseException` 的传播链也已验证。[HttpServer.awaitTermination() 和 close()](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/server.scoop) 都调用 [ServerState.reportFailure()](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/src/server_state.scoop)，后者重复抛出缓存的 Throwable；[useAsync](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/resources.scoop) 将 body 与 cleanup 的异常组合。原安装 SDK 的两次身份探测和上述三次 socket 状态探测均得到 `primaryFailure === cleanupFailure` 为 true。因此这里的 cleanupFailure 是 `close()` 再次报告同一个 server failure，不代表观察到了另一个独立的关闭系统调用失败。

| 仓库外对照 | 结果 |
| --- | --- |
| 只跳过重复设置 `SO_NOSIGPIPE`，保留其他原逻辑 | 3／3 服务仍退出，异常改为 `TCP address failed (native code 22)` |
| 接受阶段读取并保存地址、丢弃对端地址已失效的连接、使用 listener 已设置并继承的 `SO_NOSIGPIPE` | 3／3 服务保持运行；每次连续执行两轮 1 秒后立即 3 秒的 256 连接压测，随后 14 个响应核验全部通过 |

只跳过选项设置不能解决地址读取竞态：原实现的 [TcpListener](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/src/tcp_listener.scoop) 在原生接受完成、切换到目标事件循环构造 `TcpStream` 时才查询本地和对端地址，客户端可以在这段时间 reset。调查据此将修复位置限定在 Darwin 创建连接的边界，要求保存成功读取的地址，并继续正常报告真实 listener 错误。

接受层副本的 12 个压力窗口共完成 2,401,499 个请求，仍记录 5,745 次 read、31 次 write 错误，connect／HTTP status／timeout 计数均为零。它验证了处理失效连接可以避免整个服务退出，尚未完成突发场景的完整修复验收。这些诊断样本未纳入正式性能成绩。调查未修改仓库生产源码或原安装工具链，临时 SDK、差异和日志保存在仓库外。

代码历史中，`scoop_socket_prepare` 的这段逻辑可追溯到 2026-10-16 的 `d233d05a5`，Darwin 的接受准备路径可追溯到 2026-10-27 的 `d90538338`。当前调查没有进行历史版本复现比较，不能据此确定首次可复现的版本。

## 后续源码修复与验证

修复集中在 `scoop.platform` 的接受端准备和 `scoop.asyncio` 的 Darwin TCP 创建路径。接受端保留 listener 已设置并继承的 SO_NOSIGPIPE，只设置 close-on-exec；未交付连接的 SO_ERROR、地址缺失与断连导致的查询失败只关闭该连接并继续接受，重试时仍处理取消。接受时直接保存 accept 返回的对端地址，在完成通知前取得本地地址；connect 成功时也先保存两个地址，managed stream 构造读取原生快照。

HTTP 重连回归还暴露了 connect 的可写通知之后才查询地址的竞态。连接端在 SO_ERROR 为零后检查实际对端地址，尚未完成连接时保持原等待；快照查询期间的真实连接错误用于本次创建失败，不自动重连。公开 Scoop API、runtime ABI 和 HTTP server 的失败报告合同保持。

新增 [Darwin TCP 创建回归](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.asyncio/test-platform/darwin/tcp_creation.scoop) 与 [HTTP 断流重连回归](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.http.server/test-platform/standalone/server_resets.scoop)。前者的三项测试在原 SDK 上均失败，在修复 SDK 上均通过，分别覆盖接受地址快照、排队 reset 后的健康接受／取消／清理、连接地址快照；每项覆盖 IPv4 和 IPv6。HTTP 用例连续四轮各启动 256 个客户端，收到响应首字节后关闭未读完的连接；故意断流阶段允许真实 reset／broken-pipe，每轮随后完整核验健康响应，最后验证 graceful shutdown、awaitTermination 和 close。

release 验证结果：`scoop.platform` **131／131**、`scoop.asyncio` **206／206**（另 4 项原有忽略）、`scoop.http.server` **178／178**，共 **515 项通过**。C 变更通过 clang-format 22.1.8 格式检查和 Apple Clang 21 的 `-Wall -Wextra -Werror` 语法检查。最初并行构建期间一次已有 TTY resize 用例超时，原版和修复版独立对照均通过，最终完整 asyncio 复跑通过；没有修改或放宽该 TTY 用例。

突发连接损失仍须与服务退出区分。使用仅增加错误分类日志的 wrk 4.2，修复版三次独立启动、每次连续两轮 `-c256 -d1s` 后立即 `-c256 -d3s` 均保持运行，结束后的 14 个响应核验均通过。12 个压力窗口完成 **2,399,486** 个请求，仍记录 **5,792 次 read、15 次 write** 错误；采到的 288 个 read 错误全部是 syscall `ECONNRESET(54)`，HTTP parser 为 HPE_OK。独立 oha 对照同样出现连接错误，三次分别为 477／488／467，健康响应与服务存活检查通过；将应用连接上限提高到 1,000,000 的对照仍有 reset。此类零间隔切换的连接损失触发源尚未定位，不能将本修复描述为所有突发请求均成功。

最终使用原安装的普通 wrk 对修复二进制重复相同连续流程，三次均无服务退出，前后共 84 个响应核验通过；12 个窗口完成 **2,395,329** 个请求，记录 read **5,692**、write **145**，connect／status／timeout 均为零。原始计数完整保留，没有以诊断工具结果替换普通 wrk 结果。

原安装工具链未覆盖。验证 SDK 与原始源码差异、构建日志、逐次结果保存在仓库外 `/Volumes/Data/home/chenxu/repos/scoop-work/http-accept-fix-20261206`；`validation-summary.json`、`fix.patch`、`production-fixed-results.json`／`production-fixed-load-summary.json`、`classified-results.json`、`oha-results.json` 是汇总入口。这些修复验证样本未纳入上面的四框架性能成绩。

## 原始记录与复跑

原始二进制、cache、逐样本 JSON、stdout／stderr、构建版本和依赖锁定信息均在仓库外：

`/Volumes/Data/home/chenxu/repos/scoop-work/http-benchmark-20261206-1608`

汇总入口为该目录的 `combined-summary.json` 和 `tables.txt`。`primary`、`capacity`、`fixed-rate`、`concurrency-c1`／`concurrency-c16` 保存正式样本；`json-followup`、`large-followup` 保存补充窗口。`pilot*` 与 `diagnostics` 未纳入正式性能中位数。

ResourceUseException 调查的源码副本、C 探针、构建日志与原始结果另存于 `/Volumes/Data/home/chenxu/repos/scoop-work/http-endpoint-investigation-20261206`：`identity-results.json` 保存异常身份验证，`socket-state-results.json` 保存实际失败 socket 的 SO_ERROR，`modified-results.json` 保存仅跳过选项设置的失败对照，`accept-results.json`／`accept-load-summary.json` 与 `accept-counterfactual.patch` 保存接受层副本的结果和差异。`logs/reset-*.stdout`／`stderr` 保存独立 C 探针；`reproduce_accept.py` 保存连续压测步骤。SDK overlay 复用原安装资源，仅在仓库外替换被调查的库产物。

全部测量退出后生成图表：

```sh
python3 benchmark/http/summarize.py \
  --work /Volumes/Data/home/chenxu/repos/scoop-work/http-benchmark-20261206-1608 \
  --figures benchmark/http/results/2026-12-06
```

本轮使用 psutil 7.2.2、Matplotlib 3.11.0。新一轮按[复跑说明](../../README.md)使用新工作目录；不要覆盖本轮记录。报告只保留范围、汇总、异常与必要限制，原始日志和 JSON 不提交。
