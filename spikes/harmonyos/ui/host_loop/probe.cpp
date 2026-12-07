#include <ace/xcomponent/native_interface_xcomponent.h>
#include <arkui/native_node_napi.h>
#include <errno.h>
#include <napi/native_api.h>
#include <native_drawing/drawing_text_typography.h>
#include <native_vsync/native_vsync.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <uv.h>

namespace {
// This probe keeps its state until process exit; it does not model a window
// owner.
struct Probe {
  pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
  bool started = false;
  bool asyncReady = false;
  int owner = 0;
  int vsyncThread = 0;
  int dispatchThread = 0;
  int pollThread = 0;
  int surfaceThread = 0;
  int destroyThread = 0;
  int frames = 0;
  int dispatches = 0;
  int polls = 0;
  int pollClosed = 0;
  int created = 0;
  int destroyed = 0;
  int touches = 0;
  int contextResult = -1;
  bool contextPresent = false;
  int accessibilityResult = -1;
  bool accessibilityPresent = false;
  int requestResult = -1;
  int setupResult = 0;
  int epoll = -1;
  int event = -1;
  uint64_t width = 0;
  uint64_t height = 0;
  OH_NativeVSync *vsync = nullptr;
  uv_async_t async;
  uv_poll_t poll;
  char fonts[2048] = {};
} probe;

int threadId() { return static_cast<int>(syscall(SYS_gettid)); }

void dispatched(uv_async_t *) {
  pthread_mutex_lock(&probe.lock);
  probe.dispatchThread = threadId();
  ++probe.dispatches;
  pthread_mutex_unlock(&probe.lock);
}

void frame(long long, void *) {
  pthread_mutex_lock(&probe.lock);
  probe.vsyncThread = threadId();
  ++probe.frames;
  pthread_mutex_unlock(&probe.lock);
  uv_async_send(&probe.async);
}

void pollClosed(uv_handle_t *) {
  bool epollClosed = close(probe.epoll) == 0;
  bool eventClosed = close(probe.event) == 0;
  probe.pollClosed = epollClosed && eventClosed;
  probe.epoll = -1;
  probe.event = -1;
}

void readable(uv_poll_t *handle, int status, int events) {
  struct epoll_event event;
  uint64_t value = 0;
  int count = status == 0 && (events & UV_READABLE)
                  ? epoll_wait(probe.epoll, &event, 1, 0)
                  : -1;
  bool readOne = count == 1 &&
                 read(probe.event, &value, sizeof(value)) == sizeof(value) &&
                 value == 1;
  pthread_mutex_lock(&probe.lock);
  probe.pollThread = threadId();
  if (readOne)
    ++probe.polls;
  else
    probe.setupResult = status ? status : -100;
  pthread_mutex_unlock(&probe.lock);
  uv_poll_stop(handle);
  uv_close(reinterpret_cast<uv_handle_t *>(handle), pollClosed);
}

void fontConfiguration() {
  OH_Drawing_FontConfigInfoErrorCode error;
  auto *config = OH_Drawing_GetSystemFontConfigInfo(&error);
  if (!config) {
    snprintf(probe.fonts, sizeof(probe.fonts), "font_error=%d", int(error));
    return;
  }
  size_t fallbacks = 0, languages = 0, aliases = 0, adjustments = 0;
  const char *sampleLanguage = "", *sampleFamily = "";
  for (size_t i = 0; i < config->fontGenericInfoSize; ++i) {
    aliases += config->fontGenericInfoSet[i].aliasInfoSize;
    adjustments += config->fontGenericInfoSet[i].adjustInfoSize;
  }
  for (size_t i = 0; i < config->fallbackGroupSize; ++i) {
    const auto &group = config->fallbackGroupSet[i];
    fallbacks += group.fallbackInfoSize;
    for (size_t j = 0; j < group.fallbackInfoSize; ++j) {
      const auto &entry = group.fallbackInfoSet[j];
      if (entry.language && entry.language[0]) {
        ++languages;
        sampleLanguage = entry.language;
        sampleFamily = entry.familyName ? entry.familyName : "";
      }
    }
  }
  snprintf(probe.fonts, sizeof(probe.fonts),
           "font_error=%d dirs=%zu generic=%zu aliases=%zu weights=%zu "
           "groups=%zu fallbacks=%zu languages=%zu\ndir=%s\nsample=%s:%s",
           int(error), config->fontDirSize, config->fontGenericInfoSize,
           aliases, adjustments, config->fallbackGroupSize, fallbacks,
           languages, config->fontDirSize ? config->fontDirSet[0] : "",
           sampleLanguage, sampleFamily);
  OH_Drawing_DestroySystemFontConfigInfo(config);
}

napi_value report(napi_env env, napi_callback_info) {
  char text[4096];
  pthread_mutex_lock(&probe.lock);
  snprintf(
      text, sizeof(text),
      "owner=%d vsync=%d dispatch=%d poll=%d surface=%d destroy=%d\n"
      "frames=%d dispatches=%d polls=%d poll_closed=%d created=%d destroyed=%d "
      "touches=%d\n"
      "setup=%d request=%d context=%d/%d accessibility=%d/%d size=%lux%lu\n%s",
      probe.owner, probe.vsyncThread, probe.dispatchThread, probe.pollThread,
      probe.surfaceThread, probe.destroyThread, probe.frames, probe.dispatches,
      probe.polls, probe.pollClosed, probe.created, probe.destroyed,
      probe.touches, probe.setupResult, probe.requestResult,
      probe.contextResult, int(probe.contextPresent), probe.accessibilityResult,
      int(probe.accessibilityPresent), static_cast<unsigned long>(probe.width),
      static_cast<unsigned long>(probe.height), probe.fonts);
  pthread_mutex_unlock(&probe.lock);
  napi_value result;
  return napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &result) ==
                 napi_ok
             ? result
             : nullptr;
}

