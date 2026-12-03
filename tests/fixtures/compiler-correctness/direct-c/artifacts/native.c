#include "../../../language/direct-c/native.h"
#include <assert.h>
#include <errno.h>

typedef struct { int64_t value; } Word;
typedef struct { Hfa4 value; } NestedHfa;
Hfa4 m34_art_hfa(Hfa4 value) { value.d += 0.5; return value; }
Word m34_art_word(Word value) { value.value += 5; return value; }
NestedHfa m34_art_nested(NestedHfa value) { value.value.c += 0.5; return value; }
Big m34_art_big(Big value) {
    assert(value.a == 1 && value.b == 2 && value.c == 3 && value.d == 4);
    value.e += 5;
    return value;
}

NestedHfa m34_scoop_hfa(NestedHfa value) { value.value.a += 2; return value; }
Big m34_scoop_copies(Big first, Big second) {
    volatile Big *written = &first;
    written->a = first.a + 7;
    second.e += first.a - second.a;
    return second;
}

NestedHfa m34_invoke_nested(NestedHfa (*callback)(NestedHfa), NestedHfa value) {
    NestedHfa returned = callback(value);
    assert(returned.value.b == value.value.b + 4 && returned.value.c == value.value.c);
    return returned;
}
Hfa4 m34_capture_hfa(Hfa4 value) {
    value.b += 3;
    errno = 29;
    return value;
}
