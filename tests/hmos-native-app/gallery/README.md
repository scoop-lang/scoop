# Harmony Gallery HAP

构建并运行交付的 HMOS Gallery，不替换 Scoop 页面或宿主桥接。系统 `uitest dumpLayout` 定位真实语义节点，按其当前边界执行触摸。

先按[HAP 设备验证](../README.md#hap-设备验证)安装鸿蒙工程工具。

```sh
python3 tests/hmos-native-app/gallery/verify.py \
  --scoop "$PWD/target/release/scoop" --sysroot /path/to/installed-sysroot \
  --tools-root /path/to/command-line-tools --device 127.0.0.1:5555 \
  --project "$PWD/sysroot/libraries/ui/src/scoop.ui.component/examples/shadcn/hmos" \
  --work-dir ../scoop-validation/hmos-gallery
```

验证目录 / 详情导航、Button 计数、Input 的真实拼音候选提交、系统返回先隐藏键盘且保留页面、切换主题后的正文保持、明暗与 RTL、Liquid Glass 的颜色背景更新及前后台后模型保留。拼音键位沿用[输入 HAP](../input/README.md)记录的 API 26、1280×2832、3.5 px/vp、小艺中文 QWERTY 配置；首次协议由操作者处理。这里验证的是当前真实组件组合，完整输入事务和无障碍动作复用相邻阶段的定向用例。

退出时卸载本测试 Gallery 并删除设备布局；保留作者工程与可复用的依赖缓存。原始日志、布局和截图只保存在指定的仓库外目录。默认工程不申请读取用户剪贴板或振动权限。
