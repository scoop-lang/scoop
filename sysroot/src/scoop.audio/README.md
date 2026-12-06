# scoop.audio

桌面默认设备播放库。短音效可以预载 WAV，持续音频可以分块提交 PCM。两者由 miniaudio 0.11.26 共同混音，macOS 使用 Core Audio，Linux GNU 使用 PulseAudio 或 ALSA，Windows 使用 WASAPI。[正式规范](../../../docs/specs/SCOOP-AUDIO-SPEC.md)

```toml
[dependencies]
"scoop:scoop.audio" = "0.1.0"
```

在控制线程用 `AudioOutput.open().use { output -> … }` 包住整局。用 `val shot = output.loadWav(bytes)` 预载一次，每次开火调用 `shot.play(volume = 0.15)`，两个事件就有两个独立的播放游标。保留返回的 `AudioPlayback` 可单独暂停、恢复或停止这一次播放。

## 从生产者提交 PCM

用 `output.openStream(capacityFrames = 4096)` 创建固定容量的流。生产者可在独立线程解码或合成，每块按左、右声道交错排列，格式为 48 kHz float32。一帧有两个 Float。以下函数可以在解码出一块后调用，返回时可复用这块内存。

```scoop
import scoop.audio.AudioStream

fun submitBlock(stream: AudioStream, samples: MutableArray<Float>, frames: Long) {
    var offset = 0L
    while (offset < frames) {
        offset += stream.write(samples, offset, frames - offset)
    }
}
```

缓冲满时 `write` 让生产者睡眠，恢复后可能只接收块的一部分。游戏线程需要立即返回时用 `tryWrite`，返回 0 就保留余下的块供下次提交。设备临时缺帧时只为这一声部补静音，下一块可继续播放。

想无缝重播或切歌，解码到末尾就把下一段接在队尾。将本曲末尾累计提交的帧数记作边界，`stream.consumedFrames` 到达它时，本曲已被混音器取完。想等本曲播完再做决定，可调用 `stream.drain()`，返回后继续使用同一个流。设备缓冲仍可能引入出声延迟。需要提前中止时在创建输出的线程上关闭流，阻塞的写入或 drain 会被唤醒并抛出 `IllegalStateException`。

## 双人坦克示例与测试

从仓库根目录使用配套工具链执行以下命令。

```sh
scoop run sysroot/src/scoop.audio --example battle-city --release
scoop test sysroot/src/scoop.audio --release
scoop test sysroot/src/scoop.audio --release --ignored --filter AudioDeviceTest
```

示例中的音乐生产者反复填充同一个 256 帧的数组，重复主题三遍，等待消费完成后短暂停顿，再切到另一段旋律。此时游戏线程独立触发双方开火及爆炸。末尾的消费计数为 122,880 帧。[游戏事件](examples/battle-city/src/main.scoop) · [PCM 生产者](examples/battle-city/src/music.scoop)

常规测试从生产混音器取确定数量的帧，逐样本验证声部叠加、背压解除、缓冲回绕和曲目边界。最后一条命令用系统默认输出设备验证阻塞写入与最终排空。安装含本库的工具链后可用 `scoop example audio/battle-city` 获取独立项目。
