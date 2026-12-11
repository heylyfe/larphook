// Native plugin template. See docs/API_REFERENCE.md for the ABI rules.
#include "larphook.h"

static const LarpHookAPI* g_api = nullptr;

extern "C" __declspec(dllexport) uint32_t LarpHook_PluginInit(const LarpHookAPI* api) {
    if (api == nullptr || api->abi_version != LARPHOOK_API_VERSION ||
        api->struct_size < sizeof(LarpHookAPI)) {
        return 1;
    }
    g_api = api;
    g_api->log(LARPHOOK_LOG_INFO, "plugin template started");
    return 0;
}

extern "C" __declspec(dllexport) void LarpHook_PluginShutdown(void) {
    if (g_api != nullptr) {
        g_api->log(LARPHOOK_LOG_INFO, "plugin template stopped");
        g_api = nullptr;
    }
}
