extern int tail(void);
extern int root_offset(void);
int root_value(void) { return tail() + root_offset(); }
