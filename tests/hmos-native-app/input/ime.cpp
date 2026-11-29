#include <cstdlib>
#include <database/pasteboard/oh_pasteboard.h>
#include <dlfcn.h>
#include <info/fatal_message.h>
#include <inputmethod/inputmethod_controller_capi.h>
#include <inputmethod/inputmethod_text_editor_proxy_capi.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <unordered_map>
#include <vector>

namespace {
template <class T> T real(const char *name) {
  static void *library = dlopen("libohinputmethod.so", RTLD_NOW | RTLD_LOCAL);
  auto value = reinterpret_cast<T>(library ? dlsym(library, name) : nullptr);
  if (!value) {
    set_fatal_message(name);
    std::abort();
  }
  return value;
}
struct Callbacks {
  OH_TextEditorProxy_InsertTextFunc insert;
  OH_TextEditorProxy_SetPreviewTextFunc preview;
  OH_TextEditorProxy_FinishTextPreviewFunc finish;
};
std::unordered_map<InputMethod_TextEditorProxy *, Callbacks> callbacks;
InputMethod_TextEditorProxy *active = nullptr;
int64_t previews = 0, inserts = 0, finishes = 0, attached = 0, destroyed = 0;
int64_t lastAttach = -1;
int64_t lastPasteboard = -1;
void owner() {
  if (syscall(SYS_gettid) != getpid()) {
    set_fatal_message("Input method callback left the owner thread");
    std::abort();
  }
}
void insert(InputMethod_TextEditorProxy *proxy, const char16_t *text,
            size_t size) {
  owner();
  ++inserts;
  callbacks.at(proxy).insert(proxy, text, size);
}
int32_t preview(InputMethod_TextEditorProxy *proxy, const char16_t *text,
                size_t size, int32_t start, int32_t end) {
  owner();
  ++previews;
  return callbacks.at(proxy).preview(proxy, text, size, start, end);
}
void finish(InputMethod_TextEditorProxy *proxy) {
  owner();
  ++finishes;
  callbacks.at(proxy).finish(proxy);
}
} // namespace

extern "C" OH_UdmfData *OH_Pasteboard_GetData(OH_Pasteboard *board,
                                              int32_t *status) {
  static void *library = dlopen("libpasteboard.so", RTLD_NOW | RTLD_LOCAL);
  auto function = reinterpret_cast<decltype(&OH_Pasteboard_GetData)>(
      library ? dlsym(library, "OH_Pasteboard_GetData") : nullptr);
  if (!function) {
    set_fatal_message("OH_Pasteboard_GetData");
    std::abort();
  }
  auto *result = function(board, status);
  lastPasteboard = *status;
  return result;
}

