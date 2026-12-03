#include <stdint.h>

typedef struct { int64_t first, second, third; } Wide;

/* The fixture maps each declaration to the published Scoop symbol. */
extern void provider_token(void);
extern Wide provider_wide(Wide);
extern void consumer_token(void);
extern Wide consumer_wide(Wide);
extern void downstream_token(void);
extern Wide downstream_wide(Wide);

int32_t m23_struct_abi_check(void) {
    const Wide input = {17, -29, 53};
    provider_token();
    Wide a = provider_wide(input);
    consumer_token();
    Wide b = consumer_wide(a);
    downstream_token();
    Wide c = downstream_wide(b);
    return c.first != input.first || c.second != input.second || c.third != input.third;
}
