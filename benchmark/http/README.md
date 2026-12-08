# Scoop / Go net/http / Gin / Axum HTTP 服务端基准

本轮 HTTP/1／HTTP/2 后端迁移的对比入口为 [compare_codecs.py](compare_codecs.py) 与 [compare_servers.py](compare_servers.py)，结果见 [迁移性能报告](../../docs/http-backend/REPORT.md)。前者通过相同公开 API 对比固定的旧后端、迁移初版和调优版；后者复用本文的计时与响应核验流程，交错测量指定的 Scoop 可执行文件。

```sh
python3 benchmark/http/compare_codecs.py \
  --binary native=/path/to/codecs-native --binary scoop=/path/to/codecs-scoop \
  --output /path/outside/repo/codecs --repeats 5

uv run --with psutil==7.2.2 python benchmark/http/compare_servers.py \
  --binary native=/path/to/server-native --binary scoop=/path/to/server-scoop \
  --output /path/outside/repo/http1 --protocol h1 --repeats 3

uv run --with psutil==7.2.2 --with h2==4.3.0 python benchmark/http/compare_servers.py \
  --binary native=/path/to/server-native --binary scoop=/path/to/server-scoop \
  --output /path/outside/repo/http2 --protocol h2 --connections 8 --http2-parallel 8 --repeats 3
```

协议 benchmark 用 `scoop build benchmark/http --release --sysroot /path/to/sdk -o /path/to/codecs` 构建；网络服务用本文的 [server.scoop](scoop/server.scoop)，额外参数 `h2` 启用已有的明文 HTTP/2 前言选择。构建旧／新后端时使用各自四个 HTTP Cone 产物，其余编译器、runtime、依赖和 benchmark 源码相同。各版本的可执行文件在计时前固定，构建过程不纳入测量。

HTTP/2 使用 oha 1.17.0 的独立 Rust HTTP/2 对端，`connections × http2-parallel` 为在途请求数；每个样本前后用 Python h2 逐字节核验同一连接上 10 条交错流的真实响应。`--rate` 可分别测相同负载下的 H1／H2 延迟。`compare_codecs.py --gc-stats` 单独记录分配和 GC，不能将这组带统计的计时替代正常测量。原始日志、JSON、采样栈与临时产物保存在仓库外。

oha 定时容量测量显式等待在途请求结束；HTTP/2 固定速率测量使用 `seconds × rate` 的有限请求数，保留 latency correction，避免定时边界取消请求而把正常收尾记成后端错误。实际完成时间仍取客户端结果，预热、核验和停机不进入服务端 CPU 窗口。

使用真实 TCP 回环连接比较四个普通服务器程序。Scoop 直接使用指定安装的
`scoop.http.server`、`AsyncRuntime`、JSON codec 和预编译 runtime，不重建系统库。
Go 使用 `net/http.ServeMux` 或 `gin.New()`；Axum 使用 Router 与 Tokio。
四者均关闭访问日志，不启用 GC stress、race、profiler 或训练 profile。

五个接口使用相同的状态码、Content-Type、Content-Length 与固定 Date 字段。
固定 Date 排除动态时间格式化差异，没有额外认证、压缩或业务 middleware。

| 接口 | 工作负载 |
| --- | --- |
| GET /plaintext | 13 bytes，Hello, World!；每请求创建响应 |
| GET /small | 1 KiB 的 x；复用不可变正文，Scoop 复用完整 HttpResult |
| GET /large | 64 KiB 的 x；复用不可变正文，Scoop 复用完整 HttpResult |
| GET /json | 每请求编码 message、id、ok 三字段 DTO，45 bytes |
| POST /echo | 读取完整 1 KiB 请求体并原样返回，聚合上限统一为 2 MiB |

缓存字节响应和动态 JSON 分别代表不同的应用写法；缓存响应的结果不能推广到
每次重建 HttpResult 的服务。HTTP/1.1 keep-alive，每连接一个在途请求；默认不使用
pipeline、TLS 或 HTTP/2。传输使用各实现默认的 TCP 选项。

