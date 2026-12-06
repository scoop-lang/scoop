## 运行

将示例文件保存到同一项目后，在项目目录运行。

```sh
scoop run --release .
```

## 播放顺序

四音符音乐先循环一圈。双方在同一步各开一炮，55 毫秒后两次爆炸叠进开火声的尾音。音乐继续循环，随后单独暂停 180 毫秒，从暂停位置恢复，最后停止。终端输出一行。

```text
Battle City: two shots, two blasts, loop paused and resumed.
```

`sounds.scoop` 生成三份原创 PCM16 WAV。进入对局时一次性解码，每次开火调用同一 `AudioClip` 的 `play()`。两个调用各有自己的游标。游戏线程休眠期间，音频设备继续取样。
