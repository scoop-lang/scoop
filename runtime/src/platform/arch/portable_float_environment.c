#include "../../floating.h"
#include <stdlib.h>

bool scoop_float_init_environment(void) { return fesetenv(FE_DFL_ENV) == 0; }

uint64_t scoop_runtime_float_enter(fenv_t *saved) {
    if (fegetenv(saved) != 0 || !scoop_float_init_environment())
        abort();
    return 0;
}

void scoop_runtime_float_leave(const fenv_t *saved, uint64_t control) {
    (void)control;
    if (fesetenv(saved) != 0)
        abort();
}
