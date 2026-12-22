# HMOS 图形 HAP 验证

使用正式 `scoop-hmos`、OHOS target 和预编译 graphics / text / svg / Lucide 资源，在普通 HAP 的应用环境验证 GPU 与系统字体。先按[准备说明](../../../scripts/README.md)构建目标资源和配套工具；验证脚本不隐式准备 sysroot。

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/graphics/verify.py \
  --scoop "$PWD/target/debug/scoop" --sysroot "$PWD/sysroot" \
  --tools-root /path/to/command-line-tools \
  --device 127.0.0.1:5555 \
  --work-dir ../scoop-validation/hmos-graphics
```

开发构建的 LLVM、`SCOOP_TOOLCHAIN_ID`、`SCOOP_SYSROOT` 等配置与普通 Scoop 构建相同。使用配套 `SCOOP_EXECUTABLE`、`SCOOP_HMOS_EXECUTABLE` 和 `SCOOP_HMOS_HOME`，使外部工具调用到指定的本机开发版本。此脚本安装未签名 HAP，适用于允许该安装方式的已连接模拟器。

脚本在临时工程内复制 graphics / text 的原测试源码，只去掉用于独立测试 executable 的 `@Test` 注册行；断言与测试主体保持不变，由 native-app 的 `appInit` 调用十二个共享用例。额外组合检查覆盖 raster 色块、Lucide SVG、中文 / emoji 排版与 UTF-8 边界、GLES 离屏像素和应用前后台恢复。全部图形断言完成后计数为 4，点击按钮后变为 5，回到前台仍为 5。这里只使用最小 ArkTS 计数器外壳，尚未验证 `UiHost` 或 UI 控件。

2026-11-29 在 macOS ARM64、LLVM 23.1.8、Native SDK 26.0.1.120 / API 26、ARM64 模拟器通过。shell 进程不能提供相同的图形初始化和系统动态库 namespace，因此其独立 GPU / text 测试的环境失败不代替 HAP 验证，详见[实施记录](https://github.com/scoop-lang/scoop-ui/blob/main/docs/harmonyos/UI-IMPLEMENTATION.md)。

日志写入显式工作目录。结束时卸载 `dev.scoop.hmosgraphics`，移除设备布局文件并清理临时生成工程；正式依赖、原始测试源码和缓存保持可用。
