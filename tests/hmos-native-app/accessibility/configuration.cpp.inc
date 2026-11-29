struct ConfigurationInput {
  double textScale;
  int32_t dark, reduced, rtl;
  double top, left, bottom, right;
  const char *language;
  int64_t languageLength;
};
napi_value configuration(napi_env env, napi_callback_info info) {
  size_t count = 9;
  napi_value args[9];
  ConfigurationInput value{};
  bool dark = false, reduced = false, rtl = false;
  size_t length = 0;
  if (napi_get_cb_info(env, info, &count, args, nullptr, nullptr) != napi_ok ||
      count != 9 ||
      napi_get_value_double(env, args[0], &value.textScale) != napi_ok ||
      napi_get_value_bool(env, args[1], &dark) != napi_ok ||
      napi_get_value_bool(env, args[2], &reduced) != napi_ok ||
      napi_get_value_bool(env, args[3], &rtl) != napi_ok ||
      napi_get_value_string_utf8(env, args[4], nullptr, 0, &length) !=
          napi_ok ||
      napi_get_value_double(env, args[5], &value.top) != napi_ok ||
      napi_get_value_double(env, args[6], &value.left) != napi_ok ||
      napi_get_value_double(env, args[7], &value.bottom) != napi_ok ||
      napi_get_value_double(env, args[8], &value.right) != napi_ok) {
    napi_throw_error(env, nullptr, "Invalid configuration");
    return nullptr;
  }
  std::string language(length + 1, '\0');
  if (napi_get_value_string_utf8(env, args[4], language.data(), language.size(),
                                 &length) != napi_ok)
    return nullptr;
  value.dark = dark;
  value.reduced = reduced;
  value.rtl = rtl;
  value.language = language.data();
  value.languageLength = static_cast<int64_t>(length);
  return report(env, 22, 0, 0, &value);
}
