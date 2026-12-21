#ifndef SCOOP_MODULES_H
#define SCOOP_MODULES_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    SCOOP_MODULE_OK = 0,
    SCOOP_MODULE_BUSY = 2,
    SCOOP_MODULE_INIT_FAILED = 3,
    SCOOP_MODULE_INVALID_ARGUMENT = 4,
    SCOOP_MODULE_OPEN_ERROR = 5,
    SCOOP_MODULE_INCOMPATIBLE = 6,
    SCOOP_MODULE_CONFLICT = 7
};

/* Call on a normal host thread, outside loader callbacks. All paths are
 * borrowed for the call. A successful duplicate request reuses its module. */
int32_t scoop_module_start(const char *const *paths, uint64_t count);
int32_t scoop_module_load(const char *path, void **out);

/* Only the specified module's @Export(abi = "c") functions are searchable.
 * The borrowed handle and function addresses remain valid for process life.
 * Use the generated C prototype, including its calling convention. */
void *scoop_module_symbol(void *module, const char *name);

#ifdef __cplusplus
}
#endif

#endif