## PGO 训练与留出请求

`train_pgo.py` 启动 4 个 worker 的真实服务端，每条 HTTP/1.1 长连接依次完成四个 `/small` 和一个 `/json`。脚本检查每次响应并统计完成数，关闭标准输入后等待服务优雅退出。验收使用 2,000 个循环、8 条连接和默认 GC 配置，每组各完成 8,000 次 `/small` 和 2,000 次 `/json`。运行 `scoop pgo instrument --no-run … -- 4 18285 nursery` 记录服务端参数，再用同一端口和该命令打印的训练环境启动服务。

```sh
uv run --with psutil==7.2.2 python benchmark/http/train_pgo.py \
  --binary /path/to/server-release --cycles 2000 --connections 8
SCOOP_PROFILE_DIR=/path/to/data/runs/run-ID SCOOP_PGO_RECEIVERS=1 \
  uv run --with psutil==7.2.2 python benchmark/http/train_pgo.py \
  --binary /path/to/server-instrumented --port 18285 --cycles 2000 --connections 8
```

在支持用户态分支栈的 Linux x86_64 GNU 机器上，给同一训练命令增加 `--perf-data target/cpu/http.perf.data`。服务端使用 `scoop pgo sample-build` 保存的普通 Release 程序。脚本让 perf 启动该程序，READY 后按相同顺序发送请求。测采样扰动时，同一个普通二进制分别带和不带 `--perf-data` 运行，以服务端子进程的 CPU 和完成这批请求的墙钟作对照。优雅停机后 perf 写完记录，随后可用 `scoop pgo optimize --sample-build target/cpu/sample-build.json --perf-data target/cpu/http.perf.data` 构建反馈程序。

应用精确 PGO 与选库的精确 PGO 各用一个训练目录。在选库组和 Linux 采样组的初始构建上都传 `--rebuild-cone scoop:scoop.http.server`，反馈构建沿用该范围。用 `--emit optimizations --dump-dir <目录> --dump-scope sources` 观察应用和库中实际采用反馈的调用。

反馈完成后用 `compare_servers.py` 交错测量无探针的产物。以下命令测 Linux 三组的 HTTP/1.1 容量，普通、仅应用、应用加热库的对照可替换三个二进制参数。

```sh
uv run --with psutil==7.2.2 --with h2==4.3.0 python benchmark/http/compare_servers.py \
  --binary release=/path/to/release --binary exact=/path/to/exact --binary sampled=/path/to/sampled \
  --protocol h1 --workers 1,4 --connections 64 --client-threads 4 \
  --warmup 1 --seconds 2 --phase-settle 0.15 --repeats 3 --output /path/to/capacity-h1
```

