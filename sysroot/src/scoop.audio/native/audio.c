#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#if defined(_WIN32) && !defined(_WIN32_WINNT)
#define _WIN32_WINNT 0x0602
#endif
#define MA_API static __attribute__((unused))
#define MA_ENABLE_ONLY_SPECIFIC_BACKENDS
#if defined(__APPLE__)
#define MA_ENABLE_COREAUDIO
#define MA_NO_RUNTIME_LINKING
#elif defined(__linux__)
#define MA_ENABLE_PULSEAUDIO
#define MA_ENABLE_ALSA
#elif defined(_WIN32)
#define MA_ENABLE_WASAPI
#endif
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_ENCODING
#define MA_NO_MP3
#define MA_NO_FLAC
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

#include <stdatomic.h>
#include <stdbool.h>
#if defined(__APPLE__)
#include <errno.h>
#include <os/os_sync_wait_on_address.h>
#elif defined(__linux__)
#include <errno.h>
#include <limits.h>
#include <linux/futex.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
#elif defined(_WIN32)
#include <windows.h>
#endif

enum { CHANNELS = 2, SAMPLE_RATE = 48000 };

typedef struct {
  void *pointer;
  int32_t status;
} AudioResult;

typedef struct {
  ma_engine engine;
  ma_device device;
  bool has_device;
  _Atomic int status;
  _Atomic uint32_t progress;
  _Atomic uint32_t waiters;
} Output;

typedef struct {
  float *samples;
  ma_uint64 frames;
  size_t references;
} Clip;

typedef struct {
  ma_audio_buffer_ref source;
  ma_sound sound;
  Clip *clip;
} Playback;

const char *scoop_audio_error(int32_t status) {
  return ma_result_description(status);
}

AudioResult scoop_audio_create(void) {
  Output *out = calloc(1, sizeof(*out));
  if (!out)
    return (AudioResult){NULL, MA_OUT_OF_MEMORY};
  atomic_init(&out->status, MA_SUCCESS);
  atomic_init(&out->progress, 0);
  atomic_init(&out->waiters, 0);
  ma_engine_config config = ma_engine_config_init();
  config.noDevice = MA_TRUE;
  config.channels = CHANNELS;
  config.sampleRate = SAMPLE_RATE;
  ma_result result = ma_engine_init(&config, &out->engine);
  if (result != MA_SUCCESS) {
    free(out);
    return (AudioResult){NULL, result};
  }
  return (AudioResult){out, MA_SUCCESS};
}

// One sequence for the device clock. Waiters recheck their own ring predicate.
static void wake_producers(Output *out) {
  if (atomic_load(&out->waiters) != 0) {
    atomic_fetch_add(&out->progress, 1);
#if defined(__APPLE__)
    os_sync_wake_by_address_all(&out->progress, sizeof(out->progress),
                                OS_SYNC_WAKE_BY_ADDRESS_NONE);
#elif defined(__linux__)
    syscall(SYS_futex, &out->progress, FUTEX_WAKE_PRIVATE, INT_MAX, NULL, NULL,
            0);
#elif defined(_WIN32)
    WakeByAddressAll(&out->progress);
#endif
  }
}

// A timeout lets a producer notice a stopped device even without a callback.
static ma_result wait_for_progress(Output *out, uint32_t observed) {
#if defined(__APPLE__)
  int result = os_sync_wait_on_address_with_timeout(
      &out->progress, observed, sizeof(out->progress),
      OS_SYNC_WAIT_ON_ADDRESS_NONE, OS_CLOCK_MACH_ABSOLUTE_TIME, 250000000);
  if (result < 0 && errno != EINTR && errno != ETIMEDOUT)
    return ma_result_from_errno(errno);
#elif defined(__linux__)
  const struct timespec timeout = {.tv_nsec = 250000000};
  long result = syscall(SYS_futex, &out->progress, FUTEX_WAIT_PRIVATE, observed,
                        &timeout, NULL, 0);
  if (result < 0 && errno != EAGAIN && errno != EINTR && errno != ETIMEDOUT)
    return ma_result_from_errno(errno);
#elif defined(_WIN32)
  if (!WaitOnAddress(&out->progress, &observed, sizeof(observed), 250)) {
    DWORD error = GetLastError();
    if (error != ERROR_TIMEOUT)
      return ma_result_from_GetLastError(error);
  }
#endif
  return MA_SUCCESS;
}

