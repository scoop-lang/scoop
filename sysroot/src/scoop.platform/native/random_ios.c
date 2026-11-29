#include "random.h"
#include <Security/SecRandom.h>
#include <errno.h>

struct ScoopPlatformEntropy scoop_platform_entropy(void *data, int64_t count) {
    if (count < 0)
        return (struct ScoopPlatformEntropy){-1, EINVAL};
    if (count == 0)
        return (struct ScoopPlatformEntropy){0, 0};
    if (SecRandomCopyBytes(kSecRandomDefault, (size_t)count, data) != 0)
        return (struct ScoopPlatformEntropy){-1, EIO};
    return (struct ScoopPlatformEntropy){count, 0};
}
