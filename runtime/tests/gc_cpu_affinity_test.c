#define _GNU_SOURCE
#include <sched.h>
#include <sys/wait.h>
#include <unistd.h>

#include "nursery_fixture.h"
#include "../src/platform/os/linux_cpu_topology.h"

enum { NODE_COUNT = 160000 };

static int topology_id(size_t cpu, const char *name) {
    char path[128];
    snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%zu/topology/%s", cpu, name);
    FILE *file = fopen(path, "r");
    int value = -1;
    if (file) {
        if (fscanf(file, "%d", &value) != 1) value = -1;
        fclose(file);
    }
    return value;
}

static void run_case(const cpu_set_t *allowed, size_t bytes, unsigned selection, bool override) {
    cpu_set_t *selected = calloc(1, bytes);
    assert(selected != NULL);
    unsigned index = 0;
    int packages[sizeof(selection) * CHAR_BIT], cores[sizeof(selection) * CHAR_BIT];
    size_t expected = 0;
    bool known = true;
    for (size_t cpu = 0; cpu < bytes * CHAR_BIT && selection; ++cpu) {
        if (!CPU_ISSET_S(cpu, bytes, allowed)) continue;
        if (selection & 1) {
            CPU_SET_S(cpu, bytes, selected);
            int package = topology_id(cpu, "physical_package_id");
            int core = topology_id(cpu, "core_id");
            known = known && package >= 0 && core >= 0;
            size_t i = 0;
            while (i < expected && (packages[i] != package || cores[i] != core))
                ++i;
            if (i == expected) {
                packages[i] = package;
                cores[i] = core;
                ++expected;
            }
            ++index;
        }
        selection >>= 1;
    }
    if (selection) { /* The host has fewer CPUs than this case. */
        free(selected);
        return;
    }
    if (!known) expected = index;
    assert(sched_setaffinity(0, bytes, selected) == 0);
    assert(scoop_platform_bundle()->thread_vm->physical_processor_count(8) == expected);
    assert(count_linux_cores("/dev/null", selected, bytes, 8) == index);
    free(selected);
    if (override) {
        assert(setenv("SCOOP_GC_WORKERS", "4", 1) == 0);
    } else {
        assert(unsetenv("SCOOP_GC_WORKERS") == 0);
    }

    const ScoopTypeDescriptor *types[] = {&nursery_node_td};
    scoop_thread_runtime_init();
    scoop_test_image_init(types, 1, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    scoop_thread_enter_managed((void *)scoop_rt_thread_debug_stack_high());
    NurseryNode *head = NULL;
    void **slot = (void **)&head;
    ScoopNativeRootFrame roots;
    scoop_rt_push_native_roots(&roots, &slot, 1);
    nursery_collect(false);
    assert(nursery_metrics().last_mark_workers == (override ? 4 : 1));
    for (size_t index = 0; index < NODE_COUNT; index++) {
        NurseryNode *node = nursery_node(index);
        node->next = head;
        head = node;
    }
    nursery_collect(false);
    assert(nursery_metrics().last_mark_workers == (override ? 4 : expected));
    assert(scoop_rt_gc_stats() == NODE_COUNT);
    NurseryNode *node = head;
    for (size_t index = NODE_COUNT; index != 0; index--) {
        assert(node != NULL && node->value == index - 1);
        node = node->next;
    }
    assert(node == NULL);
    scoop_rt_pop_native_roots(&roots);
    nursery_collect(false);
    assert(scoop_rt_gc_stats() == 0);
    scoop_gc_shutdown();
    scoop_thread_leave_managed();
    scoop_thread_detach_main();
}

static void check_sparse_sibling_list(void) {
    size_t bytes = CPU_ALLOC_SIZE(2050);
    cpu_set_t *mask = calloc(1, bytes);
    assert(mask != NULL);
    CPU_SET_S(1025, bytes, mask);
    CPU_SET_S(2048, bytes, mask);
    CPU_SET_S(2049, bytes, mask);
    assert(remove_siblings("8,1024-1025,2048\n", 1025, bytes, mask));
    assert(CPU_COUNT_S(bytes, mask) == 1 && CPU_ISSET_S(2049, bytes, mask));
    free(mask);
}

int main(void) {
    check_sparse_sibling_list();
    size_t bytes = sizeof(cpu_set_t);
    cpu_set_t *allowed;
    for (;;) {
        allowed = calloc(1, bytes);
        assert(allowed != NULL);
        if (sched_getaffinity(0, bytes, allowed) == 0) break;
        assert(errno == EINVAL && bytes <= SIZE_MAX / (2 * CHAR_BIT));
        free(allowed);
        bytes *= 2;
    }
    assert(CPU_COUNT_S(bytes, allowed) > 0);
    const unsigned selections[] = {1, 3, 5, 0xaa, 0xff, 0x3003, 1};
    const size_t cases = sizeof selections / sizeof *selections;
    for (size_t index = 0; index < cases; ++index) {
        pid_t child = fork();
        assert(child >= 0);
        if (child == 0) {
            run_case(allowed, bytes, selections[index], index + 1 == cases);
            _exit(0);
        }
        int status;
        assert(waitpid(child, &status, 0) == child);
        assert(WIFEXITED(status) && WEXITSTATUS(status) == 0);
    }
    free(allowed);
    puts("automatic GC workers follow CPU affinity; explicit override preserves live graphs");
}
