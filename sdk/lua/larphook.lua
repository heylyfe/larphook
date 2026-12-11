--- LarpHook Lua API annotations (API version 1).
--- Put this file next to your scripts (or in your editor's library path) for
--- autocomplete and hover documentation. It is not executed by the framework.

---@class LarpLog
---@field info fun(message: string)
---@field warn fun(message: string)
---@field error fun(message: string)
---@field debug fun(message: string)
---@field trace fun(message: string)

---@class LarpSystem
---@field hasCapability fun(name: string): boolean
---@field capabilities fun(): string[]
---@field version fun(): string
---@field lifecycle fun(): string

---@class LarpEvents
---@field on fun(event: string, callback: fun(payload: table)): integer
---@field off fun(callback_id: integer)

---@class LarpTimer
---@field after fun(delay_ms: integer, callback: fun()): integer
---@field every fun(interval_ms: integer, callback: fun()): integer
---@field cancel fun(token: integer)

---@class LarpStorage
---@field set fun(key: string, value: string): boolean
---@field get fun(key: string): string|nil
---@field remove fun(key: string): boolean

---@class LarpDiagnostics
---@field info fun(): table

---@class Larp
---@field API_VERSION integer
---@field VERSION string
---@field MOD_ID string
---@field Log LarpLog
---@field System LarpSystem
---@field Events LarpEvents
---@field OnUnload fun(callback: fun())
---@field Timer LarpTimer
---@field Storage LarpStorage
---@field Diagnostics LarpDiagnostics
---@field Config table

---@type Larp
Larp = {}
