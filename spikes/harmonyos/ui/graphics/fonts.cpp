#include "include/ports/SkFontMgr_directory.h"
#include "native/shared/text.h"

sk_sp<SkFontMgr> st_system_fonts() {
  return SkFontMgr_New_Custom_Directory("/system/fonts");
}

SkString st_system_family(int category) {
  static const char *families[] = {"HarmonyOS Sans", "Noto Serif",
                                   "Noto Sans Mono"};
  if (category < 0 || category >= 3)
    throw std::invalid_argument("invalid system font category");
  return SkString(families[category]);
}

std::vector<sk_sp<SkTypeface>> st_data_faces(const sk_sp<SkFontMgr> &system,
                                             const sk_sp<SkData> &data,
                                             int first, int count) {
  std::vector<sk_sp<SkTypeface>> result;
  for (int index = 0; index < count; ++index) {
    auto face = system->makeFromData(data, first + index);
    if (!face)
      return {};
    result.push_back(std::move(face));
  }
  return result;
}
