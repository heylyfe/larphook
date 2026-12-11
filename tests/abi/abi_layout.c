/* Compile-time check that the published header matches the Rust layout.
 * Built by CI with: cc -std=c11 -I sdk/include tests/abi/abi_layout.c
 */
#include "larphook.h"

#include <stddef.h>

_Static_assert(LARPHOOK_API_VERSION == 1u, "API version");
_Static_assert(sizeof(LarpHookAPI) == 32, "LarpHookAPI must be 32 bytes on x64");
_Static_assert(offsetof(LarpHookAPI, abi_version) == 0, "abi_version offset");
_Static_assert(offsetof(LarpHookAPI, struct_size) == 4, "struct_size offset");
_Static_assert(offsetof(LarpHookAPI, log) == 8, "log offset");
_Static_assert(offsetof(LarpHookAPI, has_capability) == 16, "has_capability offset");
_Static_assert(offsetof(LarpHookAPI, version) == 24, "version offset");

int main(void) {
    return 0;
}