extern "C" InputMethod_ErrorCode OH_InputMethodController_AttachWithUIContext(
    ArkUI_ContextHandle context, InputMethod_TextEditorProxy *proxy,
    InputMethod_AttachOptions *options, InputMethod_InputMethodProxy **input) {
  owner();
  Callbacks value{};
  OH_TextEditorProxy_GetInsertTextFunc(proxy, &value.insert);
  OH_TextEditorProxy_GetSetPreviewTextFunc(proxy, &value.preview);
  OH_TextEditorProxy_GetFinishTextPreviewFunc(proxy, &value.finish);
  callbacks[proxy] = value;
  OH_TextEditorProxy_SetInsertTextFunc(proxy, insert);
  OH_TextEditorProxy_SetSetPreviewTextFunc(proxy, preview);
  OH_TextEditorProxy_SetFinishTextPreviewFunc(proxy, finish);
  auto result = real<decltype(&OH_InputMethodController_AttachWithUIContext)>(
      "OH_InputMethodController_AttachWithUIContext")(context, proxy, options,
                                                      input);
  lastAttach = result;
  if (result == IME_ERR_OK) {
    active = proxy;
    ++attached;
  }
  return result;
}
extern "C" void OH_TextEditorProxy_Destroy(InputMethod_TextEditorProxy *proxy) {
  owner();
  if (active == proxy)
    active = nullptr;
  destroyed += callbacks.erase(proxy);
  real<decltype(&OH_TextEditorProxy_Destroy)>("OH_TextEditorProxy_Destroy")(
      proxy);
}
extern "C" int64_t hmos_input_metric(int32_t kind) {
  owner();
  switch (kind) {
  case 0:
    return previews;
  case 1:
    return inserts;
  case 2:
    return finishes;
  case 3:
    return attached;
  case 4:
    return destroyed;
  case 6:
    return lastAttach;
  case 7:
    return lastPasteboard;
  default:
    return active != nullptr;
  }
}
extern "C" int32_t hmos_input_probe(int32_t operation) {
  owner();
  if (!active)
    return -1;
  auto *proxy = active;
  switch (operation) {
  case 1: {
    OH_TextEditorProxy_DeleteForwardFunc callback;
    OH_TextEditorProxy_GetDeleteForwardFunc(proxy, &callback);
    callback(proxy, 1);
    break;
  }
  case 2: {
    OH_TextEditorProxy_DeleteBackwardFunc callback;
    OH_TextEditorProxy_GetDeleteBackwardFunc(proxy, &callback);
    callback(proxy, 1);
    break;
  }
  case 3: {
    OH_TextEditorProxy_HandleSetSelectionFunc callback;
    OH_TextEditorProxy_GetHandleSetSelectionFunc(proxy, &callback);
    callback(proxy, 3, 1);
    break;
  }
  case 4:
    insert(proxy, u"好", 1);
    break;
  case 5:
    if (preview(proxy, u"n", 1, -1, -1) != IME_ERR_OK ||
        preview(proxy, u"ni", 2, -1, -1) != IME_ERR_OK ||
        preview(proxy, u"你", 1, -1, -1) != IME_ERR_OK)
      return 5;
    finish(proxy);
    break;
  case 6: {
    OH_TextEditorProxy_GetLeftTextOfCursorFunc left;
    OH_TextEditorProxy_GetRightTextOfCursorFunc right;
    OH_TextEditorProxy_GetGetLeftTextOfCursorFunc(proxy, &left);
    OH_TextEditorProxy_GetGetRightTextOfCursorFunc(proxy, &right);
    char16_t text[4] = {0, 0, 0x1234, 0x5678};
    size_t size = 1;
    left(proxy, 1, text, &size);
    if (size != 0 || text[2] != 0x1234 || text[3] != 0x5678)
      return 61;
    size = 2;
    left(proxy, 2, text, &size);
    if (size != 2 || text[0] != 0xd83d || text[1] != 0xde00 ||
        text[2] != 0x1234)
      return 62;
    size = 1;
    right(proxy, 1, text, &size);
    if (size != 1 || text[0] != u'B')
      return 63;
    break;
  }
  case 7:
    if (preview(proxy, u"bad", 3, 2, 3) == IME_ERR_OK)
      return 7;
    break;
  case 8: {
    OH_TextEditorProxy_GetLeftTextOfCursorFunc left;
    OH_TextEditorProxy_GetGetLeftTextOfCursorFunc(proxy, &left);
    std::vector<char16_t> text(10002, 0x5678);
    size_t size = 10000;
    left(proxy, 10000, text.data(), &size);
    if (size != 10000 || text[0] != u'a' || text[9999] != u'a' ||
        text[10000] != 0x5678 || text[10001] != 0x5678)
      return 8;
    break;
  }
  case 9: {
    OH_TextEditorProxy_GetLeftTextOfCursorFunc left;
    OH_TextEditorProxy_GetTextIndexAtCursorFunc index;
    OH_TextEditorProxy_GetGetLeftTextOfCursorFunc(proxy, &left);
    OH_TextEditorProxy_GetGetTextIndexAtCursorFunc(proxy, &index);
    char16_t text[2] = {0, 0x5678};
    size_t size = 1;
    left(proxy, 1, text, &size);
    if (size != 1 || text[0] != u'你' || text[1] != 0x5678 ||
        index(proxy) != 10001)
      return 9;
    break;
  }
  default:
    return -2;
  }
  return 0;
}
