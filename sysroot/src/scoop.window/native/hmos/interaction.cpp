#include "window.h"
#include <sensors/vibrator.h>

extern "C" int64_t scoop_window_haptic_feedback(void *pointer,
                                                int32_t pattern) {
  auto *window = static_cast<SWHWindow *>(pointer);
  if (!window || !window->component || !window->foreground || !window->focused)
    return 1;
  if (pattern < 0 || pattern > 2)
    return -1;
  const int durations[] = {10, 5, 15};
  const int code = OH_Vibrator_PlayVibration(
      durations[pattern], Vibrator_Attribute{0, VIBRATOR_USAGE_TOUCH});
  return code == UNSUPPORTED ? -1 : code;
}
