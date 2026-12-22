# 生成跨语言绑定所需的 LSP 查询缺口

调研基线为 Scoop 0.1.6（`ef878ae9a`），在 macOS arm64 验证。0.1.8 已提供 [公开函数查询](CLI.md#公开函数与重载)。下文记录需求及验收范围，原有展示查询保持原行为。

**最小需求**是从消费 Cone 一次查询直接依赖的若干公开导入路径，取得完整重载组、实体身份和结构化源码签名。消费方只要有项目、依赖和包声明，就应能生成调用代码。查询不要求已有调用点、库源码或文档站点。

## 0.1.6 的展示查询为何不够

用普通 library `dev.acme:scores:0.1.0` 和独立 dynamic-library 消费项目验证。后者通过 `artifact` 直接引用前者编译出的 `.slib`。

```scoop
package dev.acme.scores

public fun add(a: Int, b: Int): Int = a + b
public suspend fun score(name: String, lookup: suspend (String) -> Int): Int = lookup(name) + 2
public fun pick(value: Int): Int = value
public fun pick(value: Long): Long = value
public fun String.lengthPlus(n: Int): Int = n
internal fun hidden(value: Int): Int = value
```

| 当前入口 | 实测现象 | 对生成代码的影响 |
| --- | --- | --- |
| `symbols`、`workspace-symbols` | 源码符号包含非公开函数。按完整导入路径查找返回空。在消费项目搜索未引用的产物函数也为空。 | 无法判断某个名称能否从指定依赖导入。 |
| `hover` | 能显示 `score` 的两层挂起效果。但在声明处，`String.lengthPlus` 显示为 `fun lengthPlus(n: Int): Int`。另测 `context`、`@Unsafe` 和可见性均未显示。 | 按显示文本生成调用可能遗漏接收者、上下文或安全要求。 |
| `signature` | 调用点显示 `score(name: String, lookup: suspend (String) -> Int): Int`。外层的 `suspend` 丢失，参数是显示标签。 | 可能把异步入口生成为同步入口。 |
| `definition` | 消费无源码附件的产物时，调用点 hover 成功，定义位置为空。 | 源码位置无法替代声明身份。 |
| `diagnostics --stdin` | 能验证候选正文。无诊断时状态为 `empty`，存在错误时可为 `partial` 且退出码仍为 0。 | 适合生成后检查，无法在生成前发现完整接口。 |

## P0　首批绑定生成需要

- [x] **按直接依赖和公开路径批量查找。** 在文件所属的消费项目、目标及 purpose 下，按锁定的提供方和完整路径查询值命名空间。复用现有公开绑定解析。一个请求共用同一快照，按输入顺序逐项返回。验收时使用只含包声明的文件，查到未调用的 `add` 和 `score`。不存在、private、internal 均无候选。传递依赖不能被直接选为提供方。
- [x] **返回可区分的重载和声明身份。** 每个候选给出公开导入路径、提供方、实际声明方、带种类的持久实体身份和声明归属。相同实体按身份去重，不能用名称或位置合并。验收时 `pick` 返回两个不同函数，客户端能够区分 Int 与 Long 版本。无源码附件时仍有身份和签名。
- [x] **返回递归的源码类型。** 普通函数和每个嵌套函数类型分别保留挂起效果、接收者、参数和结果。具名类型给出声明身份及类型实参，区分 core 类型、用户类型、类型参数、托管函数和原生指针。验收时 `score` 外层和 `lookup` 均为挂起，回调入参为 String、结果为 Int。另测普通回调、别名和 `Int?`。不把协程转换后的 Continuation 和 CoroutineStep 当成源码接口。
- [x] **保留调用限制。** 给出参数名和顺序、默认值可用性、变长元素类型、接收者、上下文、泛型参数、安全性和影响 release 调用的条件。验收包含 `String.lengthPlus`、`context(session: Session)`、`@Unsafe`、默认参数和 vararg。客户端应能逐项解释不能自动绑定的原因。
- [x] **明确版本和失败语义。** 能力协商与结构化结果要可识别版本。区分零候选、重载组、项目或依赖不可用、类型未确定。保留现有诊断编号和位置。用混合请求验证一个名字未匹配时其余项仍能对应输入。缺失目标库或锁图错误不能表示成正常的空列表。不能用 `Any`、`Unit` 或标签字符串补全缺失类型。

## P1　定位与枚举

- [x] 有源码时返回声明位置及可用的重导出路径，方便定位生成失败的声明。覆盖别名、重导出和无源码附件三种情况。
- [x] 提供按 Cone 或 package 枚举公开入口的能力。验证 workspace 成员、测试源码和条件平台的边界。显式导出名单不依赖全量枚举。

## 回归验证

[公开函数 fixture](../../tests/fixtures/lsp/exports/check.py) 用只有包声明的消费文件，比较源码与无源码附件产物的签名和持久身份。另测别名与重导出、跨目标条件、生产与测试源码的边界、无效依赖诊断和传递依赖不可直接选择。

[slib 回归测试](../../compiler/slib/src/artifact_file/tests.rs) 以逆序身份传入直接依赖。构造依赖闭包时先按身份排序再做二分查找，产物本身仍按依赖优先顺序读取。

## 生成器负责的部分

Python 类型映射、支持哪些重载、C ABI 封送、异常转换、异步任务的取消和生命周期、wheel 打包都留在 scoop-python。LSP 不生成胶水代码、不需要启动事件循环。最终仍由普通 Scoop 构建检查生成的调用。
