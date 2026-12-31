#include "api.h"
#include "bundle.h"
#include "producer.h"
#include "consumer.h"
#include <stdio.h>
#include "threading.h"

#if defined(__aarch64__)
#define EXPORT_CC __attribute__((aarch64_vector_pcs))
#else
#define EXPORT_CC __attribute__((ms_abi))
#endif
typedef int32_t (EXPORT_CC *Combine)(int32_t, int32_t, int32_t, int32_t, int32_t, int32_t);

static uint64_t step, handle;
static int32_t result;

static M13ThreadResult M13_THREAD_CALL run(void *unused) {
    (void)unused;
    result = use_packet(step, handle);
    return 0;
}

int main(void) {
    if (scoop_library_init() != 0 || scoop_library_init() == 0) return 1;
    Combine sum = combine;
    if (sum(1, 2, 3, 4, 5, 27) != 42) return 6;
    Pair64 pair = pair_swap((Pair64){1, 2});
    if (pair.x != 2 || pair.y != 1 || answer() != 42) return 2;
    handle = make_packet(&step);
    if (!handle || !step) return 3;
    M13Thread t;
    if (m13_thread_create(&t, run, NULL) || m13_thread_join(t)) return 4;
    printf("C host result=%d\n", result);
    return result == 42 ? 0 : 5;
}
