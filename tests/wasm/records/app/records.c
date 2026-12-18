#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct { float x; } Scalar;
typedef struct { Scalar s; } Wrapper;
typedef struct { int64_t n; uint8_t b; } Part;
typedef struct { bool flag; Part value; int32_t tail; } Record;

Wrapper negate(Wrapper value) { return (Wrapper){{-value.s.x}}; }

Record transform(Record left, Record right, int8_t increment, uint16_t amount) {
    left.value.n += right.tail + increment;
    left.tail = amount;
    left.flag = !left.flag;
    return left;
}

int32_t grow(int32_t *local, int32_t *global, int32_t *first, int32_t *alias) {
    if (first != alias || *global != 7 || *local != 2) return -1;
    uint8_t *p = malloc(32 * 1024 * 1024);
    if (!p) return -2;
    ((volatile uint8_t *)p)[31 * 1024 * 1024] = 1;
    *alias += *global + *local;
    *global = 8;
    *local = 3;
    free(p);
    return *first;
}
