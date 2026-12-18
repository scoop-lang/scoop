#include <stdint.h>

struct Pair { int x; int64_t y; };
using Update = Pair (*)(Pair);
using Operation = int (*)(int);
struct Ops { int n; Update update; };
static int count;
struct Init { Init() { ++count; } };
static Init init;

static int sub(int n) { return n - 40; }
static Pair dec(Pair p) { return {p.x - 2, p.y - 3}; }
extern "C" Operation get_int() { return sub; }
extern "C" Update get_pair() { return dec; }
extern "C" int apply_int(Operation op, int n) { return op(n); }
extern "C" Pair apply_pair(Ops ops, Pair p) {
    Pair r = ops.update(p);
    return {r.x, r.y + ops.n};
}
extern "C" int init_count() { return count; }
extern "C" int caught(int value) {
    try { throw value; }
    catch (int code) { return -code; }
}