int32_t scoop_audio_mix(Output *out, float *samples, uint32_t frames) {
  // An idle graph or a final partial buffer is valid. The graph silences the
  // remaining frames, including the first device buffers before play().
  ma_result result =
      ma_engine_read_pcm_frames(&out->engine, samples, frames, NULL);
  if (result != MA_SUCCESS)
    atomic_store(&out->status, result);
  wake_producers(out);
  return result;
}

static void render(ma_device *device, void *buffer, const void *input,
                   ma_uint32 frames) {
  (void)input;
  Output *out = device->pUserData;
  ma_result result = scoop_audio_mix(out, buffer, frames);
  if (result != MA_SUCCESS)
    memset(buffer, 0, (size_t)frames * CHANNELS * sizeof(float));
}

static void notify(const ma_device_notification *event) {
  Output *out = event->pDevice->pUserData;
  if (event->type == ma_device_notification_type_stopped)
    atomic_store(&out->status, MA_DEVICE_NOT_STARTED);
  else if (event->type == ma_device_notification_type_started)
    atomic_store(&out->status, MA_SUCCESS);
  wake_producers(out);
}

int32_t scoop_audio_start(Output *out) {
  ma_device_config config = ma_device_config_init(ma_device_type_playback);
  config.playback.format = ma_format_f32;
  config.playback.channels = CHANNELS;
  config.sampleRate = SAMPLE_RATE;
  config.performanceProfile = ma_performance_profile_low_latency;
  config.dataCallback = render;
  config.notificationCallback = notify;
  config.pUserData = out;
  ma_result result = ma_device_init(NULL, &config, &out->device);
  if (result != MA_SUCCESS)
    return result;
  out->has_device = true;
  return ma_device_start(&out->device);
}

int32_t scoop_audio_status(Output *out) {
  // A failed device switch can also leave the backend stopped.
  if (out->has_device &&
      ma_device_get_state(&out->device) == ma_device_state_stopped)
    return MA_DEVICE_NOT_STARTED;
  return atomic_load(&out->status);
}

void scoop_audio_disconnect(Output *out) {
  if (out->has_device) {
    ma_device_uninit(&out->device);
    out->has_device = false;
  }
}

void scoop_audio_destroy(Output *out) {
  ma_engine_uninit(&out->engine);
  free(out);
}

// The WAV decoder accepts short reads at EOF. Check the RIFF bounds before
// letting it decode, so a truncated asset cannot become a shorter clip.
static bool complete_wave(const uint8_t *bytes, size_t size) {
  if (size < 12 || memcmp(bytes, "RIFF", 4) || memcmp(bytes + 8, "WAVE", 4))
    return false;
  size_t end = 8ull + ma_dr_wav_bytes_to_u32(bytes + 4);
  if (end < 12 || end > size)
    return false;
  uint16_t alignment = 0;
  for (size_t at = 12; at + 8 <= end;) {
    const uint8_t *chunk = bytes + at;
    size_t length = ma_dr_wav_bytes_to_u32(chunk + 4);
    at += 8;
    if (length > end - at)
      return false;
    if (!memcmp(chunk, "fmt ", 4) && length >= 16 &&
        ma_dr_wav_bytes_to_u16(bytes + at) == 1)
      alignment = ma_dr_wav_bytes_to_u16(bytes + at + 12);
    if (!memcmp(chunk, "data", 4))
      return length > 0 && (!alignment || length % alignment == 0);
    at += length + (length & 1);
  }
  return false;
}

