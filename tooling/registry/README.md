# Scoop registry 的 R2 发布

正式公开地址是 `https://registry.scoop-lang.org/`。PM 从该地址读取 `config.json`、单包索引和归档。发布工具在维护者机器或库的发布 CI 中运行，写入绑定到该域名的 Cloudflare R2 bucket。[公共 bucket 与自定义域名](https://developers.cloudflare.com/r2/buckets/public-buckets/)

工具链仅提供 `scoop.core` 和 `scoop.test`。准备新 registry 时先从 scoop-base-cones 打包并发布 `scoop.std`，再发布 `scoop.platform` 和其余依赖库。检查 `packages/scoop/scoop.platform.json`，其中 std 的来源应为 `registry`。迁移现有站点时需重新生成仍将 std 或 platform 记为 `sysroot` 的包索引及对应源码包，首次切换应在新的 registry 根验证完整依赖图，避免覆盖已发布版本。

## 准备环境

使用支持 registry 格式 2 的 `scoop-pm`、Python 3.11 或以上版本和 `uv`。以下命令从本仓库根目录运行。`uv run` 按脚本声明加载 boto3。维护端需要桶的读取、列举和写入权限。将桶名和 R2 控制台显示的 S3 API endpoint 配置在发布环境中。boto3 使用已有的 AWS profile 或 CI 凭据环境变量，签名区域为 `auto`。[Cloudflare R2 的 boto3 配置](https://developers.cloudflare.com/r2/examples/aws/boto3/)

```sh
export R2_BUCKET="<实际桶名>"
export R2_ENDPOINT_URL="<该桶的 R2 S3 API endpoint>"
# scoop-pm 未加入 PATH 时设置 SCOOP_PM 为可执行文件的绝对路径。
uv run tooling/registry/publish.py init
curl --fail https://registry.scoop-lang.org/config.json
```

首次初始化只创建格式 2 的 `config.json`。已有配置时检查其格式。公开域名用于读取，`R2_ENDPOINT_URL` 和 `R2_BUCKET` 只交给发布工具。项目可把 `[registry].default` 设为公开 base，或在具体依赖上写明 `registry`。

## 发布与撤回

以下命令以 `org.example:draw:1.4.0` 为例。作者先用库自身的工作区和目标工具链检查发布内容，然后将同一份打包输出交给维护者。

```sh
scoop pm package -p org.example:draw --list
scoop pm package -p org.example:draw --check --target aarch64-apple-ios-sim
```

维护者在打包输出中保留 `<group>/<name>/<version>.tar.zst` 和相邻的 `<version>/<triple>.tar.zst`。将路径换成实际输出位置。

```sh
uv run tooling/registry/publish.py add target/package/org.example/draw/1.4.0.tar.zst
uv run tooling/registry/publish.py site
```

`add` 从桶中读取当前包索引，用 `scoop-pm registry add` 检查实际归档。先上传共享源码及所有目标归档，再更新 `packages/org.example/draw.json`。重复版本报错。某次上传或并发更新失败时，使用同一批本地归档重跑。若索引已经写入、响应途中断开，重试会报告版本已存在，可从公开索引核对归档摘要。工具复用字节相同的未引用对象，遇到不同字节会报告对象键。索引条件更新保留其他维护者已经发布的版本及撤回状态。[R2 对象条件写入](https://developers.cloudflare.com/r2/api/s3/api/#object-level-operations)

```sh
uv run tooling/registry/publish.py yank org.example:draw:1.4.0
uv run tooling/registry/publish.py unyank org.example:draw:1.4.0
uv run tooling/registry/publish.py site
```

撤回和恢复只改指定包的索引。旧 lock 继续使用原归档。

手动部署的首页可在 `<head>` 中声明 `<meta name="scoop-registry-catalog" content="packages.json">`。只要存在该标记或根目录已有 `packages.json`，`site` 就保留首页，按 `packages/<group>/<name>.json` 的实际对象键生成[包目录](../../docs/package-manager/REGISTRY-V1.md#7-浏览页面)。两者都没有时，`site` 生成静态 `index.html`。

初次部署时，先让所有发布任务使用新版脚本，再上传带标记的首页并运行 `site`。如已有带说明、分类与图标的 `packages.json`，可在上传首页前先放入桶的根目录。后续新增或移除包时再次运行 `site`。浏览器直接读取单包索引，已有包的版本变化无需重写目录。

本地调试时，运行 `python3 tooling/registry/registry_catalog.py <registry-root>` 可从完整的 Registry 目录生成 `packages.json`。

自定义域名应让配置、索引和页面遵循对象的 `no-cache` 策略，并允许不可变归档长期缓存。验收正式站点时，对第一批实际发布的版本执行 `scoop pm resolve --target <triple>` 和 `scoop pm fetch --locked --target <triple>`，从新缓存核对选中的源码和目标归档。[消费与锁定规则](../../docs/package-manager/DESIGN.md#21-按目标求解和获取静态库)

## 本地验收

下面的用例使用真实的打包和索引命令，在内存 S3 服务内检查首次发布、按目标归档、撤回、上传中断和并发写入。运行前将 `SCOOP_PM` 指向本分支构建的程序。

```sh
SCOOP_PM="$PWD/target/debug/scoop-pm" uv run --with 'boto3>=1.38,<2' --with 'moto[s3]>=5.1,<6' \
  python -m unittest discover -s tooling/registry
```

## 使用固定版本的库运行本地 fixture

先运行 `python3 scripts/checkout_libraries.py`，将 `sysroot/libraries/base` 和 `sysroot/libraries/ui` 各自克隆到临时目录，包含各自的 `vendor/`。在两个临时副本的根 `Cone.toml` 中，把现有 `[registry].default` 改为测试地址，例如 `http://127.0.0.1:8123/`。PM 打包时会把这个地址写入非系统依赖，传递依赖也会从同一站点获取。

下面在临时目录中运行，`base/` 和 `ui/` 是上述两个副本。每次测试新的一组固定版本时使用空的 `site/` 和 `packages/`。

```sh
scoop pm registry init --root site
scoop pm package base --workspace --target-dir packages --offline
scoop pm package ui --workspace --target-dir packages --offline
for archive in packages/package/scoop/*/*.tar.zst; do
  scoop pm registry add --root site "$archive" || exit 1
done
python3 -m http.server 8123 --bind 127.0.0.1 --directory site
```

在运行 fixture 的测试用户配置中设置同一 `[registry].default`，再按常规使用准备好的开发 sysroot。例如 `python3 tests/run_fixtures.py --filter companion-json` 会从本地站点解析、下载并运行依赖 `scoop.json` 的程序。配置文件位置见 [PM 用户配置](../../docs/specs/SCOOP-PACKAGE-SPEC.md#41-来源选择)。
