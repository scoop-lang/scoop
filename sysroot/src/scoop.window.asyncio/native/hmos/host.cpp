#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <new>
#include <sys/syscall.h>
#include <unistd.h>
#include <uv.h>

namespace {
using Notify = int (*)(void *);
using Observe = int (*)(void *, int);
struct Watch {
  uv_poll_t poll{};
  Notify ready{}, removed{};
  Observe observe{};
  void *readyContext{}, *removedContext{}, *observerContext{};
};
struct Created {
  void *pointer;
  int32_t status;
};
void dispose(uv_handle_t *handle) {
  auto *watch = static_cast<Watch *>(handle->data);
  if (watch->removed) {
    watch->removed(watch->removedContext);
    watch->observe(watch->observerContext, 1);
  }
  delete watch;
}
} // namespace

extern "C" {
bool scoop_window_io_hmos_main_thread() {
  return syscall(SYS_gettid) == getpid();
}
Created scoop_window_io_hmos_watch(void *loop, int32_t descriptor, Notify ready,
                                   void *readyContext, Observe observe,
                                   void *observerContext) {
  auto *watch = new (std::nothrow) Watch;
  if (!watch)
    return {nullptr, UV_ENOMEM};
  int status =
      uv_poll_init(static_cast<uv_loop_t *>(loop), &watch->poll, descriptor);
  if (status) {
    delete watch;
    return {nullptr, status};
  }
  watch->poll.data = watch;
  status = uv_poll_start(
      &watch->poll, UV_READABLE, [](uv_poll_t *poll, int error, int events) {
        // The event-loop owner retains its epoll fd until our close callback.
        if (error) {
          std::fprintf(stderr, "Scoop Harmony asyncio watch: %s\n",
                       uv_strerror(error));
          std::abort();
        }
        auto *watch = static_cast<Watch *>(poll->data);
        if (events & UV_READABLE) {
          watch->ready(watch->readyContext);
          watch->observe(watch->observerContext, 0);
        }
      });
  if (status) {
    uv_close(reinterpret_cast<uv_handle_t *>(&watch->poll), dispose);
    return {nullptr, status};
  }
  watch->ready = ready;
  watch->readyContext = readyContext;
  watch->observe = observe;
  watch->observerContext = observerContext;
  return {watch, 0};
}
void scoop_window_io_hmos_remove(void *pointer, Notify removed, void *context) {
  auto *watch = static_cast<Watch *>(pointer);
  uv_poll_stop(&watch->poll);
  watch->removed = removed;
  watch->removedContext = context;
  uv_close(reinterpret_cast<uv_handle_t *>(&watch->poll), dispose);
}
}
