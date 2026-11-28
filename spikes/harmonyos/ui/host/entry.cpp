#include "scoop_app.h"
#include <EGL/egl.h>
#include <GLES3/gl3.h>
#include <ace/xcomponent/native_interface_xcomponent.h>
#include <cstdint>
#include <dlfcn.h>
#include <hilog/log.h>
#include <napi/native_api.h>

namespace {
constexpr unsigned domain = 0x0001;
constexpr const char *tag = "ScoopProbe";

struct AppApi {
  int32_t (*frame)(int32_t, int32_t, double, void *);
  void *frameContext;
  int32_t (*touch)(int32_t, double, double, void *);
  void *touchContext;
  void (*detach)(void *);
  void *detachContext;
  int64_t (*moved)(void *);
  void *movedContext;
  int32_t textPixels;
  int32_t textLines;
};

struct Host {
  AppApi api{};
  void *module = nullptr;
  EGLDisplay display = EGL_NO_DISPLAY;
  EGLContext context = EGL_NO_CONTEXT;
  EGLSurface surface = EGL_NO_SURFACE;
  uint64_t width = 0, height = 0;
  double scale = 3.0;
  int frames = 0;
  bool active = true;

  bool initialize() {
    if (api.frame)
      return true;
    module = dlopen("libscoop_probe.so", RTLD_NOW | RTLD_LOCAL);
    if (!module) {
      OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag, "dlopen failed: %{public}s",
                   dlerror());
      return false;
    }
    auto initialize = reinterpret_cast<decltype(&scoop_app_init)>(
        dlsym(module, "scoop_app_init"));
    if (!initialize) {
      OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag,
                   "scoop_app_init is missing");
      return false;
    }
    ScoopAppError error{};
    int32_t status = initialize(this, &api, &error);
    if (status != SCOOP_APP_INIT_OK) {
      OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag,
                   "init status=%{public}d error=%{public}.*s", status,
                   static_cast<int>(error.length), error.bytes);
      return false;
    }
    OH_LOG_Print(
        LOG_APP, LOG_INFO, domain, tag,
        "scoop-native-app-init-ok raster=passed utf8=passed charset=passed "
        "textPixels=%{public}d textLines=%{public}d",
        api.textPixels, api.textLines);
    return true;
  }

  void draw() {
    if (!active || !api.frame || surface == EGL_NO_SURFACE || width == 0 ||
        height == 0)
      return;
    if (!eglMakeCurrent(display, surface, surface, context)) {
      OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag,
                   "make-current failed: %{public}x", eglGetError());
      return;
    }
    glViewport(0, 0, static_cast<GLsizei>(width), static_cast<GLsizei>(height));
    int count =
        api.frame(static_cast<int32_t>(width), static_cast<int32_t>(height),
                  scale, api.frameContext);
    if (!eglSwapBuffers(display, surface)) {
      OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag, "swap failed: %{public}x",
                   eglGetError());
      return;
    }
    ++frames;
    OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag,
                 "scoop-frame-ok frame=%{public}d count=%{public}d "
                 "size=%{public}llu,%{public}llu scale=%{public}.2f",
                 frames, count, static_cast<unsigned long long>(width),
                 static_cast<unsigned long long>(height), scale);
  }

  void detach() {
    if (surface != EGL_NO_SURFACE &&
        eglMakeCurrent(display, surface, surface, context) && api.detach)
      api.detach(api.detachContext);
    if (display != EGL_NO_DISPLAY) {
      eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
      if (surface != EGL_NO_SURFACE)
        eglDestroySurface(display, surface);
      if (context != EGL_NO_CONTEXT)
        eglDestroyContext(display, context);
      eglTerminate(display);
    }
    surface = EGL_NO_SURFACE;
    context = EGL_NO_CONTEXT;
    display = EGL_NO_DISPLAY;
    OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag, "scoop-surface-detached");
  }
} host;

