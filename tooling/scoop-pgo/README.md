# Scoop PGO

`scoop-pgo` 是配套主驱动的外部命令，安装到 `<sysroot>/libexec/scoop/commands`，通过 `scoop pgo` 调用；Windows 对应 `sco pgo`。它保存构建设置、运行训练程序并管理计数合并，编译和链接仍使用正常 `scoop build`。详细合同见 [profiling 设计](../../docs/profiling/DESIGN.md)。

## 使用

支持 profiling 的目标包包含 Profiling/full 训练库与 Release/full 无探针库。装好目标后即可运行训练和优化。

```sh
scoop-install target add aarch64-apple-darwin
scoop pgo instrument . -- data/train-small.json
scoop pgo instrument . -- data/train-large.json
scoop pgo optimize -o dist/app
```

数据缺省保存在调用 cwd 下的 `target/pgo`。可用 `--data-dir` 选择另一集合；`--target-dir` 仅控制普通构建输出和缓存，不移动训练数据。PGO 要求一个 executable 根，workspace 用 `-p group:name` 收窄选择。instrument 对源码 Cone 默认 `--export-ir full`，也可显式选择 off/default/full；系统组件的模板固定为 full。

要让预编译库使用应用反馈，训练时用 `--rebuild-cone` 指定解析图中的库，可重复指定。版本取自应用；使用开发 sysroot 时可在 `<sysroot>/src/<name>` 提供源码，发行安装可用 `--cone-path` 指向相应库目录或其工作区。两阶段重编的 full 库分别写入应用构建目录的 `pgo-libraries/profiling` 和 `pgo-libraries/release`。`optimization.json` 中的 `profile_use.source_cones` 列出各源码库实际采用的反馈。

```sh
scoop pgo instrument . --data-dir target/json-pgo --rebuild-cone scoop:scoop.json --cone-path ../scoop-base-cones -- corpus/train.json
scoop pgo optimize --data-dir target/json-pgo -o dist/decoder
```

在需要分析虚方法或接口分派的源码 Cone 中设置 `[optimization].collect-receivers = true`。两次 instrument 会把各进程的类型次数相加，optimize 按调用点与内联上下文选择至多一个带检查的直接调用。使用 `--no-run` 时按提示同时设置 `SCOOP_PGO_RECEIVERS=1`。每个训练进程写出自己的 `receivers.toml`，合并结果见 `merged/receivers.json`。

用 `scoop pgo instrument . --opt inline-growth=96,poll=32` 训练后，`scoop pgo optimize` 复用这组策略。`scoop pgo optimize --opt calls=direct` 只覆盖调用档位。运行频率按实际调用点调整允许的内联决策；报告中的 `optimizer`、`estimate.heat` 和 `region_remaining_growth` 可对照基础值与局部选择。

后续命令复用实际选择的根、target、导出策略及路径已解析的构建选项；optimize 省略 root 时不会重新选择当前 workspace 的默认成员。切换 cwd 时显式指向原 `--data-dir`。jobs、输出、缓存、诊断、工具及配套预编译资源位置可以覆盖；不同根、目标、导出策略或语义选项使用另一数据目录。源码修改允许继续训练，过期正文的数据按正常匹配规则回退。

训练命令会显示本次 run 的目录名。若交互与批处理使用相同的训练请求数，在优化命令中给交互 run 三倍权重，便可按 3∶1 合并两类请求。例如 `scoop pgo optimize --run-weight run-ABC123=3`。将示例名称替换为实际目录名，可重复指定不同 run。每个进程的频次和类型次数同时加权，省略的权重为 1。省略全部权重会恢复原始合计。

用 `scoop pgo compare first/merged/profile.json second/merged/profile.json` 比较两个同目标的采集结果。JSON 中的 `entries`、`branches`、`receivers` 给出各类观测的整体重合度，分支和接收者另有逐站点结果。0 表示没有相同的观测分量，1 表示分布完全重合，`null` 表示一侧没有样本。报告包含两侧的缺测、实测零、仅单侧出现和正文变化占比，以及变化最大的十项。大总数以十进制字符串输出。

程序参数只放在 `--` 后，包括空参数和以 `-` 开头的参数。PGO 保留程序的 stdin/stdout/stderr、原生 argv 和业务退出状态。非零业务退出仍可提供有效样本；程序成功但没有产生计数会报告采集失败。PGO 摘要写 stderr，结构化信息写入数据目录。

```sh
# 需要外部宿主、手动启动或另一台机器执行时，仅生成训练程序和采集目录。
scoop pgo instrument main.scoop --data-dir training --no-run -- input.json
# 按输出提示设置 SCOOP_PROFILE_DIR 并运行程序，完成后合并及反馈构建。
scoop pgo optimize --data-dir training

# 观察哪些内联/字符串融合决策实际消费了动态频次。
scoop pgo optimize --data-dir training --emit optimizations --dump-dir observations
```

optimize 自动选择 Release/full 系统库，要求至少一个正常优化决策实际使用反馈，成功后生成无探针的 binary；不会自动运行结果。保留为外部调用的系统函数使用组件中的普通 Release 机器码，并未按当前应用数据重编译。第三方预编译库的缺探针或缺映射情况会单独报告。

## Linux 上用 CPU 样本指导内联

在 x86_64 GNU 目标上，通过 `sample-build` 生成带行表的普通 Release 可执行文件和配套独立调试文件。使用提供用户态分支栈的处理器与 Linux perf 录制同一映像。例如，以下三条命令从源码构建输入项目，采集一次完整解码，再用其热点指导追加内联。

