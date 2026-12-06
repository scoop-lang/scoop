# scoop.math

数学库，提供定宽整数受检算术、Float／Double 数学函数，以及不可变的大整数和十进制数。适合需要明确溢出、精度和舍入规则的数值计算。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 受检整数算术 | `addExact`、`multiplyExact`、`powExact` |
| 商与余数的取整 | `floorDiv`／`floorMod`、`ceilDiv`／`ceilMod` |
| 浮点数学 | `sqrt`、`log1p`、`fma`、`nextUp`、`scalb` |
| 任意精度整数 | `BigInteger`、模运算、位运算、素数 API |
| 精确十进制 | `BigDecimal`、`MathContext`、`RoundingMode` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.math" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.math.*

fun main() {
    println(addExact(40, 2))
    val amount = BigDecimal.parse("12.50") + BigDecimal.parse("0.25")
    println(amount)
}
```

## 使用约定

`BigInteger` 与 `BigDecimal` 都是不可变 class，运算返回新结果。大数与标量不隐式混算，使用相应工厂或明确的转换。

`BigDecimal` 的相等、排序和 hash 按数值比较，忽略 scale；需要比较表示时使用 `sameRepresentation`。默认除法要求有限且精确的十进制商，循环小数应显式传 `MathContext` 舍入。`setScale` 控制小数位，`MathContext` 控制有效数字。

浮点初等函数采用目标 libm／CRT 的结果和精度保证。不同目标可能有末位或特殊值差异；LLVM-MinGW MSVCRT 的 `fma`／`fmaf` 不保证融合的单次舍入。素数 API 显式接收 `scoop.random.Random`，大数算法不承诺常数时间。

## 示例与参考

- [标量、大数与舍入示例](examples/README.md)
- [数学库规范](../../../docs/specs/SCOOP-MATH-SPEC.md)
- [算法参考与许可](../../vendor/num-bigint/README.scoop.md)