void created(OH_NativeXComponent *component, void *window) {
  if (!host.initialize())
    return;
  host.display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
  EGLint major = 0, minor = 0;
  if (!eglInitialize(host.display, &major, &minor) ||
      !eglBindAPI(EGL_OPENGL_ES_API)) {
    OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag,
                 "eglInitialize failed: %{public}x", eglGetError());
    host.detach();
    return;
  }
  EGLint attributes[] = {EGL_SURFACE_TYPE,
                         EGL_WINDOW_BIT,
                         EGL_RENDERABLE_TYPE,
                         EGL_OPENGL_ES3_BIT,
                         EGL_RED_SIZE,
                         8,
                         EGL_GREEN_SIZE,
                         8,
                         EGL_BLUE_SIZE,
                         8,
                         EGL_ALPHA_SIZE,
                         8,
                         EGL_STENCIL_SIZE,
                         8,
                         EGL_NONE};
  EGLConfig config = nullptr;
  EGLint count = 0;
  if (!eglChooseConfig(host.display, attributes, &config, 1, &count) ||
      count == 0) {
    OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag, "eglChooseConfig failed");
    host.detach();
    return;
  }
  EGLint contextAttributes[] = {EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE};
  host.context =
      eglCreateContext(host.display, config, EGL_NO_CONTEXT, contextAttributes);
  host.surface = eglCreateWindowSurface(
      host.display, config, reinterpret_cast<EGLNativeWindowType>(window),
      nullptr);
  if (host.context == EGL_NO_CONTEXT || host.surface == EGL_NO_SURFACE) {
    OH_LOG_Print(LOG_APP, LOG_ERROR, domain, tag,
                 "EGL surface/context failed: %{public}x", eglGetError());
    host.detach();
    return;
  }
  OH_NativeXComponent_GetXComponentSize(component, window, &host.width,
                                        &host.height);
  host.draw();
}

void changed(OH_NativeXComponent *component, void *window) {
  OH_NativeXComponent_GetXComponentSize(component, window, &host.width,
                                        &host.height);
  host.draw();
}

void destroyed(OH_NativeXComponent *, void *) { host.detach(); }

void touched(OH_NativeXComponent *component, void *window) {
  OH_NativeXComponent_TouchEvent event{};
  if (!host.api.touch ||
      OH_NativeXComponent_GetTouchEvent(component, window, &event) != 0)
    return;
  int action;
  switch (event.type) {
  case OH_NATIVEXCOMPONENT_DOWN:
    action = 0;
    break;
  case OH_NATIVEXCOMPONENT_UP:
    action = 1;
    break;
  case OH_NATIVEXCOMPONENT_MOVE:
    action = 2;
    break;
  case OH_NATIVEXCOMPONENT_CANCEL:
    action = 3;
    break;
  default:
    return;
  }
  int count = host.api.touch(action, event.x / host.scale, event.y / host.scale,
                             host.api.touchContext);
  OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag,
               "scoop-touch action=%{public}d x=%{public}.2f y=%{public}.2f "
               "count=%{public}d moved=%{public}lld",
               action, event.x / host.scale, event.y / host.scale, count,
               static_cast<long long>(host.api.moved(host.api.movedContext)));
  host.draw();
}

napi_value setScale(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value value;
  double scale;
  if (napi_get_cb_info(env, info, &argc, &value, nullptr, nullptr) == napi_ok &&
      argc == 1 && napi_get_value_double(env, value, &scale) == napi_ok &&
      scale > 0.0) {
    host.scale = scale;
    host.draw();
  }
  return nullptr;
}

napi_value resume(napi_env, napi_callback_info) {
  host.active = true;
  host.draw();
  OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag, "scoop-foreground");
  return nullptr;
}

napi_value pause(napi_env, napi_callback_info) {
  host.active = false;
  if (host.context != EGL_NO_CONTEXT && eglGetCurrentContext() == host.context)
    glFinish();
  OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag,
               "scoop-background frames=%{public}d", host.frames);
  return nullptr;
}

napi_value exports(napi_env env, napi_value exports) {
  napi_property_descriptor methods[] = {
      {"setScale", nullptr, setScale, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"resume", nullptr, resume, nullptr, nullptr, nullptr, napi_default,
       nullptr},
      {"pause", nullptr, pause, nullptr, nullptr, nullptr, napi_default,
       nullptr}};
  napi_define_properties(env, exports, 3, methods);
  bool hasComponent = false;
  napi_has_named_property(env, exports, OH_NATIVE_XCOMPONENT_OBJ,
                          &hasComponent);
  if (hasComponent) {
    napi_value value;
    OH_NativeXComponent *component = nullptr;
    napi_get_named_property(env, exports, OH_NATIVE_XCOMPONENT_OBJ, &value);
    if (napi_unwrap(env, value, reinterpret_cast<void **>(&component)) ==
            napi_ok &&
        component) {
      static OH_NativeXComponent_Callback callbacks = {created, changed,
                                                       destroyed, touched};
      OH_NativeXComponent_RegisterCallback(component, &callbacks);
      OH_LOG_Print(LOG_APP, LOG_INFO, domain, tag, "xcomponent-registered");
    }
  }
  return exports;
}

napi_module module = {1, 0, nullptr, exports, "entry", nullptr, {0}};
} // namespace

extern "C" __attribute__((constructor)) void registerModule() {
  napi_module_register(&module);
}
