#include "nursery_fixture.h"
#include "../src/gc/mutator_internal.h"

static void verify_chain(NurseryNode *node, uint64_t count) {
    while (count != 0) {
        assert(node != NULL && node->value == --count);
        node = node->next;
    }
    assert(node == NULL);
}

int main(void) {
#ifdef SCOOP_TEST_NURSERY_LIMIT
    assert(setenv("SCOOP_GC_NURSERY_MAX_MIB", "16", 1) == 0);
#endif
    const ScoopTypeDescriptor *types[] = {&nursery_node_td};
    scoop_thread_runtime_init();
    scoop_test_image_init(types, 1, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    scoop_thread_enter_managed((void *)scoop_rt_thread_debug_stack_high());
    void *root = NULL;
    void **slots[] = {&root};
    ScoopNativeRootFrame frame;
    scoop_rt_push_native_roots(&frame, slots, 1);
    ScoopGcMetrics before = nursery_metrics();
    ScoopGcNurseryState initial = scoop_rt_gc_nursery_state();
    assert(initial.min_mib == 1 && initial.target_bytes == GC_MIB);
#ifdef SCOOP_TEST_NURSERY_LIMIT
    assert(initial.max_mib == 16);
#else
    assert(initial.max_mib == 32);
#endif

    const uint64_t count = 600000;
    for (uint64_t index = 0; index < count; index++) {
        NurseryNode *node = nursery_node(index);
        node->next = root;
        scoop_rt_gc_write_barrier(&node->next, sizeof node->next);
        root = node;
    }
    verify_chain(root, count);
    ScoopGcMetrics grown = nursery_metrics();
    assert(grown.minor_collections >= before.minor_collections + 4);
    assert(grown.full_collections == before.full_collections);
    size_t capacity = scoop_gc_heap_state.nursery_capacity;
    assert(capacity >= GC_INITIAL_THRESHOLD && capacity <= scoop_gc_heap_state.nursery_limit);
    /* A partially filled large nursery does not spend the old generation's budget. */
    assert(committed_bytes > collection_threshold);
    assert(committed_bytes - scoop_gc_heap_state.nursery_bytes < collection_threshold);
    for (uint64_t index = count; index < count * 2; index++) {
        NurseryNode *node = nursery_node(index);
        node->next = root;
        scoop_rt_gc_write_barrier(&node->next, sizeof node->next);
        root = node;
    }
    capacity = scoop_gc_heap_state.nursery_capacity;
    assert(capacity <= scoop_gc_heap_state.nursery_limit);
#ifdef SCOOP_TEST_NURSERY_LIMIT
    assert(capacity == ((size_t)16 << 20));
#endif
    nursery_collect(false);
    verify_chain(root, count * 2);
    assert(scoop_gc_heap_state.nursery_floor > GC_NURSERY_MIN_CAPACITY);

    /* The last full baseline survives temporary range changes. */
    ScoopGcNurseryState original = scoop_rt_gc_nursery_state();
    assert(scoop_rt_gc_set_nursery_range(1, 1));
    ScoopGcNurseryState limited = scoop_rt_gc_nursery_state();
    assert(limited.target_bytes == GC_MIB && limited.effective_floor_bytes == GC_MIB);
    assert(scoop_rt_gc_set_nursery_range(original.min_mib, original.max_mib));
    ScoopGcNurseryState restored = scoop_rt_gc_nursery_state();
    assert(restored.effective_floor_bytes == original.effective_floor_bytes);
    assert(restored.target_bytes == restored.effective_floor_bytes);
    capacity = restored.target_bytes;

    root = NULL;
    nursery_collect(false);
    assert(scoop_gc_heap_state.nursery_floor == GC_NURSERY_MIN_CAPACITY);
    assert(scoop_gc_heap_state.nursery_capacity == capacity);
    for (size_t round = 0; round < 2; round++) {
        nursery_node(round);
        nursery_collect(true);
        assert(scoop_gc_heap_state.nursery_capacity == capacity);
    }
    nursery_node(2);
    nursery_collect(true);
    assert(scoop_gc_heap_state.nursery_capacity ==
           ((capacity / 2 + GC_BLOCK_SIZE - 1) & ~(GC_BLOCK_SIZE - 1)));
    for (size_t round = 0; round < 16; round++) {
        nursery_node(round);
        nursery_collect(true);
    }
    assert(scoop_gc_heap_state.nursery_capacity == GC_NURSERY_MIN_CAPACITY);

    /* A tiny retained object and repeated explicit collections cannot inflate it. */
    root = nursery_node(91);
    for (size_t round = 0; round < 8; round++) {
        nursery_collect(true);
        assert(((NurseryNode *)root)->value == 91);
        assert(scoop_gc_heap_state.nursery_capacity == GC_NURSERY_MIN_CAPACITY);
    }
    /* Lower the cap below occupied blocks. Published TLAB space remains usable
     * until the next refill, which collects using the smaller target. */
    assert(scoop_rt_gc_set_nursery_range(4, 4));
    while (scoop_gc_heap_state.nursery_bytes <= 2 * GC_MIB) {
        nursery_node(0);
    }
    ScoopGcMutator *mutator = scoop_gc_current_mutator();
    char *cursor = mutator->allocation.cursor;
    size_t reserves = mutator->reserved_count;
    ScoopGcNurseryState before_lowering = scoop_rt_gc_nursery_state();
    assert(scoop_rt_gc_set_nursery_range(1, 1));
    assert(mutator->allocation.cursor == cursor && mutator->reserved_count == reserves);
    assert(scoop_gc_heap_state.nursery_bytes > 2 * GC_MIB);
    assert(nursery_metrics().minor_collections == before_lowering.minor_collections);
    for (size_t i = 0; i < GC_MIB / sizeof(NurseryNode); i++) {
        nursery_node(i);
    }
    ScoopGcNurseryState after = scoop_rt_gc_nursery_state();
    assert(after.target_bytes == GC_MIB && after.effective_floor_bytes == GC_MIB);
    assert(after.minor_collections > before_lowering.minor_collections);
    assert(after.minor_pause_nanos > before_lowering.minor_pause_nanos);
    assert(after.nursery_allocated_bytes - before_lowering.nursery_allocated_bytes ==
           GC_MIB / sizeof(NurseryNode) * sizeof(NurseryNode));
    scoop_rt_pop_native_roots(&frame);
    scoop_thread_leave_managed();
    scoop_thread_detach_main();
    puts("adaptive nursery grows with retained graphs and shrinks after their release");
    return 0;
}
