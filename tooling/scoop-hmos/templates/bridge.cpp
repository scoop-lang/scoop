#include "AppApi.h"
#include "scoop_app.h"
#include <dlfcn.h>
#include <napi/native_api.h>
#include <pthread.h>
#include <string.h>

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static void *library;
static bool attempted;
static AppApi app;
static const char *failure;
static size_t failure_length;

static void fail(const char *message) {
    failure = message ? strdup(message) : "Scoop library initialization failed";
    if (!failure) failure = "Unable to copy Scoop initialization error";
    failure_length = strlen(failure);
}

// Initialization runs in an ordinary NAPI call, never in a loader callback.
static void initialize() {
    if (attempted) return;
    attempted = true;
    library = dlopen("libscoop_app.so", RTLD_NOW | RTLD_LOCAL);
    if (!library) { fail(dlerror()); return; }
    auto init = reinterpret_cast<decltype(&scoop_app_init)>(dlsym(library, "scoop_app_init"));
    if (!init) { fail(dlerror()); return; }
    const HostApi host = {0};
    ScoopAppError error = {nullptr, 0};
    if (init(&host, &app, &error) != SCOOP_APP_INIT_OK) {
        if (error.bytes && error.length) {
            // The public ABI keeps these borrowed bytes valid for the module lifetime.
            failure = reinterpret_cast<const char *>(error.bytes);
            failure_length = static_cast<size_t>(error.length);
        } else {
            fail("Scoop application initialization failed");
        }
    }
    // Keep the library and callback table alive until process exit.
}

static napi_value count(napi_env env, int32_t delta) {
    pthread_mutex_lock(&lock);
    initialize();
    if (failure) {
        napi_value message, error;
        napi_create_string_utf8(env, failure, failure_length, &message);
        napi_create_error(env, nullptr, message, &error);
        napi_throw(env, error);
        pthread_mutex_unlock(&lock);
        return nullptr;
    }
    const int32_t value = app.count(delta, app.context);
    pthread_mutex_unlock(&lock);
    napi_value result;
    if (napi_create_int32(env, value, &result) != napi_ok) return nullptr;
    return result;
}

static napi_value value(napi_env env, napi_callback_info) { return count(env, 0); }
static napi_value increment(napi_env env, napi_callback_info) { return count(env, 1); }

static napi_value exports(napi_env env, napi_value object) {
    const napi_property_descriptor properties[] = {
        {"value", nullptr, value, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"increment", nullptr, increment, nullptr, nullptr, nullptr, napi_default, nullptr},
    };
    if (napi_define_properties(env, object, 2, properties) != napi_ok) return nullptr;
    return object;
}

static napi_module module = {1, 0, nullptr, exports, "scoop_bridge", nullptr, {0}};
extern "C" __attribute__((constructor)) void RegisterScoopBridge() {
    napi_module_register(&module);
}
