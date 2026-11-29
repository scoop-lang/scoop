#include "scoop_app.h"
#include <ace/xcomponent/native_interface_xcomponent.h>
#include <arkui/native_node_napi.h>
#include <cstdio>
#include <cstring>
#include <dlfcn.h>
#include <napi/native_api.h>
#include <native_window/external_window.h>
#include <string>
#include <uv.h>

namespace {
std::string published;
void publish(const uint8_t *text, int64_t length) {
  published.assign(reinterpret_cast<const char *>(text),
                   static_cast<size_t>(length));
}
struct HostApi {
  uv_loop_t *loop;
  napi_env environment;
  void (*publish)(const uint8_t *, int64_t);
};
struct Report {
  int64_t closed;
};
struct KeyInput {
  uint32_t code;
  int32_t pressed;
  uint32_t unicode;
  int32_t flags;
};
struct KeyboardInput {
  int32_t state;
  double x, y, width, height;
};
struct AppApi {
  int32_t (*invoke)(int32_t, void *, void *, void *, double, double, void *,
                    void *);
  void *context;
} app{};
OH_NativeXComponent *component;
OHNativeWindow *surface;
ArkUI_ContextHandle uiContext;
void *library;
bool attempted = false;
double density = 1;
void created(OH_NativeXComponent *, void *window) {
  if (surface)
    OH_NativeWindow_NativeObjectUnreference(surface);
  surface = static_cast<OHNativeWindow *>(window);
  if (surface)
    OH_NativeWindow_NativeObjectReference(surface);
}
void destroyed(OH_NativeXComponent *, void *) {
  if (surface)
    OH_NativeWindow_NativeObjectUnreference(surface);
  surface = nullptr;
}
OH_NativeXComponent_Callback callbacks = {created, created, destroyed, nullptr};
bool initialize(napi_env env) {
  if (app.invoke)
    return true;
  if (attempted)
    return false;
  attempted = true;
  HostApi host{nullptr, env, publish};
  if (napi_get_uv_event_loop(env, &host.loop) != napi_ok)
    return false;
  library = dlopen("libscoop_app.so", RTLD_NOW | RTLD_LOCAL);
  if (!library) {
    napi_throw_error(env, nullptr, dlerror());
    return false;
  }
  auto init = reinterpret_cast<decltype(&scoop_app_init)>(
      dlsym(library, "scoop_app_init"));
  ScoopAppError error{};
  if (!init || init(&host, &app, &error) != SCOOP_APP_INIT_OK) {
    napi_value message, exception;
    napi_create_string_utf8(
        env,
        error.bytes ? reinterpret_cast<const char *>(error.bytes)
                    : "Initialization failed",
        error.bytes ? static_cast<size_t>(error.length) : NAPI_AUTO_LENGTH,
        &message);
    napi_create_error(env, nullptr, message, &exception);
    napi_throw(env, exception);
    return false;
  }
  return true;
}
napi_value report(napi_env env, int operation, double value, double second = 0,
                  void *input = nullptr) {
  if (!initialize(env))
    return nullptr;
  Report state{};
  if (!app.invoke(operation, input ? input : component, uiContext, surface,
                  value, second, &state, app.context)) {
    napi_throw_error(env, nullptr, "Scoop window callback failed");
    return nullptr;
  }
  if (state.closed)
    destroyed(nullptr, nullptr);
  napi_value result;
  return napi_create_string_utf8(env, published.data(), published.size(),
                                 &result) == napi_ok
             ? result
             : nullptr;
}
napi_value start(napi_env env, napi_callback_info info) {
  size_t size = 2;
  napi_value args[2];
  if (napi_get_cb_info(env, info, &size, args, nullptr, nullptr) != napi_ok ||
      size != 2 ||
      OH_ArkUI_GetContextFromNapiValue(env, args[0], &uiContext) != 0 ||
      napi_get_value_double(env, args[1], &density) != napi_ok) {
    napi_throw_error(env, nullptr, "Invalid Harmony host context");
    return nullptr;
  }
  return report(env, 0, density);
}
napi_value action(napi_env env, napi_callback_info info) {
  size_t size = 3;
  napi_value args[3];
  int32_t operation = 1;
  double value = 0, second = 0;
  if (napi_get_cb_info(env, info, &size, args, nullptr, nullptr) != napi_ok ||
      size < 1 || napi_get_value_int32(env, args[0], &operation) != napi_ok)
    return nullptr;
  if (size > 1)
    napi_get_value_double(env, args[1], &value);
  if (size > 2)
    napi_get_value_double(env, args[2], &second);
  auto result = report(env, operation, value, second);
  if (operation == 7)
    destroyed(nullptr, nullptr);
  return result;
}
napi_value key(napi_env env, napi_callback_info info) {
  size_t size = 4;
  napi_value args[4];
  KeyInput input{};
  if (napi_get_cb_info(env, info, &size, args, nullptr, nullptr) != napi_ok ||
      size != 4 ||
      napi_get_value_uint32(env, args[0], &input.code) != napi_ok ||
      napi_get_value_int32(env, args[1], &input.pressed) != napi_ok ||
      napi_get_value_uint32(env, args[2], &input.unicode) != napi_ok ||
      napi_get_value_int32(env, args[3], &input.flags) != napi_ok) {
    napi_throw_error(env, nullptr, "Invalid key input");
    return nullptr;
  }
  return report(env, 20, 0, 0, &input);
}
napi_value keyboard(napi_env env, napi_callback_info info) {
  size_t size = 5;
  napi_value args[5];
  KeyboardInput input{};
  if (napi_get_cb_info(env, info, &size, args, nullptr, nullptr) != napi_ok ||
      size != 5 ||
      napi_get_value_int32(env, args[0], &input.state) != napi_ok ||
      napi_get_value_double(env, args[1], &input.x) != napi_ok ||
      napi_get_value_double(env, args[2], &input.y) != napi_ok ||
      napi_get_value_double(env, args[3], &input.width) != napi_ok ||
      napi_get_value_double(env, args[4], &input.height) != napi_ok) {
    napi_throw_error(env, nullptr, "Invalid keyboard input");
    return nullptr;
  }
  return report(env, 21, 0, 0, &input);
}
napi_value exports(napi_env env, napi_value object) {
  napi_value external;
  if (napi_get_named_property(env, object, OH_NATIVE_XCOMPONENT_OBJ,
                              &external) == napi_ok) {
    OH_NativeXComponent *value = nullptr;
    if (napi_unwrap(env, external, reinterpret_cast<void **>(&value)) ==
            napi_ok &&
        value) {
      component = value;
      OH_NativeXComponent_RegisterCallback(value, &callbacks);
    }
  }
  const napi_property_descriptor properties[] = {
      {"start", nullptr, start, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"action", nullptr, action, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"key", nullptr, key, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"keyboard", nullptr, keyboard, nullptr, nullptr, nullptr, napi_default,
       nullptr},
  };
  if (napi_define_properties(env, object, 4, properties) != napi_ok)
    return nullptr;
  return object;
}
napi_module module = {1, 0, nullptr, exports, "scoop_bridge", nullptr, {0}};
} // namespace
extern "C" __attribute__((constructor)) void RegisterScoopBridge() {
  napi_module_register(&module);
}
