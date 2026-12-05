# 共享 Unicode 基础

普通 Scoop Cone，使用固定 Unicode 18.0.0 数据实现 NFC、完整 root 大小写、默认非 Turkic casefold 和必要属性查询。供 charset 和 IDNA 通过普通依赖复用，必要跨 Cone 入口以 DocHidden 隐藏，不进入默认导入。

实现没有文本 native 依赖，String、数组和临时状态沿普通 GC 合同工作。大表使用 includeBytes 静态嵌入，普通应用只消费预编译 `.slib`。维护数据、原许可和生成方式见 [Unicode 固定输入](../../vendor/text_backend/unicode/README.md)。

行为与验证边界见[共享 Unicode 规范](../../../docs/specs/SCOOP-TEXT-BACKEND-SPEC.md)。
