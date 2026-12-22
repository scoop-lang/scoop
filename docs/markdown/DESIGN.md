# Markdown 文档库设计

`scoop.markdown` 是普通内置 Scoop Cone，提供无 UI 的文档、解析、源码映射、事务、结构编辑和生成。公开合同以 [Markdown 规范](../specs/SCOOP-MARKDOWN-SPEC.md)及库声明为准；[库说明](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/README.md)提供实际用法。

## 文档与坐标

文稿保存原始 UTF-8 字节，MarkdownPosition／MarkdownRange 表达源码位置，显示文字的位置由内容映射转换。持久化快照和行索引允许局部读取、差量编辑和旧版本继续使用；修改不会把整个文稿重新序列化。端点必须落在 Unicode scalar 边界。

MarkdownDocument 发布编辑或明确的 Reset。准备结果持有 before／after 快照、正反替换和结果选择，发布时检查对应的当前快照；失败不发布部分正文。观察者收到实际差量，关闭订阅不关闭文档。

## 解析与结构

CommonMark 0.31.2 是解析基础，Gfm 和 Editor profile 控制实际启用的扩展。树、源码区间、定义索引和诊断绑定不可变快照，节点身份只用于该次解析。完整解析和局部片段共用语法实现，深层容器采用明确的迭代过程。

MarkdownInlineContent／MarkdownTextContent 映射显示文字、结构原子和原文；替换、格式与跨块修改准备同一个源码事务。Markdown 片段移动、列表和表格命令保留未选内容及必要的结构。生成 DSL 和 HTML 导入／输出独立使用，不要求窗口或后台 worker。

## 扩展与资源

解析扩展按当前 profile 注册，识别行内、块或代码正文；原始范围和派生范围通过同一来源映射关联。模板处理器用于实际 include／资源展开，保持未展开原文、诊断及更新信息。解析和准备不访问 UI。

语法扩展的配置应不可变或自行同步，因为 UI 完整解析和局部结构命令可能在不同线程调用。文件读取及外部工具属于明确的处理器／renderer；文档层没有另一份编辑状态、原生资源或隐式保存。

## 验证与来源

普通行为使用所属 Cone 的 release 测试。覆盖文档差量、Unicode 边界、持久快照、CommonMark／GFM 样例、扩展、源码映射、生成、结构组合和 HTML 转换；无 UI 消费示例使用公开接口。

解析、实体表、HTML 转换和样例的资料来源及许可保存在 [licenses](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.markdown/licenses/README.md)。UI、应用和实际交互验证位于 [UI 设计](https://github.com/scoop-lang/scoop-ui/blob/main/docs/ui/markdown/DESIGN.md)。
