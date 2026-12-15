# API reference

Every Lua name is also on one page with a filter box and a copy button:
[api.html](api.html). That page is generated from
`crates/larphook-lua/src/api.rs`, and a test fails when the page and the Lua
state disagree.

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

### `Larp.Audio`

```lua
local handle, why = Larp.Audio.play("sounds/click.ogg", { volume = 0.8, looping = false })
Larp.Audio.stop(handle)
Larp.Audio.setMasterVolume(0.5)
Larp.Audio.masterVolume()
```

`play` returns a handle, or `nil, "CODE: reason"`. `volume` is 0.0..=1.0
(default 1.0) and `looping` is a boolean (default false). `stop` returns `true`
or `nil, reason`; a handle the mod does not own gives `INVALID_HANDLE`.
`setMasterVolume` takes 0.0..=1.0; `masterVolume` returns the current value.

Needs `audio = true` in `mod.toml` (default off) and the `audio` capability.
Without either, the call returns `nil, "PERMISSION_DENIED: ..."` or
`nil, "UNSUPPORTED: ..."` and nothing is played. Names go through the same
safe package resolution as `Larp.Assets`: relative, no `..`, no drive letters,
no backslashes. A missing file gives `NOT_FOUND`.

**No sound comes out yet.** The game exposes no audio hook, so the only backend
is a null backend that records calls. Real playback needs a game host that
implements `larphook_host::AudioHost`. Unloading a mod stops the sounds it
started.

### `Larp.UI`

```lua
local id, why = Larp.UI.prompt({
    label = "Open door",
    distance = 2.5,
    on_activate = function() Larp.Log.info("opened") end,
})
local list = Larp.UI.prompts()   -- { { id = , label = , distance = }, ... }
Larp.UI.removePrompt(id)
```

`prompt` registers a prompt and returns its id, or `nil, "CODE: reason"`.
`label` is 1..=80 characters, `distance` is 0..=50 metres, `on_activate` is a
function. `prompts` lists only the caller's prompts. `removePrompt` returns
`true` or `nil, reason`; an unknown id gives `INVALID_HANDLE`. Unloading the mod
removes every prompt it registered.

Needs `"ui.prompts" = true` in `mod.toml` (default off) and the `ui.prompts`
capability. The callback runs on the script thread with the normal instruction
budget when the host reports an activation.

**Nothing is drawn yet.** The game exposes no draw hook, so the only backend is
a null backend that records prompts. An on-screen prompt needs a game host that
implements `larphook_host::UiHost`.

### `Larp.Config`

Read-only snapshot of the mod's own optional `config.toml`, as nested tables.
The snapshot is taken at load. In development mode a saved `config.toml` reloads
the mod, so the new values arrive with the next load.

### `Larp.Diagnostics.info()`

`mod_id`, `version`, `api_version`, `errors`, `timers`, `subscriptions`,
`capabilities` (array).

### Not available inside LarpCity yet

LarpCity v1.3.1 gives mods no callbacks: no draw, audio, prompt, frame, input
or game-state interface (`docs/UPSTREAM_ANALYSIS.md`). In the real loader:

- `Larp.Draw` (`text`, `rect`, `clear`), `Larp.World` (`player`, `get`) and
  `Larp.Input` (`isDown`, `mouse`) exist but refuse every call with
  `UNSUPPORTED`.
- `Larp.OnFrame` never calls back because no frame tick is delivered.
- `Larp.UI` records prompts and draws nothing; `Larp.Audio` records calls and
  plays nothing. Both refuse a call when their permission or capability is off.
- `Larp.Time.now()` works from the loader's own clock; it does not read game
  time.
- `Larp.Player`, `Larp.Entity`, `Larp.Vehicle`, `Larp.Camera` and
  `Larp.Weather` are absent, not stubs.

Only `larphook-cli mock` and `larphook-cli run` (with a stand-in host) make
draw, world, input and frame calls do something. Test with `hasCapability`
before you assume anything.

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

- `Larp\mods\<name>.dll`: LarpCity's loader calls `LoadLibraryW` on it and
  expects no export, only `DllMain`. LarpHook does not see it as a package, so
  the plugin resolves `LarpHook_GetAPI` from `larphook.dll` itself and retries
  if it is not loaded yet (mods load in file-name order). Init and shutdown are
  **not** called.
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
