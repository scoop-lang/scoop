
/* The Microsoft CRT does not process LLD's version-2 pseudo-relocations.
 * These are data pointer initializers. Code uses a local pointer constant
 * and never needs to be made writable. Run before user CRT constructors.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <string.h>

extern const IMAGE_DOS_HEADER __ImageBase;
extern const uint32_t __RUNTIME_PSEUDO_RELOC_LIST__[];
extern const uint32_t __RUNTIME_PSEUDO_RELOC_LIST_END__[];

int __cdecl _pei386_runtime_relocator(void) {
    const uint32_t *p = __RUNTIME_PSEUDO_RELOC_LIST__;
    const uint32_t *end = __RUNTIME_PSEUDO_RELOC_LIST_END__;
    if (p == end)
        return 0;
    if (p[0] || p[1] || p[2] != 1)
        return 1;
    uintptr_t base = (uintptr_t)&__ImageBase;
    for (p += 3; p != end; p += 3) {
        if (p[2] != 64)
            return 1;
        uintptr_t slot = base + p[0];
        void *target = (void *)(base + p[1]);
        uintptr_t address, value;
        memcpy(&address, (const void *)slot, sizeof address);
        memcpy(&value, target, sizeof value);
        /* LLD initially bound this word to the IAT slot plus its addend. */
        value += address - slot;
        DWORD previous, unused;
        if (!VirtualProtect(target, sizeof value, PAGE_READWRITE, &previous))
            return 1;
        memcpy(target, &value, sizeof value);
        if (!VirtualProtect(target, sizeof value, previous, &unused))
            return 1;
    }
    return 0;
}

#pragma section(".CRT$XIB", long, read)
__declspec(allocate(".CRT$XIB")) int (__cdecl *const scoop_import_initializer)(void) =
    _pei386_runtime_relocator;
