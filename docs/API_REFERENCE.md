# API reference

## Lua (API version 1)

Global table `Larp`. `Larp.API_VERSION` is `1`. All calls are made on the script
thread; no function blocks the game.

### `Larp.System`

| Call | Returns | Notes |
|---|---|---|
| `Larp.System.hasCapability(name)` | `boolean` | `false` for unknown names |
| `Larp.System.capabilities()` | `string[]` | Sorted |
| `Larp.System.version()` | `string` | Framework version |
| `Larp.System.lifecycle()` | `string` | `host_ready` today |

### `Larp.Log`

`info`, `warn`, `error`, `debug`, `trace` — each takes one string and writes a
line with subsystem `lua` and the mod ID. `print` is redirected to `info`.

### `Larp.Events`

```lua
local handle = Larp.Events.on("framework.ready", function(payload) end)
Larp.Events.off(handle)
```

Events emitted today: `framework.ready`, `framework.lifecycle`,
`framework.shutdown`, `mod.enabled`, `mod.reloaded`, `mod.error`. The names
`mod.disabled`, `game.ready`, `world.*`, `frame.update` and `input.*` are
declared but never emitted until a verified host hook exists. The payload is a
table.

### `Larp.OnUnload(callback)`

Runs `callback` once when the mod is unloaded: at a hot reload, a quarantine
unload or a clean exit. A second call replaces the first; `nil` clears it.

```lua
Larp.OnUnload(function() Larp.Storage.set("closed", "yes") end)
```

It runs on the script thread with a fresh instruction budget, before the mod's
timers and subscriptions are removed. An error is logged as
`unload callback failed: ...` and does not stop the unload. On a reload the new
version starts before the old version's callback runs. Keep it short.

### `Larp.Timer`

```lua
local token = Larp.Timer.after(1000, function() end)
Larp.Timer.every(5000, function() end)
Larp.Timer.cancel(token)
```

Milliseconds, 1..=86,400,000. One-shot timers release their slot after they run.
Repeating timers coalesce missed intervals. Runs are budgeted per tick.

### `Larp.Storage`

`set(key, value)`, `get(key)`, `remove(key)`. Keys: `a-z 0-9 . - _`, 1..=64
characters, no `..`. Values are strings, at most 64 KiB. Files live in
`mods/LarpHook/data/<mod id>/`; writes are atomic (temp file + rename).

### `Larp.Assets`

`read(name)` and `size(name)`. Reads a file the package ships, such as a model
or an image. `name` is relative to the package folder; absolute paths, drive
letters, backslashes and `..` are refused. `read` returns the bytes as a Lua
string, at most 64 MiB. `size` returns the byte count.

Both return `nil, "CODE: reason"` on failure: `PERMISSION_DENIED` when the
manifest does not set `assets = true`, `NOT_FOUND` for a missing file,
`LIMIT_EXCEEDED` for a file over 64 MiB, and `IO` for a read error.

```lua
local bytes, why = Larp.Assets.read("assets/part.glb")
if not bytes then
    Larp.Log.warn("no model: " .. why)
    return
end
Larp.Log.info("model bytes " .. #bytes)
```

Reading a file does not draw it. There is no model, mesh or render API yet.

### `Larp.Config`

Read-only snapshot of the mod's own optional `config.toml`, as nested tables.
The snapshot is taken at load. In development mode a saved `config.toml` reloads
the mod, so the new values arrive with the next load.

### `Larp.Diagnostics.info()`

`mod_id`, `version`, `api_version`, `errors`, `timers`, `subscriptions`,
`capabilities` (array).

### Not implemented (blocked or future)

`Larp.Input`, `Larp.UI`, `Larp.Player`, `Larp.World`, `Larp.Entity`,
`Larp.Vehicle`, `Larp.Camera`, `Larp.Weather`, `Larp.Time`, `Larp.Audio`.
They are absent, not stubs. Test with `hasCapability` before assuming anything.

### Error codes

`UNSUPPORTED`, `INVALID_ARGUMENT`, `INVALID_HANDLE`, `WORLD_NOT_READY`,
`WRONG_THREAD`, `PERMISSION_DENIED`, `QUEUE_FULL`, `TIMEOUT`,
`INCOMPATIBLE_BUILD`, `INTERNAL_ERROR`, `NOT_FOUND`, `IO`, `MANIFEST_INVALID`,
`DEPENDENCY_UNRESOLVED`, `LIMIT_EXCEEDED`.

An API error is raised as a Lua error whose text begins with `CODE: message`.
Use `pcall` and match the code. Errors never return invented data.

## C ABI

Header: `sdk/include/larphook.h`, types: `larphook_types.h`, helper:
`sdk/cpp/larphook.hpp`.

```c
typedef struct LarpHookAPI {
    uint32_t abi_version;   /* 1 */
    uint32_t struct_size;   /* 32 on x64 */
    void (*log)(uint32_t level, const char* message);
    uint32_t (*has_capability)(const char* name);
    const char* (*version)(void);
} LarpHookAPI;
```

Two ways to load a native plugin:

- `Larp\mods\<name>.dll`: the upstream loader loads it. LarpHook does not see
  it, so the plugin resolves `LarpHook_GetAPI` from `LarpHook.dll` itself and
  retries if it is not loaded yet. Init and shutdown are **not** called.
- `packages\<id>\` with `type = "native"` (needs
  `security.allow_native_packages = true`): LarpHook calls `LoadLibraryW`, then
  `LarpHook_PluginInit(api)`. A non-zero result rejects the package. At clean
  exit it calls `LarpHook_PluginShutdown()` in reverse load order and does not
  unload the DLL. The loader ran on Windows x64 with the example DLL; loading
  inside the game is **not tested**.

Rules:

- Reject a host when `abi_version != 1` or `struct_size < sizeof(LarpHookAPI)`.
- Strings are UTF-8, NUL-terminated. The host copies what it keeps.
- Calls run on the caller's thread; do not call from `DllMain`.
- The API pointer is valid until process exit.
- Native plugins are trusted code and have the game's privileges.
- The lifecycle exports are declared in `sdk/include/larphook.h`. Only package
  loading calls them.

## Rust

`larphook_host::GameHost` is the only game boundary:

```rust
fn build_info(&self) -> BuildInfo;
fn capabilities(&self) -> CapabilitySet;
fn lifecycle_state(&self) -> LifecycleState;
fn frame_info(&self) -> Result<FrameInfo, LarpError>;
fn player_snapshot(&self) -> Result<PlayerSnapshot, LarpError>;
fn submit_command(&self, command: GameCommand) -> Result<RequestId, LarpError>;
```

`DetachedHost` returns `UNSUPPORTED` for the last three. `MockHost` is a test
double and must never be shipped as a game adapter.