```sh
scoop pgo sample-build . --data-dir target/cpu -o target/decoder
perf record -e cycles:u -j any,u --buildid-all -o target/cpu/perf.data -- target/decoder corpus/train.json
scoop pgo optimize --sample-build target/cpu/sample-build.json --perf-data target/cpu/perf.data -o target/decoder-pgo
```

在第一步用 `--rebuild-cone scoop:scoop.json` 可将库的独立正文纳入采集映射。反馈构建沿用相同库范围。转换按 ELF build ID 匹配映像，读取匹配的调试文件及本次编译的符号映射。`samples/profile.json` 记录函数和调用位置的相对样本权重，并列出歧义与未归属的权重。输入未变时可复用 `samples/counts.sampleprof` 和索引。给最后一步添加 `--emit optimizations --dump-dir target/cpu/decisions` 可查看采用 `cpu-sample` 的调用点。开发工具链可用 `--llvm-profgen` 和 `--llvm-profdata` 指定同版 LLVM 22.1 工具。

## 数据与失败处理

`build.json` 保存最近一次成功训练构建；`builds/<link-fingerprint>/` 保存其独立映射副本；`runs/<run-id>/run.json` 记录运行配置与状态，其进程子目录由 runtime 写入 `counts.profraw` 和 `runtime.jsonl`。`merged/` 保存 `counts.profdata`、可直接用于低层 `--profile-use` 的 `profile.json`、`summary.json` 和输入更新记录。`optimization.json` 保存反馈消费者和最终输出路径。runtime 时间信息不混入执行频次。

在 `merged/summary.json` 的 `program` 中，`measured_blocks` 与 `missing_blocks` 给出有记录的物理函数中可以还原和缺测的块数，`zero_blocks` 是实测为零的子集。`hot_threshold`、`cold_threshold` 是按全程序执行量计算的块次数阈值。只有零计数或没有观测时，两者均为空。同一报告的 `functions[].entry` 给出实际机器函数的独立入口次数。`bodies` 中位置零的次数还包含内联执行。反馈编译把同一分布写入 LLVM。发生额外内联时，只有能按原调用位置和目标扣除实测次数的定义才携带调整后的入口计数。

用 `scoop pgo instrument --profile-counter-layout tree` 比较生成树插桩。`direct` 在每个逻辑观察位置计数，缺省的 `local` 共享线性区域并使用条件分支差值。`tree` 从非树边还原同一物理函数和内联副本中的普通控制流。三种布局各用一个数据目录，均可直接用于后续 `optimize`。

使用 `scoop pgo optimize --profile-switch-weights` 可把训练得到的 default 和各 case 次数送入 LLVM。省略该选项与显式开启的两次构建使用同一训练索引。优化报告的 `switches` 列出 case 值、原始次数和最终权重。

`scoop pgo optimize --profile-loop-unroll` 对已有固定分块的引用读取循环使用已测入口、回边和全程序热度。优化报告的 `loop_trips` 列出次数和建议因子，后端按现有循环合法性选择实际展开。省略选项可用同一训练索引构建静态展开对照。

在配置 `[optimization].collect-receivers = true` 的 Cone 中，训练还会记录托管函数引用和闭包的实际调用正文。用 `scoop pgo optimize --profile-callable-targets` 为占优目标生成带守卫的直接调用。报告的 `callable_targets` 列出各目标、未归属次数和选中的正文；同一正文的不同捕获值合并计数。

动态字节复制采集实际长度。用 `scoop pgo optimize --profile-copy-lengths` 为高频的短长度生成相等检查和定长复制。报告的 `copy_lengths` 列出精确长度、其余次数和采用的守卫。动态复制在库内时，可用 `--rebuild-cone` 同时训练和反馈编译该库。`scoop pgo compare` 只将相同精确长度的已知次数计入重叠率。

在 Darwin 上给 `scoop pgo optimize` 增加 `--profile-function-layout` 可按仍保留的高频直接调用排布函数。使用相同数据目录分别运行带选项与省略选项的 optimize，可复用同一批编译对象，单独对比布局。每个源码 Cone 的反馈摘要在 `hot_calls` 中列出达到热阈值的调用及其次数。

`runtime.jsonl` 同时保存 GC 总指标与事件时间线：`gc-cycle-begin/end` 描述完整或重启的收集周期，`gc-slice` 分开记录停稳等待、暂停和 worker CPU，`gc-phase` 关联周期与暂停片段。增量周期可以跨多次暂停；plan 包含 copy，reclaim 包含 vm-return，嵌套区间不要重复相加。时间以 runtime 初始化为原点，单位为纳秒。时间线最多保留 8,192 条事件，`gc-trace.dropped` 明确报告截断；总指标仍覆盖完整运行。

训练默认追加；合并累加整数计数并保留全零记录。输入未变化且合并结果存在时直接复用；实际输入缺失、损坏或合并失败时停止，保留已有合并结果与 binary。编译失败不启动旧程序，配置不匹配不替换现有 binary。同一目录通过普通文件锁串行操作；不包含后台任务或隐式数据上传。

## 开发

```sh
cargo build -p scoop -p scoopc -p scoop-pm -p scoop-pgo --bins
python3 scripts/build_external_command.py scoop-pgo --sysroot /path/to/development/sysroot
```

主驱动分发时向子进程传递 `SCOOP_DRIVER` 和 `SCOOP_SYSROOT`。直接调用独立程序可传 `--scoop`、`--sysroot`；开发目录还可通过 `--llvm-profdata` 指定配套 LLVM 22.1 工具。正式安装从自身 LLVM 工具目录定位，不从任意 PATH 选择另一版本。`--profile`、`--release`、`--profile-use`、`--profile-use-required` 由命令管理，显式传入会报错；`--emit-slib` 和 `--tests` 不属于训练入口。
