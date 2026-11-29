#include "scoop_app.h"
#include <cstdio>
#include <dlfcn.h>
#include <napi/native_api.h>
#include <uv.h>

namespace {
struct HostApi {
  uv_loop_t *loop;
};
struct Report {
  int64_t ready, removed, rejected, connected, tcp, timers, deadlines;
  int64_t started, cleaned, destroyed, closed, wakes, failures;
};
struct AppApi {
  int32_t (*invoke)(int32_t, void *, void *);
  void *context;
} app{};
bool attempted;
napi_value report(napi_env env, napi_callback_info info) {
  if (!app.invoke) {
    if (attempted)
      return nullptr;
    attempted = true;
    HostApi host{};
    napi_get_uv_event_loop(env, &host.loop);
    void *library = dlopen("libscoop_app.so", RTLD_NOW | RTLD_LOCAL);
    if (!library) {
      napi_throw_error(env, nullptr, dlerror());
      return nullptr;
    }
    auto init = reinterpret_cast<decltype(&scoop_app_init)>(
        dlsym(library, "scoop_app_init"));
    ScoopAppError error{};
    if (!init || init(&host, &app, &error) != SCOOP_APP_INIT_OK) {
      napi_throw_error(env, nullptr, "Cannot initialize Scoop asyncio");
      return nullptr;
    }
  }
  size_t count = 1;
  napi_value args[1];
  int32_t operation = 0;
  napi_get_cb_info(env, info, &count, args, nullptr, nullptr);
  if (count)
    napi_get_value_int32(env, args[0], &operation);
  Report state{};
  if (!app.invoke(operation, &state, app.context)) {
    napi_throw_error(env, nullptr, "Scoop asyncio callback failed");
    return nullptr;
  }
  char text[768];
  std::snprintf(
      text, sizeof(text),
      "ready=%lld removed=%lld rejected=%lld connected=%lld tcp=%lld "
      "timers=%lld "
      "deadlines=%lld started=%lld cleaned=%lld destroyed=%lld "
      "closed=%lld wakes=%lld failures=%lld",
      static_cast<long long>(state.ready),
      static_cast<long long>(state.removed),
      static_cast<long long>(state.rejected),
      static_cast<long long>(state.connected),
      static_cast<long long>(state.tcp), static_cast<long long>(state.timers),
      static_cast<long long>(state.deadlines),
      static_cast<long long>(state.started),
      static_cast<long long>(state.cleaned),
      static_cast<long long>(state.destroyed),
      static_cast<long long>(state.closed), static_cast<long long>(state.wakes),
      static_cast<long long>(state.failures));
  napi_value result;
  napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &result);
  return result;
}
napi_value exports(napi_env env, napi_value object) {
  const napi_property_descriptor property = {"report",     nullptr, report,
                                             nullptr,      nullptr, nullptr,
                                             napi_default, nullptr};
  napi_define_properties(env, object, 1, &property);
  return object;
}
napi_module module = {1, 0, nullptr, exports, "scoop_bridge", nullptr, {0}};
} // namespace
extern "C" __attribute__((constructor)) void RegisterScoopBridge() {
  napi_module_register(&module);
}
