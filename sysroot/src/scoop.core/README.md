# scoop.core

Scoop 的核心库，定义基本类型、值类型协议、数组、字符串、异常、协程原语与资源释放协议。编译器的语法和类型规则建立在这些声明上。核心类型与常用函数默认导入，日常代码可以直接使用 `Option`、`Array`、`println` 和 `use`。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 基本值与可空值 | `Boolean`、整数、`Float`／`Double`、`Char`、`Unit`、`Option<T>` |
| 文本与顺序容器 | `String`、`StringBuilder`、`Array`、`MutableArray`、`List`、`ArrayList` |
| 运算和遍历 | `Equals`、`Hash`、`ToString`、运算符接口、`Iterable`、区间 |
| 任务与上下文 | `CoroutineScope`、`Job`、`Deferred`、`context` |
| 资源、编解码与观察 | `Disposable`、`Closeable`、`use`、`ValueEncoder`／`ValueDecoder`、`typeInfo`、`DebugPrinter` |
| 进程级年轻代容量与分阶段统计 | `gcSetNurseryRange(minMiB, maxMiB)`、`gcNurseryState()`、`GcNurseryState` |
| 原生互操作 | `Ptr`、函数指针、FFI 注解、原子类型、数据借用 |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.core" = "0.1.0"
```

以下片段使用公开 API：

```scoop
fun main() {
    val values: Array<Int> = [1, 2, 3]
    val name: String? = Some("Scoop")
    println(name ?: "Anonymous")
    println(values[0L])
}
```

## 使用约定

`T?` 是 `Option<T>` 的简写，缺失时写作 `None`，有值时写作 `Some(value)`。只需判断是否有值时，直接读取 `name.isSome` 或 `name.isNone`。这两个只读属性只检查最外层，`Some(None)` 仍然有值。

数组和字符串的公开索引使用 `Long`，字符串索引按 Unicode 标量计数。

`struct`、`enum` 和 tuple 按值复制；`class`、字符串和数组保存引用。普通整数算术与需要受检溢出的算术应按各自合同选择，受检数学入口见 `scoop.math`。

资源用 `use` 表达确定的释放作用域；挂起资源的关闭能力由相应异步库提供。协程原语定义任务语义，实际线程执行器和 I/O 事件循环分别由 `scoop.concurrent`、`scoop.asyncio` 提供。原生指针借用仅在规定作用域内有效。

## 示例与参考

- [核心语言示例](examples/README.md)
- [语言与核心库规范](../../../docs/specs/SCOOP-SPEC.md)
- [标准基础库](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.std/README.md)
