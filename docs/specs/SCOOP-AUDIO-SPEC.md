# Scoop 音频播放库规范

`scoop.audio` 是显式依赖的普通系统库，使用 miniaudio 0.11.26。macOS 通过 Core Audio、Linux GNU 通过 PulseAudio（含 PipeWire 的 PulseAudio 兼容服务）或 ALSA、Windows 通过共享模式 WASAPI 打开默认输出。Linux 优先尝试 PulseAudio。没有可用设备时报告打开失败。命令行与窗口程序共用接口，所有声部按设备时钟混音。[平台后端调研](../audio/DESIGN.md)

## 1. 输出与短音效

`AudioOutput.open(): AudioOutput` 打开并启动默认播放设备。没有可用输出或启动失败时抛 `AudioException`。输出、短素材和短音效实例均由创建输出的线程操作，PCM 流也在该线程控制和关闭。跨线程调用这些操作抛 `IllegalStateException`。PCM 流的生产者可以在独立线程写入和等待。设备回调只访问原生样本和混音器。

`AudioOutput.loadWav(bytes: List<Byte>): AudioClip` 同步解码内存中的 RIFF/WAVE，至少支持 PCM16 单声道和立体声的 44.1 kHz 和 48 kHz 素材。库在返回前完成声道转换和重采样，设备混音使用 48 kHz 双声道 float32。返回后可释放或修改输入。无法解码、截断的 PCM 数据及零帧音频抛 `AudioException`。

`AudioClip.play(volume: Double = 1.0): AudioPlayback` 从第一帧播到末尾。每次调用获得独立游标，所有实例共享不可变样本。音量为 0～1 的有限线性增益，非法值抛 `IllegalArgumentException`。忽略返回值后声音继续播放。同时提交的音效各自保留尾音，按增益与其他活动声部相加。应用为叠加保留幅度余量。

`AudioPlayback.pause()` 冻结这一实例的游标，`resume()` 从暂停处继续，`stop()` 永久结束它。三个操作均可重复调用，对自然结束、已停止或输出已关闭的实例保持结束状态。旧句柄只控制原来的播放。已交给设备缓冲的样本可正常播完。系统暂停供样期间，各声部保留已消费位置。不可恢复的设备停止由下一次需要设备的操作报告。

## 2. 流式提交 PCM

`AudioOutput.openStream(capacityFrames: Int): AudioStream` 建立一个开始供样的有界环形缓冲。容量为正的**立体声帧数**。采样率固定为 48 kHz，每帧依次存放左、右两个 Float 样本，常规幅度范围为 −1～1。非正容量抛 `IllegalArgumentException`，原生格式无法表示容量或分配失败抛 `AudioException`。各流与短音效共同混音。

| AudioStream 入口 | 语义 |
| --- | --- |
| `tryWrite(samples: List<Float>, frameOffset: Long = 0L, frameCount: Long = samples.size / 2L - frameOffset): Long` | 立即复制当前能容纳的前缀，返回实际接受的帧数。缓冲满返回 0 |
| `write(samples: List<Float>, frameOffset: Long = 0L, frameCount: Long = samples.size / 2L - frameOffset): Long` | 对非空输入等待至少一帧空间，然后提交当前能容纳的前缀并返回正的帧数。调用者按返回数推进，继续提交余下部分 |
| `val consumedFrames: Long` | 从创建起已经取入混音器的实际 PCM 帧数。设备缓冲和扬声器输出还可能有延迟 |
| `pause()`、`resume()` | 暂停或恢复该流的 PCM 消费，保留队列和消费位置，可重复调用；其他声部继续混音 |
| `drain()` | 等待此前成功提交的 PCM 都已取入混音器，空队列立即返回，同一流可继续写 |
| `close()` | 丢弃未消费的帧，解除生产者的等待并释放流，可重复调用 |

两种写入都以完整立体声帧为单位。输入的 Float 数量必须为偶数，否则抛 `IllegalArgumentException`。越界的帧区间抛 `IndexOutOfBoundsException`。合法的零帧写入立即返回 0。返回后可复用输入块。单个流一次允许一个写入或 drain 操作，并发进入这些生产者操作抛 `IllegalStateException`。消费进度可以从游戏或解码线程查询。

设备每次只取已提交的数据。临时缺帧时该流补静音，其他声部继续播放，静音不计入 `consumedFrames`，后续写入自动出声。暂停流仍可写入空余容量，等待消费的操作在恢复或关闭后继续；已交给设备缓冲的样本正常播完。生产者在缓冲满时等待消费进展，设备回调始终可以独立运行。关闭流或所属输出会唤醒等待者，已关闭流上的控制、写入、等待和进度查询抛 `IllegalStateException`。设备失效使等待者或下一次操作抛 `AudioException`。

应用读到曲目末尾后可直接提交下一曲或从头生成下一段，队列中的两个片段会逐帧相接。记录截至曲末累计成功提交的帧数，即可在 `consumedFrames` 到达该位置时获知上一曲播完。应用也可在末块后调用 `drain()` 再决定播什么。素材解码、重播、切歌和曲目边界均由生产者决定。

## 3. 资源与验收

`AudioClip`、`AudioStream` 和 `AudioOutput` 均为 `Closeable`，三者的 `close()` 均幂等。关闭素材后不能再次播放，已开始或暂停的实例保有样本。输出持有其素材、实例和流，关闭时结束供样并协调生产者与设备回调后释放原生资源。已关闭输出上的加载、建流和已关闭素材上的新播放抛 `IllegalStateException`。`AudioException` 包含失败操作和可用的后端原因。初始化失败释放已取得的原生资源，设备失效后仍可关闭输出。自然结束的音效可在后续播放、控制或关闭时回收，游戏无需保留一次性音效句柄。

用同一混音入口逐样本核对双声道、环绕后的顺序、部分写入、欠载后恢复、消费位置、应用切歌及五路叠加。覆盖缓冲满时写者等待、消费后唤醒、末块 drain、关闭中断等待、流暂停时保留数据与其他声部继续，以及短音效播放控制。真实默认设备上的双人坦克示例由生产者线程分块合成背景音乐，游戏线程独立触发两次开火和两次爆炸。
