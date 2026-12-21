#include "bundle.h"
#include "consumer.h"
#include "producer.h"
#include <dlfcn.h>
#include <stdio.h>
#include <unistd.h>

#if defined(__APPLE__)
#define LIB(name) "./lib" name ".dylib"
#else
#define LIB(name) "./lib" name ".so"
#endif

static void *open_module(const char *path) {
    void *module = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!module) fprintf(stderr, "%s\n", dlerror());
    return module;
}

int main(int argc, char **argv) {
    if (argc < 2 || chdir(argv[1]) != 0) return 1;
    void *a, *b;
    if (argc == 2) {
        a = open_module(LIB("producer"));
        b = open_module(LIB("consumer"));
    } else {
        b = open_module(LIB("consumer"));
        a = open_module(LIB("producer"));
    }
    void *root = open_module("./libbundle.so");
    if (!a || !b || !root) return 2;

    __typeof__(&scoop_library_init) init = dlsym(root, "scoop_library_init");
    __typeof__(&make_packet) make = dlsym(a, "make_packet");
    __typeof__(&use_packet) use = dlsym(b, "use_packet");
    if (!init || !make || !use || init() != 0) return 3;

    uint64_t step;
    uint64_t packet = make(&step);
    int result = use(step, packet);
    printf("Loaded result=%d\n", result);
    return result == 42 ? 0 : 4;
}
