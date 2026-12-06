# scoop.audio 播放库设计

2026-12-06。macOS 实现遵循[音频播放库规范](../specs/SCOOP-AUDIO-SPEC.md)。首个消费者是一局双人《坦克大战》。一段背景音乐循环，两名玩家可以在同一游戏步开火，两次爆炸的尾音也能重叠。游戏预载三份素材，这一次重叠就需要五个独立的播放实例。这里的背景音乐随前台对局播放。

`scoop.audio` 是显式依赖的普通 Cone。无窗口程序和使用 `scoop.surface` 的游戏调用同一套接口。复用 miniaudio 解码、重采样和混音，macOS、iOS、Windows、Linux 复用它的设备后端，鸿蒙用系统 OHAudio 接出同一份混音结果。[miniaudio 0.11.26](https://github.com/mackron/miniaudio/releases/tag/0.11.26) · [OpenHarmony 的 OHAudio 播放指南](https://github.com/openharmony/docs/blob/master/zh-cn/application-dev/media/audio/using-ohaudio-for-playback.md)

## 1. 对局怎么用

应用用 `AudioOutput.open().use { output -> … }` 包住整场对局。关卡开始时创建一次 `RoundAudio`，每个实际发生的游戏事件调用一次对应方法。

```scoop
import scoop.audio.*

class RoundAudio(
    output: AudioOutput,
    musicWav: List<Byte>,
    shotWav: List<Byte>,
    blastWav: List<Byte>
) {
    private val shot = output.loadWav(shotWav)
    private val blast = output.loadWav(blastWav)
    val music = output.loadWav(musicWav).play(loop = true, volume = 0.20)

    fun fired() {
        shot.play(volume = 0.15)
    }

    fun exploded() {
        blast.play(volume = 0.20)
    }
}
```

同一步内 P1、P2 各调用一次 `fired()`，就有两个从头开始的开火声。随后各调用一次 `exploded()`，先前的声音继续，音乐也沿原来的位置前进。打开暂停菜单时可调用 `music.pause()`，返回时 `music.resume()`，关卡结束时 `music.stop()`。声音从游戏更新触发，窗口重绘同一画面时不会再次触发。

## 2. 首版公开接口

| 类型 | 入口 | 职责 |
| --- | --- | --- |
| `AudioOutput : Closeable` | `AudioOutput.open(): AudioOutput`、`loadWav(bytes: List<Byte>): AudioClip`、`close()` | 打开默认播放设备，拥有本输出加载的素材和发起的播放 |
| `AudioClip : Closeable` | `play(loop: Boolean = false, volume: Double = 1.0): AudioPlayback`、`close()` | 持有预解码素材。每次调用都产生新的播放游标，可忽略返回值让短音效自然结束 |
| `AudioPlayback` | `pause()`、`resume()`、`stop()` | 控制一次播放。暂停保留位置，恢复接着播放，停止或自然播完即结束 |
| `AudioException : Exception` | 加载或设备操作失败时抛出 | 携带失败操作及可用的后端原因 |

- **加载。** `loadWav` 同步读完输入，在返回前完成解码及所需声道、采样率转换。首批交付覆盖 RIFF/WAVE 的 PCM16 单声道和双声道，包含 44.1、48 kHz 素材。无法解码及空音频抛 `AudioException`。返回后调用方即可释放或修改输入缓冲。关卡音乐同样使用一段驻留内存的 WAV，例如 30 秒 48 kHz 双声道的 float32 混音素材约占 11 MiB。文件读取可直接用 `Path.readAllBytes()`。[库 API 字节输入约定](../specs/SCOOP-API-STYLE.md) · [平台文件读取](../../sysroot/src/scoop.platform/src/fs/file_contents.scoop)
- **播放。** 各实例共享只读 PCM，分别持有位置、循环标志和音量。循环把末尾接回第一个采样帧，循环点的波形由素材决定。`volume` 是本次播放的起始线性增益，接受 0～1 的有限值，其他值抛 `IllegalArgumentException`。示例五路的增益合计 0.90，给叠加留出了余量。`play` 返回时请求已交给混音器，听到声音还需经过设备缓冲。同一游戏步的调用可能跨越两个设备缓冲边界。
- **寿命。** 忽略 `AudioPlayback` 不会中断声音。已结束实例上的三个控制方法均可重复调用，旧句柄不能影响后来播放的同一素材。`AudioClip.close()` 释放素材持有的引用，已有播放持续到结束，再次 `play` 抛 `IllegalStateException`。`AudioOutput.close()` 停止所有实例、退休设备回调、释放剩余素材。两种 `close()` 均幂等，已关闭输出上的新加载也抛 `IllegalStateException`。
- **时钟与中断。** 音频设备驱动混音，UI 停帧时音乐仍可继续。系统暂时中断输出时保留实例位置，只在系统允许后恢复供样，显式暂停或停止的实例保持原状态。中断期间已接收的新播放从恢复后的混音开始，对局暂停期间应停止产生新的游戏事件。设备永久失效时，由下一次需要该输出的操作报告 `AudioException`，应用可选择静音继续或重开设备。

这三个播放类型覆盖关卡素材、可重叠的音效和可控制的音乐。长曲流式读取、压缩音乐格式、录音、空间定位和混音总线留给有相应需求的消费者。

## 3. 混音与设备边界

默认输出在 `open` 时打开并启动，首声开火只需启动一个预载实例。macOS 实现以 48 kHz 双声道 float32 为内部混音格式，由设备层适配实际输出。每个实例使用独立的 `ma_audio_buffer_ref` 和 `ma_sound`，引用相同素材时共享原生样本内存。关闭空间化，使用 miniaudio 自带的 WAV 解码、格式转换和混音。播放控制在创建输出的线程上串行执行，该线程可以独立于窗口。[固定版源码和编译选项](https://github.com/mackron/miniaudio/blob/0.11.26/miniaudio.h) · [上游手册](https://miniaud.io/docs/manual/)

同一无设备 `ma_engine` 供各平台使用。桌面和 iOS 的 `ma_device` 回调、鸿蒙的 OHAudio 写数据回调都按本次实际请求的帧数调用 `ma_engine_read_pcm_frames`。回调只访问原生混音状态和输出缓冲，加载文件、解码、创建或销毁播放实例都在控制侧完成。解码入口只在同步调用期间借用 Scoop 字节，设备线程不持有 managed 指针，也无需进入 Scoop 执行回调。[miniaudio 的手动供样](https://miniaud.io/docs/manual/) · [Scoop 原生调用边界](../specs/SCOOP-RUNTIME-SPEC.md)

一次性音效自然结束后，控制侧可在下一次播放、控制或关闭时回收已结束节点，最后一批随输出关闭收完。游戏无需每帧清理，也无需为每次开火新开一个系统音频流。关闭输出时先阻止新播放，在释放混音器和样本前等已进入的设备回调退出。

## 4. 各平台可复用的后端

调研以 2026-12-06 的发布版本和仓库已登记目标为准。[Scoop 发行目标](../../scripts/release.toml)

| 目标 | 首选与接入条件 | 其他成熟选择 |
| --- | --- | --- |
| macOS arm64 / x86_64 | miniaudio 的 Core Audio 输出 Audio Unit。使用 SDK framework 直接链接，已有窗口和命令行程序均可打开默认输出。 | 纯 Apple 实现可用 `AVAudioEngine` 和 `AVAudioPlayerNode` 调度 PCM。[miniaudio 构建说明](https://github.com/mackron/miniaudio/blob/0.11.26/miniaudio.h) · [Apple 播放节点](https://developer.apple.com/documentation/avfaudio/avaudioplayernode) |
| iOS arm64 真机 / 模拟器 | 同一 Core Audio 后端使用 Remote I/O，原生实现按 Objective-C 编译。宿主管理进程共享的 `AVAudioSession`，原生适配显式使用 `ma_ios_session_category_none` 并关闭 miniaudio 的自动激活和停用。前台游戏可选 `ambient`，遵从静音键并允许其他应用音频共存。 | AVAudioEngine 也能复用 Apple 播放节点。来电中断和路由变化需要真机验证。[Apple 会话类别](https://developer.apple.com/library/archive/documentation/Audio/Conceptual/AudioSessionProgrammingGuide/AudioSessionCategoriesandModes/AudioSessionCategoriesandModes.html) · [系统中断](https://developer.apple.com/documentation/AVFAudio/handling-audio-interruptions) |
| Windows x64，MSVC/UCRT 与两种 LLVM-MinGW CRT | miniaudio 的 WASAPI 共享模式。设备周期和驱动决定可达到的延迟，各 CRT 用各自目标工具链构建 C 归档。 | XAudio2 的 source voice 与 mastering voice 可做相同的游戏混音，属于 Windows 专用实现。[WASAPI 低延迟](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio) · [XAudio2 voices](https://learn.microsoft.com/en-us/windows/win32/xaudio2/xaudio2-voices) |
| Linux GNU x86_64 / arm64 | miniaudio 先尝试 PulseAudio，再尝试 ALSA。PipeWire 桌面可经 `libpulse` 连接 `pipewire-pulse`，这里使用的是 PulseAudio 兼容协议。两条真实输出路径都不可用时由 `open` 报错。 | 需要原生 PipeWire 客户端时，SDL3 稳定版已有相应驱动。[PipeWire 兼容服务](https://docs.pipewire.org/page_man_pipewire-pulse_1.html) · [SDL 稳定版驱动表](https://raw.githubusercontent.com/libsdl-org/SDL/release-3.4.22/src/audio/SDL_audio.c) |
| Linux musl x86_64 / arm64 | 独立于 GTK，可评估动态 musl 程序配套 musl 版 `libpulse` 或 `libasound`。仓库默认的静态 musl 程序需另验证可静态链接的 ALSA 依赖及目标机上的实际 PCM 输出，列为后续交付目标。 | 按目标区分静态和动态链接的验收结果。[仓库 musl 构建约定](../../scripts/README.md) |
| HarmonyOS arm64，API 26 | 使用 `libohaudio.so` 的游戏用途 renderer，通过 `OH_AudioStreamBuilder_SetRendererWriteDataCallback` 填充 PCM。申请 48 kHz 低延迟通路，设备仅支持普通通路时改用普通模式。按实际格式把回调字节数换算成帧数，需要整数 PCM 时在输出边界转换。 | 通过 `OH_AudioRenderer_GetFastStatus` 区分实际通路。SDL 开发主线也已接入 OHAudio。[华为 OHAudio 播放与低延迟](https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/using-ohaudio-for-playback) · [renderer 状态查询](https://developer.huawei.com/consumer/en/doc/harmonyos-references/capi-native-audiorenderer-h/) · [SDL 鸿蒙移植提交](https://github.com/libsdl-org/SDL/commit/a24429c192cfee5ae92697f12f219cad27635fb4) |

**依赖选择。** miniaudio 0.11.26 于 2026-10-31 发布，单份 C 源码就涵盖首版所需的加载、转换和混音。仓库采用其 MIT-0 许可，随目标归档保留上游许可文本，构建时只启用所需解码器和设备后端。鸿蒙可以用 `MA_NO_DEVICE_IO` 编译同一混音器，平台差异集中在 OHAudio 输出。[发行记录](https://github.com/mackron/miniaudio/releases/tag/0.11.26) · [双许可原文](https://github.com/mackron/miniaudio/blob/0.11.26/LICENSE)

**备选组合。** SDL 3.4.22 加 SDL_mixer 3.2.6 同样成熟，两者采用 zlib 许可。SDL_mixer 的 track 支持循环和单次播放控制，也能生成离线样本。SDL 3.4.22 发布标签中的音频驱动表尚无 OHAudio，官网鸿蒙说明对应已合入开发主线的移植。当前采用这组稳定版仍需处理鸿蒙输出，同时要交付两份原生库。[SDL 正式版](https://github.com/libsdl-org/SDL/releases/tag/release-3.4.22) · [SDL_mixer 正式版](https://github.com/libsdl-org/SDL_mixer/releases/tag/release-3.2.6) · [循环播放](https://wiki.libsdl.org/SDL3_mixer/MIX_PlayTrack) · [SDL 许可](https://www.libsdl.org/license.php) · [SDL_mixer 许可](https://github.com/libsdl-org/SDL_mixer/blob/release-3.2.6/LICENSE.txt)

## 5. 已验证的范围与实施验收

| 本次原生调研实验 | 结果 |
| --- | --- |
| macOS ARM64 离线混音 | 用 miniaudio 0.11.26 解码三段已知 PCM16 WAV，在两个声道逐样本核对五路相加。单独停止第一声开火时第二声继续，音乐跨循环边界及暂停／恢复后均接在预期样本上。 |
| macOS 默认 Core Audio 输出 | 使用相同供样入口打开真实默认输出，送出静音 PCM，约 0.4 秒内收到 41 次回调，共 19,680 帧。该数值只记录本机供样，按键到出声的延迟仍待测量。 |
| iOS 与鸿蒙链接 | iOS 17 最低目标的 arm64 真机、模拟器各完成原生代码与系统 framework 链接。鸿蒙使用仓库 API 26 sysroot，把同版混音器及 OHAudio 写回调交叉链接成 AArch64 共享库，动态依赖为 `libohaudio.so` 和 `libc.so`。移动端实际出声、系统中断及路由切换待设备验收。 |

离线用例可以用七个输出采样帧复现。以 PCM16 数值表示，音乐循环 `[200, 400, 600, 800, 1000]`，开火用 `[800, 1000, 400, 600]`，爆炸用 `[1200, 800, 800]`，三者增益分别取 1/2、1/4、1/8。从第 0 帧开始放音乐，第 2 帧同时开火，第 3 帧叠两次爆炸，第 4 帧只停第一声开火。两个声道的预期输出均为 `[100, 200, 700, 1200, 800, 450, 200]`。随后暂停音乐两帧得到静音，恢复后的第一个值是 300。

macOS 的 Cone 测试通过 `loadWav` 和 `play` 运行上述样本，另验证单声道重采样、立体声的左右声道、空闲静音、暂停与关闭期间的素材寿命及终态句柄。默认设备测试在主线程睡眠期间观察到一次性音效自然结束，然后在循环仍活动时关闭设备。另在单独的验证程序中令 Core Audio 的启动调用连续两次返回错误，公共 `open()` 两次均抛出 `AudioException`，解除故障后同一进程成功重新打开设备。[混音断言](../../sysroot/src/scoop.audio/tests/mixing.scoop) · [播放控制](../../sysroot/src/scoop.audio/tests/control.scoop) · [设备测试](../../sysroot/src/scoop.audio/tests/device.scoop)

双人坦克示例用三段原创 WAV 在 Apple Silicon 默认设备播放，0.64 秒的音乐持续循环。两声开火持续 220 毫秒，两次爆炸在开火后 55 毫秒加入，形成五路重叠。arm64 原生及 x86_64 的 Rosetta 进程均完成了这段对局。该结果验证设备回调与播放路径，实际扬声器输出和端到端延迟仍需外部采集。[运行命令和示例](../../sysroot/src/scoop.audio/README.md)

各发布目标用实际设备验证默认输出、音乐与音效叠加、设备中断及关闭。记录首声和热播放从调用到首个含该音效的缓冲所需的时间，端到端出声延迟另用有线回环或外部采集测量，同时记录输出路径和欠载。Windows、Linux 和移动设备目前只有上述上游依据或链接结果，尚无本次实机播放测量。
