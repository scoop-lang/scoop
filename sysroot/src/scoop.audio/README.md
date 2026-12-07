# scoop.audio

桌面默认设备的音频播放库，可预载短 WAV 音效，并把连续 PCM 流与多个音效共同混音。macOS 使用 Core Audio，Linux GNU 使用 PulseAudio／ALSA，Windows 使用 WASAPI。

## 主要 API

| 需求 | 入口 |
| --- | --- |
| 默认输出设备 | `AudioOutput.open` |
| 预载音效 | `loadWav`、独立的 `AudioPlayback` |
| 持续 PCM | `openStream`、`AudioStream.write`／`tryWrite` |
| 播放控制 | 暂停、恢复、停止、`drain`、`consumedFrames` |

## 依赖与入门

在应用的 `Cone.toml` 中声明直接使用的库：

```toml
[dependencies]
"scoop:scoop.audio" = "0.1.0"
```

以下片段使用公开 API：

```scoop
import scoop.audio.*

fun playAlert(output: AudioOutput, wav: Array<Byte>): AudioPlayback = output
    .loadWav(wav)
    .use { sound -> sound.play(volume = 0.15) }
```

## 使用约定

WAV 在控制线程预载，重复 play 创建独立播放游标。播放保留实际样本，临时 clip 可在开始后关闭；应用用 `AudioOutput.open().use` 包住完整播放时段。返回的 AudioPlayback 可单独暂停、恢复或停止。

PCM 使用 48 kHz float32 双声道交错格式，一帧两个 Float。write 有背压且可能短写，tryWrite 立即返回接受量；返回后可复用提交的块。设备临时缺帧只为该声部补静音。

consumedFrames 表示混音器已取走的帧，不等于设备已出声。drain 等待当前队列被消费，之后仍可继续使用流。控制线程关闭流会唤醒等待写入或 drain 的生产者。

## 示例与参考

- [音频规范](../../../docs/specs/SCOOP-AUDIO-SPEC.md)
- [双人坦克示例](examples/battle-city/Cone.toml)
- [音乐生产者](examples/battle-city/src/music.scoop)
