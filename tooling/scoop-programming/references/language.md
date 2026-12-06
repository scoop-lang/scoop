# 容易误用的语言规则

这些要点用于选择正确写法；具体程序优先参考同版本 `scoop example`。仓库开发环境还可查 `docs/specs/SCOOP-SPEC.md`；安装包中以配套示例、库声明、API 文档和实际诊断为依据，不要求存在编译器仓库。

## Option 与控制流

`T?` 是 `Option<T>`，存在值写 `Some(value)`，缺失写 `None`。没有 `null` 字面量，也没有 `value != null` 后自动变为 T 的智能转换。解构使用 `case`：

```scoop
fun greeting(name: String?): String =
    when (name) {
        case Some(val value) -> f"Hello, ${value}!"
        case None -> "Hello, guest!"
    }
```

`?.` 产生可选结果，`?:` 提供缺失分支；`!!` 会在缺失时抛出异常，只在实际业务保证存在时使用。`Option` 不变，`T??` 是嵌套两层；安全调用不自动展平原本已经可选的返回值。使用有结果的 `when` 时处理所有变体。更多示例：`language/option`、`language/enum`。

已处理但无需动作的语句分支可写 `case None -> Unit`；`Unit` 与 `()` 是等价的无操作语句。这不允许将任意普通值表达式当作独立语句。

局部变量的初值或某次写回在覆盖或退出前从未被读取时，编译器在名字处报告 `W0801`。只需要右侧的效果时可写 `val _ = operation()`。需要保留可引用的名字时用 `_result`。解构可以逐项写 `_`。

## 值类型、引用与能力

- `struct Point(val x: Int, val y: Int)` 是不可变值，存储字段只能用 `val`。更新写 `point.{x: 8}`，产生副本；不使用 Kotlin 的 `data class` 或 `.copy(x = 8)`。
- 在 `@Unsafe` 中分别对两个按值副本调用 `addressOf`，经一个地址写入只改变对应副本。若字段类型为 `AtomicInt`，副本持有同一个原子对象的引用，每次 `load` 都按指定内存序读取该对象。
- `enum Lookup { Found(String), Missing }` 是带标签的值类型；构造写 `Lookup.Found("Ada")`，匹配并绑定载荷写 `case Lookup.Found(val name)`，绑定完整值写 `case val whole`。裸模式名只匹配 variant，拼错时为编译错误。它不是 `enum class`。
- tuple、struct 和 enum 的复制都是值复制；其中的引用字段仍指向同一对象。`val` 禁止重新绑定，不禁止修改引用对象。
- `==` 的结构比较不自动让自定义值类型实现 `Equals<T>`、`Hash` 或 `ToString`。各入口的名义约束与成员要求不同；例如 `scoop.test.assertEquals` 同时有名义相等和结构相等重载，Option 及具备派生相等能力的 struct/enum/tuple 可以直接使用。字典 key、插值和序列化仍需核对各自声明，不能把一个重载的约束当成所有入口的限制。
- `===`／`!==` 仅比较引用身份。同一个值分别装箱到 `Any` 或接口时，两次得到的对象可以相同，也可以不同。需要保留同一身份时，先装箱一次，再复制该引用或转换它的接口视图。

完整构造、解构、接口化和副本更新见 `language/struct`、`language/interfaces`、`language/overview`。

## 字符串、数值与容器

- 插值使用 `f"Hello, ${name}!"`；普通字符串的 `${name}` 保留原文，不使用 Kotlin 的 `$name` 插值。
- `Char` 表示 Unicode 标量。`String.charLength`、常用容器 `size` 与索引使用 `Long`，例如 `values[0L]`。UTF-8 字节、Unicode 标量、字素簇和终端显示列宽是不同单位。
- `for (letter in 'a'..'z')` 遍历包含两端的 `CharRange`，`'a'..<'z'` 和 `'a' until 'z'` 排除右端，`'z' downTo 'a'` 反向遍历。`step` 接受正 `Int`，步长按合法 Unicode 标量计数。`in` 也检查步长对齐。可运行示例见 `text/strings`。
- 依据 API 使用 `Int`、`Long` 等准确类型；不要假设可隐式转换任意数值变量。需要 Long 常量时用 `0L` 等写法。
- 整数 `+`、`-`、`*` 等运算按位宽回绕，溢出不抛异常。输入能解析为 Long，不保证汇总或单位换算仍在范围内；按实际业务在运算前检查边界。例如非负毫秒汇总可以先检查 `next > Long.MAX_VALUE - total`，超出时保留明确失败。`test/assertions` 有正常、最大值、负值和汇总溢出的完整例子。
- `Array<T>` 只读，数组字面量写 `[7, 9]`；固定长度可写存储使用 `MutableArray<T>`，动态增删使用 `ArrayList<T>`。
- `toArray()` 创建元素序列的浅快照；之后修改原列表不会改变快照序列，但元素引用的对象仍可共享。`List` 等协议和扩展方法的可用性以实际声明及 import 为准。

参考 `text/strings`、`collections/list`、`collections/map`；需要字节、日期或文本算法时再查 `scoop.std` 的配套示例。

## 函数、闭包与协程

`inline fun twice(x: Int): Int = x * 2` 建议 release 编译器尽量在调用处展开正文。属性上的 `inline` 同时作用于已有 getter 和 setter，单个访问器也可以单独标记。override 使用自身声明的建议。递归或代码增长过大时可保留调用，lambda 中的 `return` 仍遵守原有返回边界。

