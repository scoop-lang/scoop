extern "C" void unavailable_host_function();
struct Unused { Unused() { unavailable_host_function(); } };
static Unused unused;
