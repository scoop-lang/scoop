#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fcntl.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <unistd.h>

extern "C" void set_fatal_message(const char *);
namespace {
struct Probe {
  int epoll, signal;
};
} // namespace
extern "C" {
void hmos_async_failure(const char *message) {
  set_fatal_message(message);
  std::fprintf(stderr, "Harmony asyncio validation: %s\n", message);
  std::abort();
}
void *hmos_async_probe_create() {
  auto *probe = new Probe{epoll_create1(EPOLL_CLOEXEC),
                          eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC)};
  epoll_event event{};
  event.events = EPOLLIN;
  if (probe->epoll < 0 || probe->signal < 0 ||
      epoll_ctl(probe->epoll, EPOLL_CTL_ADD, probe->signal, &event))
    hmos_async_failure("cannot create readiness probe");
  return probe;
}
int32_t hmos_async_probe_descriptor(void *pointer) {
  return static_cast<Probe *>(pointer)->epoll;
}
void hmos_async_probe_signal(void *pointer) {
  auto *probe = static_cast<Probe *>(pointer);
  uint64_t value = 1;
  if (write(probe->signal, &value, sizeof(value)) != sizeof(value))
    hmos_async_failure("cannot signal readiness probe");
}
bool hmos_async_probe_close(void *pointer, bool signaled) {
  auto *probe = static_cast<Probe *>(pointer);
  uint64_t value = 0;
  bool result = fcntl(probe->epoll, F_GETFD) >= 0;
  const ssize_t count = read(probe->signal, &value, sizeof(value));
  result = result && (signaled ? count == sizeof(value) && value == 1
                               : count < 0 && errno == EAGAIN);
  close(probe->epoll);
  close(probe->signal);
  delete probe;
  return result;
}
}
