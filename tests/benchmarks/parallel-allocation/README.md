# 分配统计对照

单 mutator 使用相邻的 `../allocation.scoop`。四 mutator 的 `program.scoop` 只读取临时对象的字段，release 可能消除分配，保留作对照。测量真实并发分配用 `retained.scoop`，每个线程在独立的共享槽中连续发布 200,000 个对象，合计 800,000 次。join 后执行显式 full 并读取四个槽，正常输出为 `2000000`。该负载同时包含屏障和 full 的成本。比较时两端使用同一源码。

先用宿主 C 编译器将 [native.c](../../fixtures/language/callback/native.c) 编译成 object，再用 `ar rcs` 归档为工作目录中的 `libm34_allocation_bench.a`。它负责创建并等待四个线程。构建时传入 `--library-path <工作目录>`。双方使用相同的 release profile 和目标参数，分别选择配套的工具、runtime、sysroot 与缓存。Linux 另传实际 target 和 unwind prefix。

计时前以 `SCOOP_GC_STATS=1` 检查真实分配。默认 64 位布局的 800,000 个 Item 至少占 19,200,000 B，默认 nursery 下应有 minor。诊断和正式计时分开执行。

```sh
python3 tests/benchmarks/parallel-allocation/run.py \
  --single <单线程可执行文件> --parallel <四线程可执行文件> \
  --revision <实际版本> --output <报告.json> --runs 7
```

脚本复用已有 `tests/benchmarks/measure.py` 的计时、输出与 GC histogram 检查，分别运行关闭／开启
GC 诊断的组合，保留全部样本。其他构建、测试与清理须在该宿主的测量结束后执行。
