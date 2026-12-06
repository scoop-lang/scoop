# scoop.text.backend

共享 Unicode 基础库，使用固定 Unicode 18.0.0 数据实现 NFC、完整 root 大小写、默认非 Turkic casefold 和必要的字符属性查询。charset、IDNA 与需要这些规则的系统库通过普通 Cone 依赖复用算法。

## 主要能力

| 需求 | 提供内容 |
| --- | --- |
| 规范化 | NFC、组合顺序、组合排除与 Hangul |
| 大小写 | 完整 root 映射、上下文规则、默认 casefold |
| 属性 | 共享 Unicode 属性及 IDNA 所需数据 |
| 固定数据 | includeBytes 嵌入的版本化表与普通 Scoop 查询 |

## 依赖与使用

维护需要共享算法的库时，在 Cone.toml 中声明：

```toml
[dependencies]
"scoop:scoop.text.backend" = "0.1.0"
```

普通应用优先使用 [scoop.charset](../scoop.charset/README.md) 的文本入口和 [scoop.idna](../scoop.idna/README.md) 的域名入口。必要的跨 Cone 基础函数标为 DocHidden，不进入默认 API 导航或默认导入。

## 使用约定

算法使用普通 String、数组和静态数据，沿 Scoop 的普通内存与 GC 合同工作，没有文本 native 归档或需要应用关闭的后端状态。各目标使用同一 Unicode 数据，不从进程 locale 改选规则。

分段、编码转换和终端列宽的应用级接口属于 charset，域名 profile 属于 IDNA；共享基础不重复定义这些上层使用规则。

## 示例与参考

- [共享 Unicode 规范](../../../docs/specs/SCOOP-TEXT-BACKEND-SPEC.md)
- [数据说明](src/data/README.md)
- [固定 Unicode 输入与许可](../../vendor/text_backend/unicode/README.md)
