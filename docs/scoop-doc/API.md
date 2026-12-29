# 离线 API 文档数据

`scoop doc` 随 HTML 站点发布 schema 1 的 JSON 数据。工具链的目标包将站点安装在 `docs/<canonical-target-triple>/`。项目可运行 `scoop doc . --output-dir target/docs` 生成包含依赖的站点。多根文档的每个子站点各有自己的索引。

每个站点都包含索引和分 Cone 的声明文件。

- `api/index.json` 保存 schema、target 和 cones。每个 Cone 条目包含文档 key、完整 coordinate 和相对于站点根目录的 file。
- `api/<key>.json` 保存 schema、coordinate、declarations 和 bindings。声明包含 key、alternateKeys、parent、package、name、qualifiedName、kind、visibility、property（getter/setter 各自的可见性）、signature、publishedEffects、receiver、equalityRequirements、aliases、source、url、documentation、relations。
- `bindings` 保存 package、name、target、reexport。公开重导出的绑定保存在提供该导入路径的 Cone 中，target 指向原声明的文档 key。package 按标识符分段，保留需要反引号的名称。

效应声明和集合别名的 `kind` 分别为 `effect` 与 `effectalias`。签名保留载荷类型、处理权限、行参数、显式效应行、排除项及 `using` 前缀。文档只列出源码声明，编译器内部用于传递载荷的构造器和字段不会成为可调用的 API。

可调用声明的 `publishedEffects` 是 HIR 发布契约的显示文本。它区分显式上界、推导结果和无正文时的默认上界，分别列出调用本身、各个回调参数和返回值的潜在调用效应。行参数在契约内按同一编号显示，`Ω` 表示没有进一步限制。没有对应调用契约时为 `null`。

签名与 receiver 来自文档投影，包含普通／挂起函数、泛型和成员要求，沿用文档对默认表达式的 `…` 显示；需要默认值正文时查看给出的源码。source 保存可用路径、UTF-8 byte range、一基行号及文档源码链接；源码未提供时不伪造路径。documentation 只转写原注释和标签，包括已记录的 throws、资源责任与示例引用；null 表示未记录。目标字段表示这份数据的实际选择，不还原未记录的源码条件，也不承诺其他目标有相同接口。

## 查询

[独立阅读器 scoop-api](https://github.com/scoop-lang/scoop-api) 读取上述数据。安装后可查阅目标包或项目生成的文档。0.1.0 使用 `scoop.codec` 生成器，已安装时可跳过第一条命令。Windows 使用 `sco`。

```sh
scoop install scoop:scoop-codec-generator
scoop install scoop:scoop-api
scoop api show assertEquals --cone scoop.test --format json
scoop api --docs target/docs search parse
```

在代码中使用查到的 API 仍需声明依赖并导入相应名称。当前位置的类型、可见候选和精确重载使用 `scoop-lsp query` 核对。查询选项、输出格式和退出码见[阅读器说明](https://github.com/scoop-lang/scoop-api#readme)。
