#define _POSIX_C_SOURCE 200809L
#include "scoop_rt.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static ScoopGcMetrics before;
static uint64_t start;

static uint64_t monotonic_ns(void) {
  struct timespec value;
  if (clock_gettime(CLOCK_MONOTONIC, &value) != 0) abort();
  return (uint64_t)value.tv_sec * UINT64_C(1000000000) + (uint64_t)value.tv_nsec;
}

void scoop_text_bench_begin(void) {
  scoop_rt_gc_debug_metrics(&before);
  start = monotonic_ns();
}

void scoop_text_bench_end(int64_t iterations, int64_t input_bytes, int64_t checksum) {
  const uint64_t elapsed = monotonic_ns() - start;
  ScoopGcMetrics after;
  scoop_rt_gc_debug_metrics(&after);
  printf("{\"iterations\":%" PRId64 ",\"input_bytes\":%" PRId64
         ",\"checksum\":%" PRId64 ",\"elapsed_ns\":%" PRIu64
         ",\"allocated_bytes\":%" PRIu64 ",\"peak_rss_bytes\":%" PRIu64
         ",\"gc_pause_ns\":%" PRIu64 "}\n",
         iterations, input_bytes, checksum, elapsed,
         after.allocated_bytes - before.allocated_bytes, after.peak_rss_bytes,
         after.pause_ns - before.pause_ns);
}
