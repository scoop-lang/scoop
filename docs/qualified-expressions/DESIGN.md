# 包限定表达式

连续点号链先按表达式作用域绑定首段。已有绑定时整条链沿该接收者解析，成员不存在或实参不匹配会在该路径报错。首段未绑定时按 import 的最长可见包前缀选包，在该包中解析顶层函数或值。例如 `scoop.compiler.env("SCOOP_BUILD_TAG")` 可直接调用，`a.b.counter += 1` 使用属性本身的 getter 与 setter。首段被遮蔽时可通过 import alias 选择包声明。

Parser 保留现有点号和调用结构，HIR 使用源文件可见范围和 typed binding 完成选择。函数值保持既有的 `::name` 与 `receiver::member` 语法。完整规则见[语言规范 12.4.5](../specs/SCOOP-SPEC.md#1245-表达式中的包名与-import)和[编译器规范 2.2](../specs/SCOOP-IMPL-SPEC.md#22-hir)。
