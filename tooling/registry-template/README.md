# Scoop 静态 registry 参考仓库

将本目录的内容复制到独立仓库，保留 `.github/workflows/`。初始 `public/config.json` 使用格式 2。作者和 CI 使用支持格式 2 的 Scoop 工具链。

## 发布版本

在源码仓库运行下列命令，以应用实际使用的 triple 检查该版本。

```sh
scoop pm package -p org.example:draw --list
scoop pm package -p org.example:draw --check --target aarch64-apple-ios-sim
```

在 registry 仓库导入共享源码归档。命令从相邻的版本目录导入该版本声明的所有目标归档，完成后提交 `public/` 的变更并发起 PR。

```sh
scoop pm registry add --root public ../draw/target/package/org.example/draw/1.4.0.tar.zst
scoop pm registry check --root public --against ../accepted-registry/public
```

在新站点上可先用 `scoop pm registry init --root ../empty-registry` 创建空基线。撤回和恢复分别使用 `registry yank` 和 `registry unyank`，参数为 `--root public group:name:version`。旧锁文件仍可取得原版本的归档。

## 预览与部署

```sh
python3 site.py public _site
python3 -m http.server --bind 127.0.0.1 --directory _site 8080
```

`site.py` 输出到一个新目录。预览地址为 `http://127.0.0.1:8080/`。首页列出版本、支持目标、撤回状态和本站的依赖声明。相同的静态目录也可以交给 Web 服务器。

GitHub Pages 参考工作流从 PR 的基线比较索引与归档，在 Linux x64 上构建此次新增且支持该目标的 Cone。需要检查其他目标时，在具备相应工具链与 SDK 的 runner 上使用 `registry check --build-target <triple>`。互有依赖的新版本依次发布，检查时正式来源已能供应依赖。

正式启用时由仓库维护者设置稳定的 registry base、Pages 的 GitHub Actions 发布源，以及仓库变量 `SCOOP_TOOLCHAIN`（支持格式 2 的具体发行版本）。将 `check` 设为主分支合并前的必需检查，以该仓库的维护者名单处理包接纳和命名争议。合入 main 后，部署作业串行读取最新 main，上传已提交的归档。部署失败可在 main 重跑工作流。已发布的版本和归档继续保留。
