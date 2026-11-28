#include <cstdint>
#include <stdexcept>
#include <string>

static thread_local int32_t calls;

extern "C" int32_t scoop_hmos_cpp_probe(int32_t value) {
    ++calls;
    try {
        throw std::runtime_error("hmos");
    } catch (const std::exception &error) {
        return value + calls + static_cast<int32_t>(std::string(error.what()).size());
    }
}
