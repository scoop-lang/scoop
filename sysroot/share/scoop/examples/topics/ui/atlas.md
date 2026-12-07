## 运行

```sh
scoop run --release main.scoop
```

## 预期输出

```text
0 ms -> 0
80 ms -> 1
200 ms -> 1
240 ms -> 2
320 ms -> 0
```

三张自绘圆点组成一圈 320 毫秒的动画，中间帧停留 160 毫秒。图集关闭后，帧序列继续持有画面。两个实例可把各自的已播放时间传给同一序列。

在窗口里可以直接使用 `animatedImageView(clip, Size(16.0, 16.0))`。把构造序列的表达式换成 `FrameSequence.decodeGif(bytes)`，同一个视图就能展示 GIF 的逐帧时长和循环次数。
