#include "scoop_app.h"
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

typedef struct {
  int32_t (*run)(int32_t, void *);
  void *context;
  void (*close)(void *);
  void *close_context;
} CallbackApi;

int main(int argc, char **argv) {
  alarm(10);
  if (argc != 2)
    return 2;
  void *module = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
  if (!module) {
    fprintf(stderr, "dlopen: %s\n", dlerror());
    return 3;
  }
  int32_t (*initialize)(const void *, void *, ScoopAppError *) = (int32_t(*)(
      const void *, void *, ScoopAppError *))dlsym(module, "scoop_app_init");
  if (!initialize)
    return 4;
  CallbackApi api = {0};
  ScoopAppError error = {0};
  if (initialize(&api, &api, &error) != SCOOP_APP_INIT_OK) {
    fprintf(stderr, "initialize: %.*s\n", (int)error.length, error.bytes);
    return 5;
  }
  for (int value = 1; value <= 8; ++value)
    if (api.run(value, api.context) != value)
      return 6;
  api.close(api.close_context);
  puts("scoop-ohos-native-app-moving-gc-ok callbacks=8");
  return 0;
}