HTTP/2 使用 `--protocol h2 --connections 8 --http2-parallel 8`。每个协议另选低于其最慢容量的一档共同速率，用 `--rate` 和新输出目录测每请求 CPU、平均延迟、P50 和 P80，另列 P99 检查尾部。最后将同一普通 Release 程序传给两个不同的 `--binary` 标签，在相同速率下复测 `--case small --workers 4`，估计主指标的波动。HTTP/1.1 的另外三条路由和全部 HTTP/2 流量用作留出，每个样本前后都核验响应与协议行为。[PGO 验收口径](../../docs/profiling/DESIGN.md#117-最终验收的-http-服务端负载)

wrk 直接输出测量窗口的 P80。oha 1.17.0 在生成汇总后将成功请求写入临时 SQLite，脚本从其中的 `duration` 取排序后下标为 `⌊0.8 × 请求数⌋` 的记录，保存 P80 后清理临时文件。请求耗时已在客户端落盘前确定。客户端进程 CPU 包含落盘成本，服务端 CPU 单独计量。[oha 分位数定义](https://github.com/hatoo/oha/blob/v1.17.0/src/result_data.rs#L38-L46) · [输出顺序](https://github.com/hatoo/oha/blob/v1.17.0/src/main.rs#L909-L917)

调查某条路由的尾延迟时，把同一普通程序的两个标签和反馈程序放在同一个交错批次，并保留每轮的范围。固定速率下，oha 的 `p99_us` 从计划发送时刻计到响应完成，`first_byte_p99_us` 从实际开始请求计到首字节。定位慢请求时可在独立诊断轮给 oha 加 `--db-url`，按同一请求的计划、实际开始和完成时间计算。两个总体 P99 可能来自不同请求，不能相减拆分等待时间。[oha 请求计时](https://github.com/hatoo/oha/blob/v1.17.0/src/result_data.rs#L144-L158) · [逐请求记录](https://github.com/hatoo/oha/blob/v1.17.0/src/db.rs)

## 构建与核验

需要 Go、Rust、wrk 4.2.0、oha 1.17.0 和 Python psutil 7.2.2。
macOS 可用 `brew install wrk oha` 准备负载生成器。Gin 与 Axum 版本固定在
go.mod 和 Cargo.toml，go.sum / Cargo.lock 保存本次完整依赖选择。

```sh
bench_work="$PWD/../scoop-work/http-new-run"
mkdir -p "$bench_work"
uv run --with psutil==7.2.2 python benchmark/http/build.py --work "$bench_work"
uv run --with psutil==7.2.2 python benchmark/http/verify.py \
  --work "$bench_work" --output "$bench_work/verification" --clients 256 --requests 10
```

`--scoop` 可以指定另一份安装，默认 `~/.scoop/bin/scoop`。构建、cache、二进制、
原始 JSON 和日志都放在仓库外。先完成全部构建和核验，再开始计时。
`verify.py` 在 1／4 worker 下逐字节检查 GET、HEAD、POST、空正文和并发长连接；
JSON 检查值及编码长度。正式样本前后另检查全部接口和连接复用。

## 测量与复跑

```sh
# 1／4 worker，64 连接，五个负载，三次独立进程。
caffeinate -i uv run --with psutil==7.2.2 python benchmark/http/measure.py \
  --work "$bench_work" --output "$bench_work/primary"

# 更高并发的容量对照。
caffeinate -i uv run --with psutil==7.2.2 python benchmark/http/measure.py \
  --work "$bench_work" --output "$bench_work/capacity" --workers 4 --connections 256

# 与上面的 c64、c256 合并观察并发敏感性。
for connections in 1 16; do
  caffeinate -i uv run --with psutil==7.2.2 python benchmark/http/measure.py \
    --work "$bench_work" --output "$bench_work/concurrency-c$connections" \
    --workers 4 --connections "$connections" --case small
done

# 相同请求速率下的延迟；速率应低于本机最慢实现的容量。
caffeinate -i uv run --with psutil==7.2.2 python benchmark/http/measure.py \
  --work "$bench_work" --output "$bench_work/fixed-rate" --workers 4 \
  --case small --case json --rate 20000
```

默认预热 2 秒、测量 8 秒、客户端 8 线程。每轮连接结束后统一等待 0.5 秒再
建立下一轮连接，这段等待不计入吞吐和 CPU 窗口。`--phase-settle 0` 可复现
立即重连场景；本轮原 SDK 在 256 连接时出现过端点创建 EINVAL，后续源码已修复
Darwin TCP 创建与地址快照竞态。修复及仍存在的突发连接损失见
[本轮报告](results/2026-12-06/REPORT.md)。
可用 `--seconds`、`--warmup`、
`--repeats`、`--client-threads`、`--variant`、`--case` 选择配置。固定随机顺序
交错运行四种实现，每个样本使用新服务器进程。成功样本在中断续跑时直接复用；
改变参数使用新的输出目录。失败样本保留错误和服务进程退出信息，其余配置继续
测量；汇总明确记录失败数。wrk 4.2 的 timeout 是已完成响应超出延迟直方图
范围的计数，本轮范围为 5 秒；这些响应仍计入吞吐，越界数单独保留。延迟分位
只覆盖直方图范围内的观测。wrk 使用 gettimeofday 墙钟，越界的实际根因需要另行定位。
连接、读写或 HTTP 状态错误仍使样本失败。预热和计时使用不同的客户端连接，预热进程内的
代码、响应准备及 GC 状态，连接重建进入计时口径。

主矩阵用 wrk 闭环负载。饱和时的 P99 包含排队，不能当作相同请求速率下的
服务延迟。`--rate` 使用 oha 的统一 QPS 限制、latency correction 和截止后排空。
oha 的延迟从预定发起时间计算，包含未及时发起造成的延迟。

每请求 CPU 为测量窗口前后的整个服务进程 user＋system CPU 增量除以完成请求数，
100% CPU 表示一个核。RSS 为该窗口每 100 ms 采样的最大值，不是存活堆或分配量。
客户端 CPU 单独记录。汇总取三次独立进程的中位数，并保存最小／最大值；
分位数的中位数不是把三次请求合并得到的总体分位数。

macOS 没有这里使用的硬绑核。worker 只限制应用执行器并行度，GC、GCD 与
Go runtime 辅助线程仍由系统调度；所有辅助线程 CPU 均纳入结果，线程数单独记录。
P／E 核调度和桌面背景活动保持实际状态，短测不能推断长期尾延迟或统计显著性。

### 运行中调节 nursery 的对照

用配套的 core 和 runtime 构建同一个服务程序，准备 wrk 4.2 并将其加入 `PATH`，输出目录选在仓库外。

```sh
scoop build benchmark/http/scoop/server.scoop --release --keep-symbols --debug-info line-tables -o /tmp/scoop-http-server
uv run --with psutil==7.2.2 python benchmark/http/compare_nursery.py --binary /tmp/scoop-http-server --output /tmp/scoop-http-nursery-run
```

每个样本新启一个进程，使用 4 个 HTTP worker、64 个连接，先在默认范围下预热 2 秒，再保留原配置或由程序调用 `gcSetNurseryRange(4L, 32L)`。脚本在 `/small` 和 `/json` 上交错测试三轮，每次测量 8 秒，从前后两个 `gcNurseryState()` 快照取分配、minor 次数和暂停的差值。测量后在同一进程把范围收至 1 MiB 并核验响应。控制通过服务的标准输入传递。Linux 可传 `--server-cpus 0-7 --client-cpus 12-19` 复现 nuc12 的绑核条件。[双机结果](../../docs/http-server/REQUEST-ALLOCATION-RESULTS.md#运行中调节-nursery-的复测)

## 格式与静态检查

```sh
~/.scoop/bin/scoop fmt --check benchmark/http/scoop/server.scoop
~/.scoop/bin/scoop check benchmark/http/scoop/server.scoop --release
gofmt -l benchmark/http/go
(cd benchmark/http/go && go vet ./...)
cargo fmt --manifest-path benchmark/http/axum/Cargo.toml -- --check
cargo clippy --manifest-path benchmark/http/axum/Cargo.toml --release --all-targets -- -D warnings
uv tool run --from ruff==0.16.10 ruff format benchmark/http
uv tool run --from ruff==0.16.10 ruff check benchmark/http
```

全部测量退出后，用 `python3 benchmark/http/summarize.py --work "$bench_work" --figures /path/to/figures`
生成仓库外的 `combined-summary.json`、`tables.txt` 和两张图；需要 Matplotlib 3.11.0。
汇总包含全部完成响应。两个初版被直方图越界断言中止的窗口只恢复已有吞吐与
延迟计数，缺失的 CPU 不推算；本轮另有配对补充样本。各配置的实际样本数写入汇总。

各轮只提交精简报告与图表，原始测量不提交。[2026-12-06 结果](results/2026-12-06/REPORT.md)。
