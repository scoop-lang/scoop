#include "include/gpu/ganesh/GrBackendSurface.h"
#include "include/gpu/ganesh/SkSurfaceGanesh.h"
#include "include/gpu/ganesh/gl/GrGLAssembleInterface.h"
#include "include/gpu/ganesh/gl/GrGLBackendSurface.h"
#include "include/gpu/ganesh/gl/GrGLDirectContext.h"
#include "native/shared/graphics.h"
#include <EGL/egl.h>
#include <GLES3/gl3.h>

struct SGGLState {
  EGLContext native = eglGetCurrentContext();
  sk_sp<GrDirectContext> context;

  bool active() const {
    return native != EGL_NO_CONTEXT && eglGetCurrentContext() == native &&
           context && !context->abandoned();
  }

  ~SGGLState() {
    if (!context)
      return;
    if (active()) {
      context->flushAndSubmit(GrSyncCpu::kYes);
      context->releaseResourcesAndAbandonContext();
    } else {
      context->abandonContext();
    }
  }
};

extern "C" bool scoop_graphics_gles_activate(SGObject *object) {
  return !object->gl || object->gl->active();
}

extern "C" SGContext *scoop_harmony_graphics_context() {
  try {
    auto state = std::make_shared<SGGLState>();
    if (state->native == EGL_NO_CONTEXT)
      return nullptr;
    auto interface =
        GrGLMakeAssembledGLESInterface(nullptr, [](void *, const char *name) {
          return eglGetProcAddress(name);
        });
    state->context = GrDirectContexts::MakeGL(std::move(interface));
    if (!state->context)
      return nullptr;
    auto result = std::make_unique<SGContext>();
    result->context = state->context;
    result->device = {3, eglGetCurrentDisplay(), state->native, nullptr};
    result->gl = std::move(state);
    return result.release();
  } catch (...) {
    return nullptr;
  }
}

extern "C" SGTarget *scoop_harmony_graphics_target(SGContext *context,
                                                   int32_t width,
                                                   int32_t height) {
  try {
    if (!context->gl->active())
      return nullptr;
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    GLint stencil = 0, samples = 0;
    glGetIntegerv(GL_STENCIL_BITS, &stencil);
    glGetIntegerv(GL_SAMPLES, &samples);
    context->context->resetContext();
    GrGLFramebufferInfo info = {0, GL_RGBA8};
    auto backend =
        GrBackendRenderTargets::MakeGL(width, height, samples, stencil, info);
    auto result = std::make_unique<SGTarget>();
    result->context = context->context;
    result->device = context->device;
    result->gl = context->gl;
    result->glSurface = eglGetCurrentSurface(EGL_DRAW);
    result->surface = SkSurfaces::WrapBackendRenderTarget(
        context->context.get(), backend, kBottomLeft_GrSurfaceOrigin,
        kRGBA_8888_SkColorType, SkColorSpace::MakeSRGB(), nullptr);
    return result->surface ? result.release() : nullptr;
  } catch (...) {
    return nullptr;
  }
}
