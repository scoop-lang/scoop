#include "scoop_app.h"

#include <assert.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    int32_t (*service)(int32_t);
    int32_t fail;
} HostApi;

typedef struct {
    int32_t (*run)(int32_t, void *);
    void *context;
    void (*close)(void *);
    void *close_context;
} AppApi;

static AppApi app;
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t condition = PTHREAD_COND_INITIALIZER;
static int ready;

static int32_t service(int32_t value) { return value * 5; }

static void *worker(void *unused) {
    (void)unused;
    assert(pthread_mutex_lock(&mutex) == 0);
    while (!ready) {
        assert(pthread_cond_wait(&condition, &mutex) == 0);
    }
    assert(pthread_mutex_unlock(&mutex) == 0);
    assert(app.run(13, app.context) == 105);
    assert(app.run(14, app.context) == 111);
    return NULL;
}

int main(int argc, char **argv) {
    assert(argc == 3);
    int fail = atoi(argv[2]);
    pthread_t thread;
    if (!fail) {
        assert(pthread_create(&thread, NULL, worker, NULL) == 0);
    }
    void *module = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (module == NULL) {
        fprintf(stderr, "%s\n", dlerror());
        return 1;
    }
    int32_t (*initialize)(const void *, void *, ScoopAppError *);
    void *entry = dlsym(module, "scoop_app_init");
    assert(entry != NULL);
    assert(dlsym(module, "scoop_rt_init_native_app") == NULL);
    _Static_assert(sizeof(initialize) == sizeof(entry), "function pointer size");
    memcpy(&initialize, &entry, sizeof(initialize));
    HostApi host = {service, fail};
    ScoopAppError error = {0};
    assert(initialize(NULL, &app, &error) == SCOOP_APP_INIT_INVALID_ARGUMENT);
    assert(error.bytes == NULL && error.length == 0);
    int32_t status = initialize(&host, &app, &error);
    if (fail) {
        assert(status == SCOOP_APP_INIT_FAILED);
        assert(error.bytes != NULL && error.length > 0);
        assert(app.run == NULL && app.context == NULL);
        puts("hmos-native-app-failure-ok");
        return 0;
    }
    assert(status == SCOOP_APP_INIT_OK);
    assert(error.bytes == NULL && error.length == 0);
    assert(app.run(11, app.context) == 95);
    assert(app.run(12, app.context) == 101);
    assert(pthread_mutex_lock(&mutex) == 0);
    ready = 1;
    assert(pthread_cond_broadcast(&condition) == 0);
    assert(pthread_mutex_unlock(&mutex) == 0);
    assert(pthread_join(thread, NULL) == 0);
    AppApi second = {0};
    assert(initialize(&host, &second, &error) == SCOOP_APP_INIT_ALREADY_INITIALIZED);
    assert(second.run == NULL && second.context == NULL);
    app.close(app.close_context);
    /* Keep the native-app module loaded for the process lifetime. */
    puts("hmos-native-app-ok");
    return 0;
}
