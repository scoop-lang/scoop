#include <stdint.h>

typedef int (*Notify)(void *, int64_t, int);
typedef int64_t (*Map)(void *, int64_t, int);
typedef struct { int x; int64_t y; } Pair;

int same_entry(Notify a, Notify b) { return a == b; }
int notify(Notify f, void *ctx, int64_t n, int k) { return f(ctx, n, k); }
int64_t map_offset(Map f, void *ctx) { return f(ctx, 17, 1); }
Pair transform(Pair (*f)(Pair, void *), void *ctx) {
    return f((Pair){7, 9}, ctx);
}
