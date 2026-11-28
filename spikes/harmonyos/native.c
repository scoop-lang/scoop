#include <pthread.h>
#include <stdio.h>
#include <unistd.h>

static _Thread_local long counter = 17;

static void *worker(void *argument) {
    (void)argument;
    if (counter != 17) {
        return (void *)1;
    }
    counter = 42;
    return counter == 42 ? NULL : (void *)1;
}

int main(void) {
    pthread_t thread;
    void *result = NULL;
    counter = 23;
    if (sysconf(_SC_PAGESIZE) <= 0 || pthread_create(&thread, NULL, worker, NULL) != 0) {
        return 1;
    }
    if (pthread_join(thread, &result) != 0 || result != NULL || counter != 23) {
        return 2;
    }
    puts("OHOS C baseline: TLS and pthread passed");
    return 0;
}
