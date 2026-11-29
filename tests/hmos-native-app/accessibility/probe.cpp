#include <arkui/native_interface_accessibility.h>
#include <atomic>
#include <cstring>
#include <dlfcn.h>
#include <map>
#include <mutex>
#include <string>
#include <thread>

namespace {
std::mutex mutex;
std::string instance;
ArkUI_AccessibilityProviderCallbacksWithInstance callbacks{};
std::map<std::string, int32_t> ids;
thread_local int32_t currentId = -1;
std::atomic<int64_t> status{-99}, completed{0}, cursor{-1}, focused{-1};
std::atomic<bool> running{false};
struct Arguments {
  std::map<std::string, std::string> values;
} arguments;
// The public NDK exposes no argument constructor. Only these test-owned
// arguments use the adapter below; system arguments always use the real SDK.
template <typename F> F real(const char *name) {
  static void *library = dlopen("libace_ndk.z.so", RTLD_NOW | RTLD_LOCAL);
  return reinterpret_cast<F>(library ? dlsym(library, name) : nullptr);
}
} // namespace
extern "C" int32_t OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance(
    const char *name, ArkUI_AccessibilityProvider *provider,
    ArkUI_AccessibilityProviderCallbacksWithInstance *value) {
  static auto original = real<
      decltype(&OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance)>(
      "OH_ArkUI_AccessibilityProviderRegisterCallbackWithInstance");
  const int result = original ? original(name, provider, value) : -1;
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
  return original ? original(info, id) : -1;
}
extern "C" int32_t OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier(
    ArkUI_AccessibilityElementInfo *info, const char *id) {
  static auto original =
      real<decltype(&OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier)>(
          "OH_ArkUI_AccessibilityElementInfoSetComponentIdentifier");
  if (id) {
    std::lock_guard lock(mutex);
    ids[id] = currentId;
  }
  return original ? original(info, id) : -1;
}
extern "C" int32_t OH_ArkUI_FindAccessibilityActionArgumentByKey(
    ArkUI_AccessibilityActionArguments *value, const char *key, char **result) {
  static auto original =
      real<decltype(&OH_ArkUI_FindAccessibilityActionArgumentByKey)>(
          "OH_ArkUI_FindAccessibilityActionArgumentByKey");
  if (value !=
      reinterpret_cast<ArkUI_AccessibilityActionArguments *>(&arguments))
    return original ? original(value, key, result) : -1;
  auto found = arguments.values.find(key);
  if (found == arguments.values.end())
    return -2;
  *result = found->second.data();
  return 0;
}
extern "C" void hmos_ax_action(int32_t operation) {
  if (running.exchange(true))
    return;
  std::string name;
  ArkUI_AccessibilityProviderCallbacksWithInstance value{};
  std::map<std::string, int32_t> targets;
  {
    std::lock_guard lock(mutex);
    name = instance;
    value = callbacks;
    targets = ids;
  }
  std::thread([name, value, targets, operation] {
    auto target =
        targets.find(operation == 315                       ? "destination"
                     : operation == 309                     ? "row1"
                     : operation == 310 || operation == 311 ? "scroll"
                                                            : "editor");
    int result = -99;
    arguments.values.clear();
    if (target != targets.end()) {
      const int32_t id = target->second;
      auto action =
          ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_GAIN_ACCESSIBILITY_FOCUS;
      switch (operation) {
      case 302:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_SET_TEXT;
        arguments.values = {{"setText", "A😀é"}};
        break;
      case 303:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_SELECT_TEXT;
        arguments.values = {{"selectTextBegin", "1"},
                            {"selectTextEnd", "3"},
                            {"selectTextInForward", "false"}};
        break;
      case 304:
      case 305:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_SET_CURSOR_POSITION;
        arguments.values = {{"offset", operation == 304 ? "3" : "2"}};
        break;
      case 308:
        action =
            ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_CLEAR_ACCESSIBILITY_FOCUS;
        break;
      case 309:
      case 313:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_CLICK;
        break;
      case 310:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_SCROLL_FORWARD;
        break;
      case 311:
        action = ARKUI_ACCESSIBILITY_NATIVE_ACTION_TYPE_SCROLL_BACKWARD;
        break;
      default:
        break;
      }
      if (operation == 306 || operation == 315) {
        int32_t position = -1;
        result = value.getAccessibilityNodeCursorPosition(name.c_str(), id,
                                                          operation, &position);
        cursor = position;
      } else if (operation == 307 || operation == 312 || operation == 314) {
        auto *info = OH_ArkUI_CreateAccessibilityElementInfo();
        currentId = -1;
        result = value.findFocusedAccessibilityNode(
            name.c_str(), -1,
            operation == 314
                ? ARKUI_ACCESSIBILITY_NATIVE_FOCUS_TYPE_INPUT
                : ARKUI_ACCESSIBILITY_NATIVE_FOCUS_TYPE_ACCESSIBILITY,
            operation, info);
        focused = currentId == id;
        OH_ArkUI_DestoryAccessibilityElementInfo(info);
      } else {
        result = value.executeAccessibilityAction(
            name.c_str(), id, action,
            reinterpret_cast<ArkUI_AccessibilityActionArguments *>(&arguments),
            operation);
      }
    }
    status = result;
    ++completed;
    running = false;
  }).detach();
}
extern "C" int64_t hmos_ax_metric(int32_t kind) {
  switch (kind) {
  case 0:
    return status.load();
  case 1:
    return completed.load();
  case 2:
    return cursor.load();
  case 3:
    return focused.load();
  default: {
    std::lock_guard lock(mutex);
    const auto found = ids.find("editor");
    return found == ids.end() ? -1 : found->second;
  }
  }
}
