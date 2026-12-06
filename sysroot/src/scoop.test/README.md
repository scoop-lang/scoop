# scoop.test

普通 Scoop 测试库，提供测试标记、断言、生命周期钩子和结构化失败数据。`scoop test` 为测试声明建立静态目录并执行；测试可以直接调用应用或库的公开 API。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 标记测试 | `Test`、`Ignore` |
| 前后置钩子 | `BeforeTest`、`AfterTest` |
| 值与条件断言 | `assertEquals`、`assertNotEquals`、`assertTrue`、`assertFalse` |
| 身份与异常断言 | `assertSame`、`assertNotSame`、`assertFailsWith`、`fail` |
| 失败与执行数据 | `AssertionFailure`、`scoop.test.execution` |

## 依赖与入门

在被测 Cone 的 `Cone.toml` 中声明测试依赖：

```toml
[test-dependencies]
"scoop:scoop.test" = "0.1.0"
```

以下片段使用公开 API：

```scoop
package demo.tests

import scoop.test.*

@Test
private class ArithmeticTest {
    @Test
    fun addsValues() {
        assertEquals(4, 2 + 2)
    }
}
```

## 使用约定

在应用或库的 `[test-dependencies]` 中声明 `scoop.test`，将测试放进该 Cone 的测试源码，使用 `scoop test --release` 运行。

`assertEquals` 按被测值可用的相等能力选择实现；对象身份用 `assertSame` 单独表达。异常断言接收真实执行块，并返回捕获的异常以继续检查。

普通 API 行为使用 Cone 测试。需要验证编译错误、CLI、链接或外部进程控制的行为时，使用仓库对应的 fixture；不把实现细节快照当作普通行为测试。

## 示例与参考

- [断言与生命周期示例](examples/README.md)
- [测试支持规范](../../../docs/specs/SCOOP-SPEC.md#16-测试支持)
