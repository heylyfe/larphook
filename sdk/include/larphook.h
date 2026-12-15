/* LarpHook native plugin SDK. Version 1.
 *
 * A native plugin is a Windows DLL. There are two ways to load one:
 *
 * 1. `Larp\mods\<name>.dll`: the upstream loader loads it. LarpHook does not
 *    see it, so it must resolve `LarpHook_GetAPI` from the loaded
 *    `larphook.dll` itself:
 *
 *        HMODULE host = GetModuleHandleW(L"larphook.dll");
 *        LarpHookGetApiFn get = (LarpHookGetApiFn)GetProcAddress(host, "LarpHook_GetAPI");
 *
 *    If larphook.dll is not loaded yet (mods load in name order), wait and retry.
 *    `LarpHook_PluginInit` / `LarpHook_PluginShutdown` are not called for these.
 *
 * 2. A native package in `LarpHook\packages\<id>\` with `type = "native"`:
 *    LarpHook loads the DLL and calls `LarpHook_PluginInit(api)` once. A non-zero
 *    result rejects the package. At clean shutdown it calls
 *    `LarpHook_PluginShutdown()` in reverse load order. The DLL stays loaded.
 *    This needs `security.allow_native_packages = true`.
 *    The loader ran on Windows x64 with the example DLL; loading inside the game
 *    is not tested.
 *
 * Native plugins run with the full privileges of the game process and cannot
 * be sandboxed. Only install plugins you trust.
 *
 * ABI rules:
 *  - The host and plugin are built separately, so only this C layout crosses.
 *  - Check abi_version == LARPHOOK_API_VERSION and struct_size >= sizeof.
 *  - Strings are UTF-8 and NUL-terminated. The host copies what it keeps.
 *  - Calls happen on the caller's thread. Do not call from DllMain.
 *  - The API pointer stays valid until process exit.
 */
#ifndef LARPHOOK_H
#define LARPHOOK_H

#include "larphook_types.h"

/* A plugin exports these two functions from its DLL. The export attribute
 * must be on the declaration and on the definition, or MSVC reports a
 * linkage mismatch. */
#if defined(_WIN32) && defined(__cplusplus)
#define LARPHOOK_PLUGIN_EXPORT extern "C" __declspec(dllexport)
#elif defined(_WIN32)
#define LARPHOOK_PLUGIN_EXPORT __declspec(dllexport)
#elif defined(__cplusplus)
#define LARPHOOK_PLUGIN_EXPORT extern "C"
#else
#define LARPHOOK_PLUGIN_EXPORT
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef const LarpHookAPI* (*LarpHookGetApiFn)(void);

/* Package exports. Return 0 from init to accept the API. */
LARPHOOK_PLUGIN_EXPORT uint32_t LarpHook_PluginInit(const LarpHookAPI* api);
LARPHOOK_PLUGIN_EXPORT void LarpHook_PluginShutdown(void);

#ifdef __cplusplus
}
#endif

#endif /* LARPHOOK_H */
