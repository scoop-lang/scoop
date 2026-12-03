#include <stdint.h>

typedef struct { int64_t first, second, third; } Wide;
typedef struct { Wide value; } Nested;

/* Zero-sized Token parameters and results have no physical operand. */
extern void keep_token(void);
extern Wide keep_wide(Wide);
extern int64_t total(Wide);
extern int64_t first_field(Wide);
extern void marker(Nested);
extern int64_t nested_first(Nested);
extern int64_t field_sum(Wide);
extern int64_t computed_total(Wide);
extern int64_t from_field(Wide);
extern int64_t from_member(Wide);
extern int64_t from_property(Wide);
extern void from_marker(Nested);
extern int64_t republished(Wide);

int32_t m23_member_abi_check(void) {
    const Wide input = {17, -29, 53};
    const Nested nested = {input};
    keep_token();
    Wide v = keep_wide(input);
    marker(nested);
    from_marker(nested);
    return v.first != 17 || v.second != -29 || v.third != 53 ||
           total(v) != 48 || first_field(v) != 17 || nested_first(nested) != 17 ||
           field_sum(v) != 48 || computed_total(v) != 48 || from_field(v) != 17 ||
           from_member(v) != 48 || from_property(v) != 41 || republished(v) != 17;
}
