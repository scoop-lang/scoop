#include <atomic>
#include <cstdlib>
#include <dlfcn.h>
#include <info/fatal_message.h>
#include <native_vsync/native_vsync.h>

// Interpose this test application's requests while still using the real
// service.
namespace {
std::atomic<int64_t> requests{0}, callbacks{0};
OH_NativeVSync_FrameCallback callback;
void *context;
void delivered(long long time, void *) {
  callbacks.fetch_add(1);
  callback(time, context);
}
} // namespace
extern "C" int OH_NativeVSync_RequestFrame(OH_NativeVSync *vsync,
                                           OH_NativeVSync_FrameCallback handler,
                                           void *data) {
  static void *library = dlopen("libnative_vsync.so", RTLD_NOW | RTLD_LOCAL);
  static auto real = reinterpret_cast<decltype(&OH_NativeVSync_RequestFrame)>(
      library ? dlsym(library, "OH_NativeVSync_RequestFrame") : nullptr);
  if (!real)
    return -1;
  callback = handler;
  context = data;
  requests.fetch_add(1);
  return real(vsync, delivered, nullptr);
}
extern "C" int64_t hmos_test_vsync_requests() { return requests.load(); }
extern "C" int64_t hmos_test_vsync_callbacks() { return callbacks.load(); }
extern "C" void hmos_test_failure(const char *message) {
  set_fatal_message(message);
  std::abort();
}
