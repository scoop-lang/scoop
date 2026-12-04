#include "scoop_rt.h"
#include <stdatomic.h>

int64_t moved_count(void) {
  return (int64_t)scoop_rt_gc_debug_last_moved_count();
}

static _Atomic int32_t releases;

void call_root_release(int32_t bit) { atomic_fetch_or(&releases, bit); }
int32_t call_root_releases(void) { return atomic_load(&releases); }