AudioResult scoop_audio_load(const uint8_t *bytes, int64_t size) {
  if (size < 0 || !complete_wave(bytes, (size_t)size))
    return (AudioResult){NULL, MA_INVALID_FILE};
  Clip *clip = calloc(1, sizeof(*clip));
  if (!clip)
    return (AudioResult){NULL, MA_OUT_OF_MEMORY};
  ma_decoder_config config =
      ma_decoder_config_init(ma_format_f32, CHANNELS, SAMPLE_RATE);
  config.encodingFormat = ma_encoding_format_wav;
  void *pcm = NULL;
  ma_result result =
      ma_decode_memory(bytes, (size_t)size, &config, &clip->frames, &pcm);
  if (result != MA_SUCCESS || clip->frames == 0) {
    ma_free(pcm, NULL);
    free(clip);
    return (AudioResult){NULL, result == MA_SUCCESS ? MA_INVALID_FILE : result};
  }
  clip->samples = pcm;
  clip->references = 1;
  return (AudioResult){clip, MA_SUCCESS};
}

void scoop_audio_release_clip(Clip *clip) {
  if (--clip->references == 0) {
    ma_free(clip->samples, NULL);
    free(clip);
  }
}

AudioResult scoop_audio_play(Output *out, Clip *clip, double volume) {
  Playback *play = calloc(1, sizeof(*play));
  if (!play)
    return (AudioResult){NULL, MA_OUT_OF_MEMORY};
  ma_result result = ma_audio_buffer_ref_init(
      ma_format_f32, CHANNELS, clip->samples, clip->frames, &play->source);
  if (result != MA_SUCCESS)
    goto fail;
  play->source.sampleRate = SAMPLE_RATE;
  result = ma_sound_init_from_data_source(&out->engine, &play->source,
                                          MA_SOUND_FLAG_NO_SPATIALIZATION |
                                              MA_SOUND_FLAG_NO_PITCH,
                                          NULL, &play->sound);
  if (result == MA_SUCCESS) {
    ma_sound_set_volume(&play->sound, (float)volume);
    result = ma_sound_start(&play->sound);
    if (result == MA_SUCCESS) {
      play->clip = clip;
      ++clip->references;
      return (AudioResult){play, MA_SUCCESS};
    }
    ma_sound_uninit(&play->sound);
  }
  ma_audio_buffer_ref_uninit(&play->source);
fail:
  free(play);
  return (AudioResult){NULL, result};
}

bool scoop_audio_ended(Playback *play) { return ma_sound_at_end(&play->sound); }

void scoop_audio_set_paused(Playback *play, bool paused) {
  // Change only node state. ma_sound_start also rewinds a sound that just
  // reached EOF on the device thread, which is not the semantics of resume.
  ma_node_set_state(&play->sound,
                    paused ? ma_node_state_stopped : ma_node_state_started);
}

void scoop_audio_release_playback(Playback *play) {
  ma_sound_uninit(&play->sound);
  ma_audio_buffer_ref_uninit(&play->source);
  scoop_audio_release_clip(play->clip);
  free(play);
}

typedef struct {
  Output *output;
  ma_pcm_rb ring;
  ma_data_source_node node;
  int64_t submitted; // Serialized with control-side progress queries.
  _Atomic bool closing;
} PcmStream;

