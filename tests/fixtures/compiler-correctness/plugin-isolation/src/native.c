#include "scoop_app.h"
#include <assert.h>
#include <stdio.h>

typedef struct {
    int32_t (*run)(const char *, const char *, void *);
    void *context;
} Output;

int main(int argc, char **argv) {
    assert(argc == 3);
    int32_t host = 0;
    Output app = {0};
    ScoopAppError error = {0};
    assert(scoop_app_init(&host, &app, &error) == SCOOP_APP_INIT_OK);
    assert(scoop_app_init(&host, &app, &error) == SCOOP_APP_INIT_ALREADY_INITIALIZED);
    int32_t result = app.run(argv[1], argv[2], app.context);
    if (result == 0)
        puts("native plugins ok");
    return result;
}
