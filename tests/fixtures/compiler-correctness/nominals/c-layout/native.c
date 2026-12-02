#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(_MSC_VER)
/* The member has an eight-byte extent and two-byte alignment in Envelope. */
struct __attribute__((packed, aligned(2))) Packed {
#else
struct __attribute__((packed, aligned(8))) Packed {
#endif
    bool flag;
    int32_t count;
    uint8_t tail_padding[3];
};

/* The nested member is deliberately under-aligned to test the C layout ABI. */
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wpacked-not-aligned"
#endif
#pragma pack(push, 2)
struct __attribute__((aligned(16))) Envelope {
    int8_t tag;
    struct Packed value;
    int64_t tail;
};
#pragma pack(pop)
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif

_Static_assert(sizeof(struct Packed) == 8, "nested field size");
_Static_assert(offsetof(struct Envelope, value) == 2, "nested field offset");
_Static_assert(offsetof(struct Envelope, tail) == 10, "tail offset");
_Static_assert(sizeof(struct Envelope) == 32, "outer size");

struct Envelope m36_envelope(struct Envelope value,
                             struct Envelope (*callback)(struct Envelope)) {
    value.value.count += 5;
    return callback(value);
}

void m36_rewrite(struct Envelope *value) {
    value->value.count += 7;
    value->tail += 8;
}
