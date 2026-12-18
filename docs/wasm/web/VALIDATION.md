# Wasm GC 与 C/C++ 互操作验收

[设计](DESIGN.md) · [计划](IMPLEMENTATION-PLAN.md) · [可行性实验](INVESTIGATION.md)

## B1　scoop.math

2026-12-18 在 Apple Silicon 上以本地构建的配套工具、目标系统库、Emscripten 7.0.5、Node 26.15.0、Chrome 159 和 wasm-tools 1.264.0 验证。基础库分支提交 `7b721cd`。使用临时 `SCOOP_HOME`，以 `scoop pm publish --registry local` 写入 std 0.1.0 与 math 0.1.4。离线消费使用 `[registry] default = "local"`，无源码覆盖。公共 registry 尚未发布。

- math 的 release 测试 40 项和 consumer 测试 2 项通过。源码包列有 `native/hypot.c`。完整测试程序有 50 个 C 导入。
- 独立应用用命令行参数个数计算 `hypot(3f, 4f)`。直接运行及复用相同 SLIB 的两种重链在 Node 和本机 Chrome 的 HTTP 子目录各运行两实例，均输出 `5.0` 并返回 5。应用 WAT 只导入 `scoop_math_hypot_float`。
- [混合构建用例](../../../tests/wasm/interop/fixture.toml)验证显式驱动、根检查与依赖生产、冷/热运行、跨翻译单元引用、未用构造、两个独立重链命令和去除 C 调用后的单模块输出。[原生用例](../../../tests/fixtures/driver/native-implementation/fixture.toml)共用源码。两端改变 C 正文及私有头后均仅重编生产者，根 SLIB 不变，链接结果和进程输出更新。
- 开发环境的复现命令见[工具说明](../../../scripts/README.md#wasm-gc-开发环境)。自动化浏览器跨引擎、公开发布与独立安装复验另行记录。
