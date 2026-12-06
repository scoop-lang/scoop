# scoop.audio

macOS 的默认设备音频播放库，支持 Apple Silicon 和 x86_64。关卡可以预载 WAV，每个事件单独发起一次播放。miniaudio 0.11.26 使用 Core Audio 供样，与窗口和游戏刷新率无关。[正式规范](../../../docs/specs/SCOOP-AUDIO-SPEC.md)

```toml
[dependencies]
"scoop:scoop.audio" = "0.1.0"
```

```scoop
import scoop.audio.*

class RoundSounds(output: AudioOutput, musicWav: List<Byte>, shotWav: List<Byte>, blastWav: List<Byte>) {
    private val shot = output.loadWav(shotWav)
    private val blast = output.loadWav(blastWav)
    val music = output.loadWav(musicWav).play(loop = true, volume = 0.20)

    fun fired() { shot.play(volume = 0.15) }
    fun exploded() { blast.play(volume = 0.20) }
}
```

用 `AudioOutput.open().use { output -> … }` 包住整局，每次开火或爆炸都调用一次对应的方法。忽略短音效的返回值即可让它自然播完，音乐句柄可独立 `pause()`、`resume()` 和 `stop()`。关闭素材会释放它对样本的引用，已经开始的实例可继续使用样本。关闭输出结束全部播放。所有公开操作都在创建输出的线程上执行。

## 双人坦克示例与测试

从仓库根目录使用配套工具链执行以下命令。示例自带三种原创合成音色，在默认设备上循环音乐、重叠两声开火和两声爆炸，再暂停、恢复音乐并结束对局。[游戏事件](examples/battle-city/src/main.scoop) · [音色与 WAV 生成](examples/battle-city/src/sounds.scoop)

```sh
scoop run sysroot/src/scoop.audio --example battle-city --release
scoop test sysroot/src/scoop.audio --release
scoop test sysroot/src/scoop.audio --release --ignored --filter CoreAudioTest
```

常规测试直接从生产混音器读取已知帧，两个声道分别核对。最后一条命令需要可用的默认设备，验证主线程休眠时真实回调仍能播放到样本末尾，并在循环尚未结束时关闭输出。安装含本库的工具链后可运行 `scoop example audio/battle-city` 获取完整独立项目。