napi_value requestFrame(napi_env env, napi_callback_info) {
  if (probe.vsync && probe.asyncReady)
    probe.requestResult =
        OH_NativeVSync_RequestFrame(probe.vsync, frame, nullptr);
  return report(env, nullptr);
}

napi_value start(napi_env env, napi_callback_info info) {
  if (probe.started)
    return requestFrame(env, nullptr);
  probe.started = true;
  probe.owner = threadId();
  size_t argc = 1;
  napi_value context;
  ArkUI_ContextHandle handle = nullptr;
  if (napi_get_cb_info(env, info, &argc, &context, nullptr, nullptr) ==
          napi_ok &&
      argc == 1)
    probe.contextResult =
        OH_ArkUI_GetContextFromNapiValue(env, context, &handle);
  probe.contextPresent = handle != nullptr;
  fontConfiguration();
  uv_loop_t *loop = nullptr;
  if (napi_get_uv_event_loop(env, &loop) != napi_ok || !loop) {
    probe.setupResult = -101;
    return report(env, nullptr);
  }
  probe.setupResult = uv_async_init(loop, &probe.async, dispatched);
  if (probe.setupResult != 0)
    return report(env, nullptr);
  probe.asyncReady = true;
  probe.vsync = OH_NativeVSync_Create("scoop-ui-research", 17);
  probe.epoll = epoll_create1(EPOLL_CLOEXEC);
  probe.event = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
  struct epoll_event event = {};
  event.events = EPOLLIN;
  event.data.fd = probe.event;
  if (probe.epoll < 0 || probe.event < 0 ||
      epoll_ctl(probe.epoll, EPOLL_CTL_ADD, probe.event, &event) != 0) {
    probe.setupResult = -errno;
    if (probe.epoll >= 0)
      close(probe.epoll);
    if (probe.event >= 0)
      close(probe.event);
    return report(env, nullptr);
  }
  probe.setupResult = uv_poll_init(loop, &probe.poll, probe.epoll);
  if (probe.setupResult != 0) {
    pollClosed(nullptr);
    return report(env, nullptr);
  }
  probe.setupResult = uv_poll_start(&probe.poll, UV_READABLE, readable);
  if (probe.setupResult != 0) {
    uv_close(reinterpret_cast<uv_handle_t *>(&probe.poll), pollClosed);
    return report(env, nullptr);
  }
  uint64_t one = 1;
  if (write(probe.event, &one, sizeof(one)) != sizeof(one))
    probe.setupResult = -errno;
  return requestFrame(env, nullptr);
}

void created(OH_NativeXComponent *component, void *window) {
  pthread_mutex_lock(&probe.lock);
  probe.surfaceThread = threadId();
  ++probe.created;
  OH_NativeXComponent_GetXComponentSize(component, window, &probe.width,
                                        &probe.height);
  ArkUI_AccessibilityProvider *provider = nullptr;
  probe.accessibilityResult =
      OH_NativeXComponent_GetNativeAccessibilityProvider(component, &provider);
  probe.accessibilityPresent = provider != nullptr;
  pthread_mutex_unlock(&probe.lock);
}

void changed(OH_NativeXComponent *component, void *window) {
  pthread_mutex_lock(&probe.lock);
  OH_NativeXComponent_GetXComponentSize(component, window, &probe.width,
                                        &probe.height);
  pthread_mutex_unlock(&probe.lock);
}

void destroyed(OH_NativeXComponent *, void *) {
  pthread_mutex_lock(&probe.lock);
  probe.destroyThread = threadId();
  ++probe.destroyed;
  pthread_mutex_unlock(&probe.lock);
}
void touched(OH_NativeXComponent *, void *) {
  pthread_mutex_lock(&probe.lock);
  ++probe.touches;
  pthread_mutex_unlock(&probe.lock);
}
} // namespace

napi_value UiProbeExports(napi_env env, napi_value object) {
  const napi_property_descriptor properties[] = {
      {"start", nullptr, start, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"report", nullptr, report, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"requestFrame", nullptr, requestFrame, nullptr, nullptr, nullptr,
       napi_default, nullptr},
  };
  if (napi_define_properties(env, object, 3, properties) != napi_ok)
    return nullptr;
  bool hasComponent = false;
  napi_has_named_property(env, object, OH_NATIVE_XCOMPONENT_OBJ, &hasComponent);
  if (hasComponent) {
    napi_value value;
    OH_NativeXComponent *component = nullptr;
    napi_get_named_property(env, object, OH_NATIVE_XCOMPONENT_OBJ, &value);
    if (napi_unwrap(env, value, reinterpret_cast<void **>(&component)) ==
            napi_ok &&
        component) {
      static OH_NativeXComponent_Callback callbacks = {created, changed,
                                                       destroyed, touched};
      OH_NativeXComponent_RegisterCallback(component, &callbacks);
    }
  }
  return object;
}