- 表达式体 `fun twice(x: Int): Int = x * 2` 直接给结果；普通块体函数需要显式 `return` 返回非 Unit 结果。参数 binding 不可重新赋值。
- lambda 的末尾表达式为结果；裸 `return` 非法，局部提前返回用明确标签，例如 `adjust@ { x -> if (x < 0) return@adjust 0; x * 2 }`。
- 闭包只捕获外层局部 `val`，不能读取或写入捕获的局部 `var`。快照先保存为 `val`；共享可变状态放在由 `val` 引用的显式对象中。跨线程共享仍需要同步，GC 不提供数据竞争保障。
- 函数值调用按函数类型使用位置参数，不保留原声明的命名参数、默认参数或 vararg 调用便利。
- 未定型的 `{ ... }` 按期望函数类型确定挂起性，例如 `val action: suspend () -> Int = { 42 }`；显式 `suspend { ... }` 也合法。已定型的普通函数值不会自动转换为挂起函数值，需要适配时用新的 lambda 包装。普通 `main` 通过实际事件循环入口进入挂起上下文，不能直接调用挂起函数，也不引入 `kotlinx.coroutines` API。
- `suspend` 不等于后台线程或并行执行。任务取消后仍按 API 使用 `join`／`await` 等待收尾；不把 sleep 当同步协议。

参考 `language/functions`、`language/lambdas`、`async/tasks`。异步 API 的完整入口与资源管理见 [libraries.md](libraries.md)。

## 可见性与泛型

文件级 import 位于 package 之后、顶层声明之前。现有语句块也允许 exact、alias 和 star import：从声明之后生效，嵌套块继承，离块恢复；块内不能 public import。导入解析当前 Cone 和直接依赖提供的可见名称，不自动增加 Cone 依赖。跨包顶层函数和值可直接写 `a.b.f(...)`、`a.b.value` 或 `a.b.counter += 1`。点号链先绑定作用域中的首段，绑定后在该接收者上解析；首段未绑定时选择最长可见包前缀。首段被遮蔽时使用 import alias。声明引用先导入，再写 `::name` 或 `::alias`。完整项目见 `language/imports`。

声明默认 `internal`，边界是 Cone。公开类型、构造器、成员及 companion 按各自规则显式公开；`public class` 不会自动公开其构造器，`public interface` 也不会自动公开全部成员。接口实现显式声明 conformance，并按合同写 `public override`；同名方法不等于实现接口。

名义泛型不变，`Box<Child>` 不自动成为 `Box<Parent>`；不使用 Kotlin 的 `in`／`out` 投影或 `*`。类型位置写完整类型参数，调用点可按规则推断。interface 方法本身不能带方法级类型参数。需要复杂泛型约束或条件实现时查当前声明、规范和诊断，不凭 Kotlin 经验构造签名。

跨 Cone 示例见 `language/visibility`；泛型和 companion 见 `language/generics`、`language/companion`。公开 codec 的示例见 `json/typed`。

为条件接口生成方法时，把 `@GenerateWith("my.generator", ["I<T>"])` 写在实现类型或实际实现接口的 companion 上。`override interface I<T> where ...` 声明可用条件，生成正文和调用处都遵守该条件。派生类也可以选择从基类继承且仍需补齐的条件接口。

## 编译期文件与环境

先查 `language/compiler-inputs`，按显示路径保存项目及资源。core 的 `scoop.compiler` 不进入默认 prelude。可以写 `scoop.compiler.includeStr(...)`，也可显式导入 includeStr、includeBytes、includeDir 或 env 后使用短名。
- includeStr 返回严格 UTF-8 的 String；includeBytes 返回不可变 `Array<Byte>`；includeDir 返回 EmbeddedDir，files 中每项含 path 和 bytes，按相对路径排序，下标查询返回 `Array<Byte>?`。
- 固定字节资源可声明为 top-level／object／companion 中的 `const val data: Array<Byte> = includeBytes("data.bin")`；引用和跨 Cone 消费直接使用静态数据，普通数组构造仍不是 const 表达式。
- 路径相对调用所在源码目录，目标和全部 symlink 解析后的目标都须留在定义 Cone 内。includeDir 对每一项执行检查，include／exclude 不绕过边界检查；glob 使用 `/` 和区分大小写的完整相对路径，`**/*.txt` 包括根目录文件。
- env 返回 `Option<String>`，仅接受以区分大小写的 `SCOOP_` 开头的名称。缺失为 None、空值为 `Some("")`；读取定义 Cone 编译时的宿主环境，运行期改变环境不改变嵌入值。
- 输入必须编译期可确定；普通局部 val、函数形参或运行期数组不合法。include／exclude 使用常量 String 数组字面量。`val version = env("SCOOP_VERSION") ?: "dev"` 合法；不把尚未实现的常量 Elvis／when 当作路径计算或 const 初始化能力。
- 这些 intrinsic 没有运行期 callable 入口，不能取函数引用，alias 亦然；getCurrentSourceLocation 也不能取引用。相同常量对象是否共享 identity 不作保证。

## 错误与确定性释放

用普通 `try`／`catch`／`finally` 表达错误和收尾。`Exception.message` 是可选值，必要时写 `error.message ?: "fallback"`。从示例取得异常构造器签名，不假设它接受裸 String。

文件、流、连接、响应和 native 句柄按其 API 使用 `use`、`useAsync`、专门的作用域函数或 `try/finally` 关闭。GC 不代替确定性释放，`val` 也不表达资源所有权。普通应用优先使用公开库，只有实际 native 互操作需求才进入指针、FFI 和 GC 契约。
