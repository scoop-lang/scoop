extern const char *zlibVersion(void);
int leaf(void) { return zlibVersion() ? 40 : 0; }
