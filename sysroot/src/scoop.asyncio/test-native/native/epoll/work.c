#include "loop_test.h"

typedef struct {
    ScoopIoWork work;
    pthread_mutex_t mutex;
    pthread_cond_t changed;
    bool started, released;
} Work;

static void execute(ScoopIoWork *native) {
    Work *work = (void *)native;
    pthread_mutex_lock(&work->mutex);
    work->started = true;
    pthread_cond_signal(&work->changed);
    while (!work->released)
        pthread_cond_wait(&work->changed, &work->mutex);
    pthread_mutex_unlock(&work->mutex);
    native->completion.event.count = 42;
}

static void finish(ScoopIoWork *native, int status) {
    Work *work = (void *)native;
    pthread_cond_destroy(&work->changed);
    pthread_mutex_destroy(&work->mutex);
    scoop_io_work_finished(native, status);
}

static Work *submit(ScoopIoLoop *loop, int64_t id) {
    Work *work = calloc(1, sizeof(*work));
    if (!work)
        return NULL;
    if (pthread_mutex_init(&work->mutex, NULL)) {
        free(work);
        return NULL;
    }
    if (pthread_cond_init(&work->changed, NULL)) {
        pthread_mutex_destroy(&work->mutex);
        free(work);
        return NULL;
    }
    if (scoop_io_work_submit(&work->work, loop, id, execute, finish)) {
        pthread_cond_destroy(&work->changed);
        pthread_mutex_destroy(&work->mutex);
        free(work);
        return NULL;
    }
    return work;
}

static void *run(void *task) {
    scoop_io_work_run(task);
    return NULL;
}

int scoop_test_epoll_workers(void) {
    ScoopIoLoop *loop = scoop_io_loop_create().pointer;
    CHECK(loop);
    CHECK(submit(loop, 40));
    scoop_io_work_cancel(loop, 40);
    CHECK(!scoop_io_work_take(loop));
    ScoopIoEvent event;
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 40 && event.kind == SCOOP_IO_POSIX_ERROR && event.code == ECANCELED);
    Work *work = submit(loop, 41);
    CHECK(work);
    ScoopIoWorkTask *task = scoop_io_work_take(loop);
    CHECK(task);
    pthread_t worker;
    CHECK(!pthread_create(&worker, NULL, run, task));
    pthread_mutex_lock(&work->mutex);
    while (!work->started)
        pthread_cond_wait(&work->changed, &work->mutex);
    pthread_mutex_unlock(&work->mutex);
    scoop_io_work_cancel(loop, 41);
    CHECK(!scoop_io_loop_poll(loop, false).code);
    CHECK(!scoop_io_loop_take_batch(loop).count);
    CHECK(scoop_io_loop_destroy(loop).code == EBUSY);
    pthread_mutex_lock(&work->mutex);
    work->released = true;
    pthread_cond_signal(&work->changed);
    pthread_mutex_unlock(&work->mutex);
    CHECK(!pthread_join(worker, NULL));
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 41 && event.kind == SCOOP_IO_DONE && event.count == 42);
    CHECK(submit(loop, 42));
    task = scoop_io_work_take(loop);
    CHECK(task);
    scoop_io_work_reject(task);
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 42 && event.code == ECANCELED);
    return finish_loop(loop);
}
