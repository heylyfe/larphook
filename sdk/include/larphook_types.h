/* LarpHook C ABI types. Version 1.
 *
 * This file is the public contract. Do not reorder fields: native plugins and
 * the host are compiled separately. New fields are appended and the host
 * reports the larger struct_size.
 */
#ifndef LARPHOOK_TYPES_H
#define LARPHOOK_TYPES_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define LARPHOOK_API_VERSION 1u

typedef enum LarpHookLogLevel {
    LARPHOOK_LOG_ERROR = 0,
    LARPHOOK_LOG_WARN  = 1,
    LARPHOOK_LOG_INFO  = 2,
    LARPHOOK_LOG_DEBUG = 3,
    LARPHOOK_LOG_TRACE = 4
} LarpHookLogLevel;

typedef struct LarpHookAPI {
    uint32_t abi_version;   /* offset 0  */
    uint32_t struct_size;   /* offset 4  */
    /* Write one UTF-8 line to the LarpHook log. The host copies it. */
    void (*log)(uint32_t level, const char* message);          /* offset 8  */
    /* 1 when the capability exists, 0 for unknown or unavailable. */
    uint32_t (*has_capability)(const char* name);              /* offset 16 */
    /* NUL-terminated framework version, valid for the whole process. */
    const char* (*version)(void);                              /* offset 24 */
} LarpHookAPI;

typedef uint32_t (*LarpHookPluginInitFn)(const LarpHookAPI* api);
typedef void (*LarpHookPluginShutdownFn)(void);

#ifdef __cplusplus
}
#endif

#endif /* LARPHOOK_TYPES_H */
