#include "scoop_modules.h"
#include <assert.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>

static int32_t (*collect_again)(void);
static atomic_bool collected;

static void *collect(void *unused) {
    (void)unused;
    /* A finite burst races registration without making the loader compete
     * with an endless stream of explicit stop-the-world requests. */
    for (int i = 0; i < 32; ++i) {
        assert(collect_again() == 42);
        atomic_store(&collected, 1);
    }
    return NULL;
}

int main(int argc, char **argv) {
    const char *a = "./libproducer.so", *b = "./libconsumer.so";
    const char *paths[] = {a, b};
    if (argc > 1 && strcmp(argv[1], "reverse") == 0) {
        paths[0] = b;
        paths[1] = a;
    }
    const char *bad[] = {a, "./libconflict.so"};
    assert(scoop_module_start(bad, 2) == SCOOP_MODULE_CONFLICT);
    if (argc > 1) assert(scoop_module_start(paths, 2) == SCOOP_MODULE_OK);
    void *producer = NULL, *consumer = NULL;
    /* With no explicit batch, the first single load starts the shared heap. */
    assert(!scoop_module_load(a, &producer));
    uint64_t (*make)(uint64_t *) = scoop_module_symbol(producer, "make_packet");
    collect_again = scoop_module_symbol(producer, "collect_again");
    assert(make && collect_again && !scoop_module_symbol(producer, "use_packet"));
    assert(!scoop_module_symbol(producer, "scoop_library_init"));
    uint64_t step = 0, packet = make(&step);
    assert(step && packet);
    assert(scoop_module_load("./missing.so", &consumer) == SCOOP_MODULE_OPEN_ERROR && !consumer);
    assert(scoop_module_load("./libconflict.so", &consumer) == SCOOP_MODULE_CONFLICT && !consumer);
    for (int i = 0; i < 2; i++)
        assert(scoop_module_load("./libbroken.so", &consumer) == SCOOP_MODULE_INIT_FAILED &&
               !consumer);
    pthread_t worker;
    assert(!pthread_create(&worker, NULL, collect, NULL));
    while (!atomic_load(&collected))
        sched_yield();
    assert(!scoop_module_load(b, &consumer));
    int32_t (*use)(uint64_t, uint64_t) = scoop_module_symbol(consumer, "use_packet");
    assert(use);
    int32_t result = use(step, packet);
    assert(!pthread_join(worker, NULL));
    void *again = NULL;
    assert(!scoop_module_load(a, &again) && again == producer);
    printf("Independent result=%d\n", result);
    return result == 42 ? 0 : 1;
}
