#include <arkui/native_interface_accessibility.h>
#include <atomic>
#include <cstring>
#include <dlfcn.h>
#include <mutex>
#include <string>
#include <thread>

namespace {
std::mutex mutex;
std::string instance;
ArkUI_AccessibilityProviderCallbacksWithInstance callbacks{};
thread_local int32_t currentId = -1;
std::atomic<int32_t> target{-1};
std::atomic<int64_t> activated{0}, rejected{0};
std::atomic<bool> running{false};
template <typename F> F real(const char *name) {
  static void *library = dlopen("libace_ndk.z.so", RTLD_NOW | RTLD_LOCAL);
  return reinterpret_cast<F>(library ? dlsym(library, name) : nullptr);
}
} // namespace

// Observe registrations and the ID published to the real system query. Actions
// use exactly that registered callback, from a foreign accessibility thread.
extern "C" int32_t OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance(
    const char *name, ArkUI_AccessibilityProvider *provider,
    ArkUI_AccessibilityProviderCallbacksWithInstance *value) {
  static auto original = real<
      decltype(&OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance)>(
      "OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance");
  if (!original)
    return ARKUI_ACCESSIBILITY_NATIVE_RESULT_FAILED;
  const int result = original(name, provider, value);
  if (!result) {
    std::lock_guard lock(mutex);
    instance = name;
    callbacks = *value;
  }
  return result;
}
extern "C" int32_t OH_ArkUI_AccessibilityElementInfoSetElementId(
    ArkUI_AccessibilityElementInfo *info, int32_t id) {
  static auto original =
      real<decltype(&OH_ArkUI_AccessibilityElementInfoSetElementId)>(
          "OH_ArkUI_AccessibilityElementInfoSetElementId");
  currentId = id;
  return original ? original(info, id)
                  : ARKUI_ACCESSIBILITY_NATIVE_RESULT_FAILED;
}
extern "C" int32_t OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier(
    ArkUI_AccessibilityElementInfo *info, const char *id) {
  static auto original =
      real<decltype(&OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier)>(
          "OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier");
  if (id && !strcmp(id, "increment"))
    target = currentId;
  return original ? original(info, id)
                  : ARKUI_ACCESSIBILITY_NATIVE_RESULT_FAILED;
}
extern "C" void hmos_ui_activate() {
  if (running.exchange(true))
    return;
  std::string name;
  ArkUI_AccessibilityProviderCallbacksWithInstance value{};
  {
    std::lock_guard lock(mutex);
    name = instance;
    value = callbacks;
  }
  std::thread([name, value] {
    const auto id = target.load();
    const int result =
        id >= 0 && value.executeAccessibilityAction
            ? value.executeAccessibilityAction(
                  name.c_str(), id,
                  ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_CLICK, nullptr, 1)
            : ARKUI_ACCESSIBILITY_NATIVE_RESULT_FAILED;
    if (result == ARKUI_ACCESSIBILITY_NATIVE_RESULT_SUCCESSFUL)
      ++activated;
    else
      ++rejected;
    running = false;
  }).detach();
}
extern "C" int64_t hmos_ui_activated() { return activated.load(); }
extern "C" int64_t hmos_ui_rejected() { return rejected.load(); }