AudioResult scoop_audio_stream_open(Output *out, int32_t capacity) {
  // miniaudio computes the byte size in a uint32_t and uses one bit for wrap.
  if (capacity <= 0 ||
      (uint64_t)capacity * CHANNELS * sizeof(float) > INT32_MAX)
    return (AudioResult){NULL, MA_OUT_OF_RANGE};
  PcmStream *stream = calloc(1, sizeof(*stream));
  if (!stream)
    return (AudioResult){NULL, MA_OUT_OF_MEMORY};
  atomic_init(&stream->closing, false);
  stream->output = out;
  ma_result result = ma_pcm_rb_init(
      ma_format_f32, CHANNELS, (ma_uint32)capacity, NULL, NULL, &stream->ring);
  if (result == MA_SUCCESS) {
    // The ring's built-in data source pads underruns without declaring EOF.
    ma_pcm_rb_set_sample_rate(&stream->ring, SAMPLE_RATE);
    // A direct graph node reads exactly the frames requested by this mix.
    ma_data_source_node_config config =
        ma_data_source_node_config_init(&stream->ring);
    result = ma_data_source_node_init(ma_engine_get_node_graph(&out->engine),
                                      &config, NULL, &stream->node);
    if (result == MA_SUCCESS) {
      result = ma_node_attach_output_bus(
          &stream->node, 0, ma_engine_get_endpoint(&out->engine), 0);
      if (result == MA_SUCCESS)
        return (AudioResult){stream, MA_SUCCESS};
      ma_data_source_node_uninit(&stream->node, NULL);
    }
    ma_pcm_rb_uninit(&stream->ring);
  }
  free(stream);
  return (AudioResult){NULL, result};
}

int32_t scoop_audio_stream_write(PcmStream *stream, const float *samples,
                                 int64_t offset, uint32_t count) {
  int32_t status = scoop_audio_status(stream->output);
  if (status != MA_SUCCESS)
    return status;
  uint32_t room = ma_pcm_rb_available_write(&stream->ring);
  uint32_t limit = count < room ? count : room;
  if (INT64_MAX - stream->submitted < limit)
    return MA_OUT_OF_RANGE;
  uint32_t written = 0;
  while (written < limit) {
    uint32_t frames = limit - written;
    void *dst;
    ma_result result = ma_pcm_rb_acquire_write(&stream->ring, &frames, &dst);
    if (result != MA_SUCCESS)
      return result;
    memcpy(dst, samples + (offset + written) * CHANNELS,
           frames * CHANNELS * sizeof(float));
    result = ma_pcm_rb_commit_write(&stream->ring, frames);
    if (result != MA_SUCCESS)
      return result;
    stream->submitted += frames;
    written += frames;
  }
  return (int32_t)written;
}

int32_t scoop_audio_stream_writable(PcmStream *stream) {
  int32_t status = scoop_audio_status(stream->output);
  if (status != MA_SUCCESS)
    return status;
  return (int32_t)ma_pcm_rb_available_write(&stream->ring);
}

int64_t scoop_audio_stream_consumed(PcmStream *stream) {
  int32_t status = scoop_audio_status(stream->output);
  if (status != MA_SUCCESS)
    return status;
  return stream->submitted - ma_pcm_rb_available_read(&stream->ring);
}

int32_t scoop_audio_stream_wait(PcmStream *stream, bool drain) {
  Output *out = stream->output;
  int32_t status = MA_SUCCESS;
  atomic_fetch_add(&out->waiters, 1);
  for (;;) {
    // Snapshot before checking the predicate, so progress before parking is
    // visible.
    uint32_t observed = atomic_load(&out->progress);
    if (atomic_load(&stream->closing))
      break;
    status = scoop_audio_status(out);
    if (status != MA_SUCCESS ||
        (drain ? ma_pcm_rb_available_read(&stream->ring) == 0
               : ma_pcm_rb_available_write(&stream->ring) != 0))
      break;
    status = wait_for_progress(out, observed);
    if (status != MA_SUCCESS)
      break;
  }
  atomic_fetch_sub(&out->waiters, 1);
  return status;
}

void scoop_audio_stream_cancel(PcmStream *stream) {
  atomic_store(&stream->closing, true);
  wake_producers(stream->output);
}

void scoop_audio_stream_destroy(PcmStream *stream) {
  ma_data_source_node_uninit(&stream->node, NULL);
  ma_pcm_rb_uninit(&stream->ring);
  free(stream);
}
