#define MA_API static __attribute__((unused))
#define MA_ENABLE_ONLY_SPECIFIC_BACKENDS
#define MA_ENABLE_COREAUDIO
#define MA_NO_RUNTIME_LINKING
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_ENCODING
#define MA_NO_MP3
#define MA_NO_FLAC
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

#include <stdatomic.h>
#include <stdbool.h>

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

int32_t scoop_audio_mix(Output *out, float *samples, uint32_t frames) {
  // An idle graph or a final partial buffer is valid. The graph silences the
  // remaining frames, including the first device buffers before play().
  return ma_engine_read_pcm_frames(&out->engine, samples, frames, NULL);
}

static void render(ma_device *device, void *buffer, const void *input,
                   ma_uint32 frames) {
  (void)input;
  Output *out = device->pUserData;
  ma_result result = scoop_audio_mix(out, buffer, frames);
  if (result != MA_SUCCESS) {
    memset(buffer, 0, (size_t)frames * CHANNELS * sizeof(float));
    atomic_store(&out->status, result);
  }
}

static void notify(const ma_device_notification *event) {
  Output *out = event->pDevice->pUserData;
  if (event->type == ma_device_notification_type_stopped)
    atomic_store(&out->status, MA_DEVICE_NOT_STARTED);
  else if (event->type == ma_device_notification_type_started)
    atomic_store(&out->status, MA_SUCCESS);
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
  // Core Audio can also enter the stopped state during a failed device switch.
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

AudioResult scoop_audio_play(Output *out, Clip *clip, bool loop,
                             double volume) {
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
    ma_sound_set_looping(&play->sound, loop);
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
