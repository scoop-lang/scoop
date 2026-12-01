#include "scoop_window_hmos.h"
#include <pthread.h>
#include <scoop_rt.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static pthread_key_t attachment_key;
static pthread_once_t attachment_once = PTHREAD_ONCE_INIT;
static int attachment_key_error;

static void detach_owner_thread(void *owned) {
  (void)owned;
  scoop_rt_detach_foreign_thread();
}

static void initialize_attachment_key(void) {
  attachment_key_error =
      pthread_key_create(&attachment_key, detach_owner_thread);
}

static _Noreturn void attachment_failure(const char *operation, int error) {
  fprintf(stderr, "Scoop Harmony thread attachment %s: %s\n", operation,
          strerror(error));
  abort();
}

void scoop_window_hmos_ensure_thread_attachment(void) {
  int error = pthread_once(&attachment_once, initialize_attachment_key);
  if (error != 0)
    attachment_failure("initialize", error);
  if (attachment_key_error != 0)
    attachment_failure("create key", attachment_key_error);
  if (pthread_getspecific(attachment_key) != NULL)
    return;
  // A surrounding managed gateway retains ownership of an existing attachment.
  if (!scoop_rt_attach_foreign_thread())
    return;
  error = pthread_setspecific(attachment_key, &attachment_key);
  if (error != 0) {
    scoop_rt_detach_foreign_thread();
    attachment_failure("set key", error);
  }
}
