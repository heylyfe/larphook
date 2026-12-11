// Minimal native LarpHook package plugin.
//
// Build on Windows x64 with the MSVC toolchain and CMake. Copy the DLL and
// mod.toml into:
//
//   Larp\mods\LarpHook\packages\native.example\
//
// and set `security.allow_native_packages = true` in
// `Larp\mods\LarpHook\config.toml`. LarpHook loads the DLL, calls
// `LarpHook_PluginInit` with the API and calls `LarpHook_PluginShutdown` at
// clean exit. Do not start threads in DllMain.
//
// Builds on Windows x64. The loader calls init and shutdown for this DLL; loading
// inside the game is not tested.
//
// Native plugins run with the game's privileges. They are trusted code and
// cannot be sandboxed by LarpHook.

#include "larphook.h"

static const LarpHookAPI* g_api = nullptr;

extern "C" __declspec(dllexport) uint32_t LarpHook_PluginInit(const LarpHookAPI* api) {
    if (api == nullptr || api->abi_version != LARPHOOK_API_VERSION ||
        api->struct_size < sizeof(LarpHookAPI)) {
        return 1;
    }
    g_api = api;
    api->log(LARPHOOK_LOG_INFO, "native example started");
    api->log(LARPHOOK_LOG_INFO,
             api->has_capability("lua") ? "lua capability available" : "lua unavailable");
    return 0;
}

extern "C" __declspec(dllexport) void LarpHook_PluginShutdown(void) {
    if (g_api != nullptr) {
        g_api->log(LARPHOOK_LOG_INFO, "native example stopped");
        g_api = nullptr;
    }
}
