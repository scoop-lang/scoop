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

首次初始化创建格式 2 的 `config.json` 和空搜索目录。已有配置时检查格式，旧站点按下文重建。公开域名用于读取，`R2_ENDPOINT_URL` 和 `R2_BUCKET` 只交给发布工具。项目可把 `[registry].default` 设为公开 base，或在具体依赖上写明 `registry`。

## 发布与撤回

作者在 Cone 自己的清单中填写可选的元数据。例如下列字段可写在 `[cone]` 中。

```toml
description = "跨平台矢量绘图"
categories = ["graphics"]
keywords = ["绘图", "vector", "canvas"]
authors = [{ name = "Example Team", url = "https://example.org" }]
documentation = "https://example.org/draw"
license = "MIT"
```

详情默认读包内 README.md。可用 `readme` 指定其他文件，或用 `long-description` 单独提供 Markdown。作者只需维护发布清单与库文档。作者、许可证和项目链接可从 workspace 继承。[清单字段](../../docs/specs/SCOOP-PACKAGE-SPEC.md#21-cone-声明)

以下命令以 `org.example:draw:1.4.0` 为例。作者先在库的工作区检查发布内容，然后将同一批产物交给维护者。保留 `<group>/<name>/<version>.tar.zst` 和相邻的 `<version>/<triple>.tar.zst`。

```sh
scoop pm package -p org.example:draw --list
scoop pm package -p org.example:draw --check --target aarch64-apple-ios-sim
uv run tooling/registry/publish.py add target/package/org.example/draw/1.4.0.tar.zst
```

`add` 使用 `scoop-pm registry add` 检查归档，按以下顺序写入。

1. 共享源码归档和所有目标归档。
2. 从归档内已展开的独立清单生成的 `metadata/org.example/draw/1.4.0.json`。
3. 包的稀疏索引 `packages/org.example/draw.json`。
4. 合并到 `packages.json` 的单个包条目，保留其他包和网站的图标、颜色、分类及旧简介回退。

```sh
uv run tooling/registry/publish.py yank org.example:draw:1.4.0
uv run tooling/registry/publish.py unyank org.example:draw:1.4.0
```

撤回和恢复同步更新稀疏索引与搜索目录。旧 lock 可继续使用原归档。日常操作都会自动更新共享目录，无需另跑 `site`。

归档与版本详情使用仅创建写入。上传中断后使用同一批归档重跑，相同内容可复用，冲突内容必须查明原因。包索引按当前 ETag 写入，冲突时重新执行该操作。目录更新失败会返回错误，已提交的单包索引仍然有效。重跑相同 R2 命令可以补齐目录，已存在的相同发布不会覆盖当前撤回状态。不同包并发或同包在合并期间变化时，目录条件写入冲突会重新读取目录和当前包再合并，连续五次冲突后可重跑。[R2 对象条件写入](https://developers.cloudflare.com/r2/api/s3/api/#object-level-operations)

配置、单包索引、静态主页使用 `no-cache`，版本详情与归档使用 `public, max-age=31536000, immutable`。搜索目录使用 `public, max-age=3600, stale-if-error=86400`。自定义域名应透传这些 HTTP 头和 ETag，并允许条件 GET。PM 缓存过期后自动重验证，需要尽快看到新版本时用 `--refresh`。

## 旧站点迁移与故障恢复

下面的生产步骤只在部署时执行。先在测试桶或完整的本地副本上演练。

1. 备份当前 `packages.json`、页面和对象清单，确认现有 `config.json` 为格式 2。让发布任务统一使用本版 `scoop-pm` 和脚本，切换期间暂停仍会生成旧目录的任务。手工首页可在 head 内保留 `<meta name="scoop-registry-catalog" content="packages.json">`。
2. 将维护端指向待迁移桶，执行 `uv run tooling/registry/publish.py reindex`。它从真实的 `packages/<group>/<name>.json` 键确定成员，复用现有详情，只为缺详情的历史版本下载共享源码。补齐详情后条件替换目录并设置新的缓存头。不会重发版本、修改稀疏索引和归档或更换首页。若历史归档用了外部 URL，需先从对应源码包在本地生成详情并按相同路径放入桶。中途失败可重跑。
3. 核对目录的 `schema: 1`、`search: 1`、包数、版本数、原有展示字段和已撤回版本。检查公开域名是否仍缓存旧目录，必要时仅清理 `/packages.json` 的边缘缓存。用 GET 检查 Cache-Control、ETag 及带 If-None-Match 请求的 304。用全新 PM 缓存运行 `scoop pm search --registry <公开地址> --refresh --json`，抽查 `info` 的历史版本、带目标过滤的结果和网页展示，再用已有项目的 `resolve` 和 `fetch --locked` 验证稀疏索引。核对完成后恢复常规发布。
4. 故障时可先暂停更新，按当前稀疏索引重新生成目录。若必须回退到旧网页目录，先核对本次切换后的并发写入，再用当前 ETag 条件恢复备份和旧缓存头。此时新客户端将明确报告目录需要重建。保留已发布的归档和详情。

本地完整静态目录使用 `scoop pm registry reindex --root <registry-root>`。脚本 `python3 tooling/registry/registry_catalog.py <registry-root>` 调用同一命令。R2 的 `site` 命令附加维护工具生成的静态首页，保留已标记的自定义首页。网站按原来的 `path` 读取单包索引。[浏览页面与包发现](../../docs/package-manager/REGISTRY-V1.md#7-浏览页面与包发现)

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
