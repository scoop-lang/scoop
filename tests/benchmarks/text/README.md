# Scoop 文本库本地基准

七个独立 release 消费者测量 GB18030 → UTF-8 的 4 KiB 增量块、NFC／完整折叠、五份词典的混合文字、完整文本列宽、UTS #46、Punycode，以及列宽加 readline 的真实 viewport 渲染。输入在计时前准备；编码缓冲复用，转换器和结果分配仍计入测量。readline 测量同时调用完整列宽 API 和现有渲染器，不将每标量宽度相加当成完整文本宽度。

`metrics.c` 只读取既有 runtime 诊断计数器和单调时钟，不实现文本算法。记录处理字节、checksum、墙钟时间、GC 分配字节、峰值 RSS 和 GC pause；耗时不作为正确性门槛。每个消费者只声明所需库，用最终 executable 大小观察实际产物选择。

```sh
python3 tests/benchmarks/text/run.py --sysroot /path/to/development/sysroot \
  --work-dir /path/outside/repository/text-benchmark
```

默认每项执行三次，原始结果保存在仓库外工作目录。`--kind` 可只运行一个工作负载，`--runs` 调整次数；`--scoop` 和 `--linker` 选择既有配套工具。脚本在工作目录组装普通临时 Cone，从预编译系统 `.slib` 构建，不重建系统库或修改发布资源。本次只要求本地验证。

传入 `--reference-sysroot` 可用同一消费者源码对比另一份预编译库；`--reference-scoop` 选择其配套编译器入口，适用于产物格式不同的工具链。两边先完成构建，再按轮次交替启动新进程测量；保存每轮结果和中位数，并检查 checksum 一致。Unicode 版本、平台后端和工作负载仍须在报告中说明，这组计时不能单独证明所有输入的语义等价。
