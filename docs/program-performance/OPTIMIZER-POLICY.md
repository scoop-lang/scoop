# 普通 Release 的优化策略与校准

`scoop build/run/test --release --opt KEY=VALUE,...` 可单独覆盖源码 Cone 的策略。直接调用 `scoopc build --profile release` 时也接受 `--opt`。同一有效策略复用编译缓存，已发布的库沿用其生产配置。可用下面的命令核对产物的 `optimizations.json` 与相应函数的 MIR。[参数合同](../specs/SCOOP-IMPL-SPEC.md#219-优化与物理定义选择)

```sh
scoop build . --release --opt escape=partial,calls=direct,poll=32 \
  --emit all --dump-dir target/compare
```

| 决策 | 缺省与依据 |
| --- | --- |
| 逃逸 | `escape=partial`。能证明对象在当前路径只读字段时保留标量，在需要发布对象的边物化。构造副作用、别名、异常、可观察身份及释放钩子继续约束变换。 |
| 去虚化和内联 | `calls=inline,inline-growth=128,rounds=3`。精确接收者走直接目标，成本允许时展开，后续逃逸分析可据此看见字段。未知接收者保留动态分派。增长参数是 `min(caller_size / 2 + 参数, 384)` 的常数项，取零仍计入 caller 自身大小。轮数是上限，不动点提前结束。 |
| safepoint | `poll=64`。在已证明有界的循环中，普通整数指针读取也可进入无逐次轮询的内层，顺序和尾段保持。16、32 可缩短单块间隔，1 关闭可选分块。带可能触发 GC 的调用、原子访问和未知副作用仍走原有路径。 |
| CFG | `cfg=threaded`。穿透正常空跳转，保留循环轮询头、异常入口和条件副作用。切换 `basic` 可观察常规 CFG 化简后的对照结果。 |

## 校准

Apple M3 Ultra、macOS arm64、LLVM 22.1.8。以同一组预编译依赖编译四个独立内核，逐项改变参数，交错运行十轮，每个内核和构建每轮一个新进程。首轮预热，余下九轮核对校验和，CPU 用进程时钟包围内核，分配用 nursery 累计字节的差。表中为九轮的 CPU 中位数。这个口径和 HTTP 的每请求延迟分开记录。

| 内核 | 参数对照 | CPU | 其他观测 |
| --- | --- | ---: | --- |
| 创建 750,000 个对象，每 1,024 个发布一次 | `local → partial` | 1.563 → 0.377 ms | 18,000,000 → 17,592 B，正好 733 个 24 B 的对象。 |
| 已知类型接口调用 2,000,000 次 | `direct → inline` | 7.184 → 1.505 ms | 48,000,000 → 0 B。MIR 从直接调用变成调用者的标量运算，未知类型对照仍为接口调用。 |
| 重复读取 8 KiB 字节缓冲，有短尾 | 每 1 / 16 / 32 / 64 次轮询 | 16.920 / 10.522 / 9.715 / 9.279 ms | 四个校验和一致。静态 MIR 中，单次轮询版为原循环，分块版有独立的完整块与尾段。 |
| 嵌套分支的整数计算 8,000,000 次 | `basic → threaded` | 8.781 → 8.772 ms | `diamond` 的普通可达块从 8 个减至 6 个，移除两段空跳转。平均 CPU 为 8.829 / 8.838 ms，差异落在重复波动内。 |

在已知接收者内核中把增长常数从 128 分别改为 64、192，CPU 中位数为 1.505、1.498、1.504 ms。轮数 1、3、5 的结果也接近。保留 128 和三轮还考虑到 ArrayList 遍历的调用点确实会用到增长额度，跨轮传播与早停另有专测。[内联增长校准](INLINE-GROWTH.md) · [交互优化测试](../../compiler/mir-lower/src/tests/optimization/iterations.rs)

## 验收

正式 CLI 用同一程序验证三个策略组合。断言覆盖罕见逃逸边上的物化、确定和未知接收者、指针循环的完整块与短尾、含收集调用的反例、CFG 可达块和移动 GC 下的结果。训练可以在上述配置内调整调用点热度；单个服务或某个尾百分位的结果不能外推到缺省策略。[正式用例](../../tests/fixtures/compiler-correctness/optimization/lowering/optimizer-policy/fixture.toml)
