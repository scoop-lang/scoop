#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

#include "../src/gc/gc_internal.h"
#include "../src/gc/heap_internal.h"

static void check_configured_range(size_t target) {
    assert(scoop_rt_gc_set_nursery_range(4, 4));
    ScoopGcNurseryState state = scoop_rt_gc_nursery_state();
    assert(state.min_mib == 4 && state.max_mib == 4);
    assert(state.target_bytes == target && state.effective_floor_bytes == target);
}

int main(void) {
    const char *values[] = {"1", "0", NULL};
    for (size_t index = 0; index < sizeof values / sizeof values[0]; index++) {
        if (values[index] != NULL) {
            assert(setenv("SCOOP_GC_STRESS_MOVE", values[index], 1) == 0);
            assert(setenv("SCOOP_GC_STRESS_MINOR", values[index], 1) == 0);
        } else {
            assert(unsetenv("SCOOP_GC_STRESS_MOVE") == 0);
            assert(unsetenv("SCOOP_GC_STRESS_MINOR") == 0);
        }
        scoop_gc_heap_state.ready = false;
        scoop_gc_heap_init();
        assert(scoop_gc_stress_move_enabled() == (SCOOP_ENABLE_GC_STRESS && index == 0));
        check_configured_range(SCOOP_ENABLE_GC_STRESS && index == 0 ? 0 : 4 * GC_MIB);
#if SCOOP_ENABLE_GC_STRESS
        assert(scoop_gc_heap_state.stress_minor == (index == 0));
#endif
    }
    assert(setenv("SCOOP_GC_STRESS_MINOR", "1", 1) == 0);
    scoop_gc_heap_state.ready = false;
    scoop_gc_heap_init();
    check_configured_range(SCOOP_ENABLE_GC_STRESS ? GC_BLOCK_SIZE : 4 * GC_MIB);
    puts("stress configuration passed");
    return 0;
}
