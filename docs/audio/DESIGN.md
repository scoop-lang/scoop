# scoop.audio 播放库设计

2026-12-06。双人《坦克大战》同时需要一条持续的音乐流、两次开火和两次爆炸。程序决定何时重复旋律或换曲；设备按自己的时钟混合五个声部。桌面实现遵循[音频播放库规范](../specs/SCOOP-AUDIO-SPEC.md)。

## 1. 对局怎么用

关卡开始时在一个 `AudioOutput` 上预载开火和爆炸 WAV。每个开火事件调用一次 `shot.play(volume = 0.15)`，每个爆炸事件调用一次 `blast.play(volume = 0.20)`。同一素材的实例各自持有游标，句柄可以独立暂停、恢复或停止。

背景音乐使用 `output.openStream(capacityFrames = 4096)`。生产者在独立线程逐块解码或合成 48 kHz 的双声道 Float，按 `write` 返回的帧数推进源游标，写满时睡眠。程序可在曲末从头生成或接着写下一曲；为需要的停顿调用 `drain()`。短音效和音乐共享同一默认设备。[双人事件](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/examples/battle-city/src/main.scoop) · [分块生产者](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/examples/battle-city/src/music.scoop)

## 2. 数据与寿命

| 对象 | 职责 |
| --- | --- |
| `AudioOutput` | 在创建线程打开和关闭默认设备，持有其素材、实例和 PCM 流 |
| `AudioClip` / `AudioPlayback` | `loadWav` 同步解码短素材。每次 `play` 播一次，忽略句柄仍会自然播完。关闭素材后在播实例继续 |
| `AudioStream` | 接受有界的 PCM 块。非阻塞的 `tryWrite` 与阻塞的 `write` 都返回实际接收的帧数，曲目边界由生产者记录 |
| `AudioException` | 设备、原生资源或 WAV 解码失败 |

例如 4096 帧环形缓冲保存 32 KiB PCM，相当于约 85 毫秒音频。曲子可以持续数小时，生产者只需保留正在解码的块及其中尚未提交的部分。把生产者累计提交量与 `consumedFrames` 对照，可在已经预排下一曲时仍准确得知上一曲何时进入混音器。等待 `drain()` 后也可继续使用同一个流。

## 3. 混音与设备边界

miniaudio 的 `ma_pcm_rb` 是单生产者、单消费者的原生 PCM 数据源。其 `ma_data_source_node` 直接连到混音图的终点，按这次请求的帧数读取，欠载只给当前声部补静音。短音效使用独立的 `ma_audio_buffer_ref` 和 `ma_sound` 引用预解码样本。游戏线程可以停帧，两路播放仍由设备推进。[固定版源码](https://github.com/mackron/miniaudio/blob/0.11.26/miniaudio.h)

写端在缓冲满时等待设备消费进展。设备回调只接触原生数据，完成混音后通知等待中的生产者。关闭操作会唤醒等待者，等待原生访问退出并从混音图移除数据源后才释放 ring。设备消费计数不含欠载静音，实际扬声器出声还要经过硬件缓冲。[实现](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/native/audio.c) · [Scoop 原生调用边界](../specs/SCOOP-RUNTIME-SPEC.md)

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
| Ubuntu 26.04.1，x86_64 GNU | 17 个离线用例通过。默认 PulseAudio 路径连接 PipeWire 的 Dummy Output。为测试进程单独指定 ALC274 模拟声卡后，同一可执行文件通过 ALSA 播放。两条路径的设备测试和双人坦克示例均通过，每次消费 122,880 帧。ALSA 内核状态显示示例进程以 48 kHz 双声道驱动硬件。两条路径均不可用时，打开输出抛出 `AudioException`。 |
| Windows 11 x64 | MSVC/UCRT、LLVM-MinGW/UCRT 和 LLVM-MinGW/MSVCRT 各通过 17 个离线用例及 1 个设备用例。三个目标的双人坦克示例各消费 122,880 帧，默认 WASAPI 共享输出为 Dell AE515 声条。 |
| iOS 与鸿蒙链接 | iOS 17 最低目标的 arm64 真机、模拟器各完成原生代码与系统 framework 链接。鸿蒙使用仓库 API 26 sysroot，把同版混音器及 OHAudio 写回调交叉链接成 AArch64 共享库，动态依赖为 `libohaudio.so` 和 `libc.so`。移动端实际出声、系统中断及路由切换待设备验收。 |

离线用例以七个采样帧验证五路叠加。以 PCM16 数值表示，生产者依次提交音乐 `[100, 200, 300, 400, 500]` 及下一遍的前缀。第 2 帧双方同时开火，第 3 帧叠两次爆炸，第 4 帧只停第一声开火。两个声道的预期值均为 `[100, 200, 700, 1200, 800, 450, 200]`。随后两帧音乐缓冲为空，下一次写入的首帧为 300。[混音断言](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/tests/mixing.scoop)

PCM 测试覆盖缓冲绕回、短写、唤醒、排空、关闭中断以及提前排入下一曲。真实设备用例确认由设备驱动的消费可解除写入和末帧等待。双人坦克示例使用两个短 WAV 和一条音乐流，三遍主题加一段新旋律共消费 122,880 帧。[环形缓冲测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/tests/stream.scoop) · [设备测试](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/tests/device.scoop) · [运行命令](https://github.com/scoop-lang/scoop-base-cones/blob/main/src/scoop.audio/README.md)

本轮 Linux 实机覆盖 x86_64 GNU。Linux ARM64、移动端播放、桌面设备热切换及端到端出声延迟仍待实测。
