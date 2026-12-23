// Keep a private copy of a symbol also imported by libroot_value.so.
__attribute__((visibility("hidden"))) int root_offset(void) { return 5; }
int private_offset(void) { return root_offset(); }
