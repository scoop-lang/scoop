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
  uv_async_t wake{};
  int handles = 1;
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
  if (--watch->handles)
    return;
  if (watch->removed) {
    watch->removed(watch->removedContext);
    watch->observe(watch->observerContext, 1);
  }
  delete watch;
}
void wake(Watch *watch) {
  // ArkUI may be waiting on libuv's backend fd. Submit pending poll/close work
  // without requiring a JavaScript timer to cause the next uv_run iteration.
  if (uv_async_send(&watch->wake))
    std::abort();
}
void retire(Watch *watch) {
  wake(watch);
  if (watch->handles == 2)
    uv_close(reinterpret_cast<uv_handle_t *>(&watch->poll), dispose);
  uv_close(reinterpret_cast<uv_handle_t *>(&watch->wake), dispose);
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
  auto *owner = static_cast<uv_loop_t *>(loop);
  int status = uv_async_init(owner, &watch->wake, [](uv_async_t *) {});
  if (status) {
    delete watch;
    return {nullptr, status};
  }
  watch->wake.data = watch;
  status = uv_poll_init(owner, &watch->poll, descriptor);
  if (status) {
    retire(watch);
    return {nullptr, status};
  }
  watch->handles = 2;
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
    retire(watch);
    return {nullptr, status};
  }
  watch->ready = ready;
  watch->readyContext = readyContext;
  watch->observe = observe;
  watch->observerContext = observerContext;
  wake(watch);
  return {watch, 0};
}
void scoop_window_io_hmos_remove(void *pointer, Notify removed, void *context) {
  auto *watch = static_cast<Watch *>(pointer);
  uv_poll_stop(&watch->poll);
  watch->removed = removed;
  watch->removedContext = context;
  retire(watch);
}
}
