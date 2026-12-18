extern int count;
__attribute__((constructor)) static void bump(void) { count++; }
