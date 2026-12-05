# Unicode 静态表

这些二进制文件由 `scripts/generate_text_data.py` 从固定 Unicode 18.0.0 UCD 生成，通过 includeBytes 嵌入普通 Scoop 库。

- `properties.bin`：前 8704 字节为 4352 个 little-endian uint16 页索引，每页 256 个 uint32 属性。bits 0～7 为 CCC，8～11 为 Alphabetic／Decimal_Number／Cased／Case_Ignorable，12～13 为 NFC_QC（Yes=0、No=1、Maybe=2），14 为规范分解映射存在位，15 为非恒等 full casefold 映射存在位，16～23 为 Bidi ordinal，24～31 为 Joining_Type ordinal。
- `*.records.bin`：按码点排序的 uint32 三元组 `(code, scalarOffset, count)`；`*.values.bin` 为对应的 uint32 标量池。无记录表示保持原标量。
- `composition.bin`：按两个输入标量排序的 uint32 三元组 `(starter, following, result)`，已经排除 Full_Composition_Exclusion。Hangul 由 Scoop 算法处理。

这些是库私有静态数据布局，不是独立编译产物或外部输入 reader 格式。原始输入与许可见 `sysroot/vendor/text_backend/unicode`，维护更新后重新生成并运行相关 Scoop 算法测试。
