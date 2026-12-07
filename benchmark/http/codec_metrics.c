#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdlib.h>
#include <time.h>

int64_t http_bench_cpu_ns(void) {
  struct timespec time;
  if (clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &time) != 0)
    abort();
  return (int64_t)time.tv_sec * INT64_C(1000000000) + time.tv_nsec;
}
