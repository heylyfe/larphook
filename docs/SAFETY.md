# Unsafe code audit

All unsafe code in the workspace is listed here. The count is checked by
`cargo test`: `crates/larphook-core/tests/safety.rs` counts the `unsafe` tokens
in `crates/**/*.rs` and fails when the number is not the one on this page. A new
block therefore cannot be added quietly: the author must add a line here that
says what the block is for.

## How the count works

- Every `.rs` file under `crates/` is read.
- A line whose first characters are `//` is a comment and does not count.
- Every other line counts each whole-word `unsafe` token. That covers
  `unsafe {}`, `unsafe fn`, `unsafe extern`, `#[unsafe(no_mangle)]` and
  `unsafe impl`.
- The lint name `unsafe_op_in_unsafe_fn` is not a token occurrence and is not
  counted.

Total unsafe occurrences: 64

## Where they are

### `crates/larphook-core/src/abi.rs` (11)

| Line | Purpose |
|---|---|
| 26 | `log` field: the host callback takes a raw C string, so its type is unsafe. |
| 28 | `has_capability` field: the callback takes a raw C string name. |
| 31 | `version` field: the callback returns a raw pointer owned by the host. |
| 36 | `log` parameter of the constructor, same unsafe signature. |
| 37 | `has_capability` parameter, same unsafe signature. |
| 38 | `version` parameter, same unsafe signature. |
| 64 | Calls the host `log` pointer with a live `CString` and checks nothing after the call. |
| 71 | Calls the host `has_capability` pointer with a live `CString`. |
| 85 | Test-only host `log` function with a C signature. |
| 89 | Test-only host `has_capability` function with a C signature. |
| 93 | Test-only host `version` function that returns a static pointer. |

### `crates/larphook-dll/src/lib.rs` (9)

| Line | Purpose |
|---|---|
| 87 | `unsafe extern "system"` block that imports `OutputDebugStringW` for the debug output fallback. |
| 97 | Calls `OutputDebugStringW` with a live NUL-terminated UTF-16 string. |
| 112 | `#[unsafe(no_mangle)]` keeps the exported `DllMain` name that Windows calls. |
| 118 | Calls `DisableThreadLibraryCalls` from `DllMain`, a Win32 call. |
| 129 | Calls `module_path` with the module handle to find the log path after the startup thread fails. |
| 154 | Calls `module_path` with the module handle Windows gave to `DllMain` to find the DLL path. |
| 178 | `#[unsafe(no_mangle)]` keeps the exported plugin entry name. |
| 258 | Test-only `unsafe extern "system"` block that imports `LoadLibraryW` for the in-process DLL tests. |
| 327 | Test-only call to `LoadLibraryW` with a live NUL-terminated path to the built DLL. |

### `crates/larphook-host/src/native.rs` (6)

These are test-only host callbacks with C signatures: `log_fn` (160),
`capability` (161), `version` (164), and the second fixture's `log_fn2` (241),
`capability2` (242), `version2` (245). Each one exists so a test can build a
real `LarpHookApiV1` without a game.

### `crates/larphook-runtime/src/lib.rs` (5)

| Line | Purpose |
|---|---|
| 52 | Exported `api_log`: reads a raw C string from the host. |
| 59 | `CStr::from_ptr` reads the host string up to its NUL byte. |
| 74 | Exported `api_has_capability`: reads a raw C string from the host. |
| 80 | `CStr::from_ptr` reads the capability name. |
| 92 | Exported `api_version`: returns a pointer to a `'static` `CString`. |

### `crates/larphook-runtime/src/tests.rs` (1)

| Line | Purpose |
|---|---|
| 391 | Reads the static string that `api_version` returns, to prove its contents. |

### `crates/larphook-runtime/tests/native.rs` (4)

Test-only plugin callbacks: `log` (210), `CStr::from_ptr` inside it (215),
`capability` (221) and `version` (225). They exist so the native loading path
can be tested without a real mod DLL.

### `crates/larphook-win/src/lib.rs` (28)

| Line | Purpose |
|---|---|
| 16 | `unsafe extern "system"` block that imports the Win32 load functions. |
| 26 | `InitFn`: plugin init takes a pointer to the API table. |
| 27 | `ShutdownFn`: plugin shutdown function type. |
| 41 | `unsafe impl Send for WinPlugin`: the handle is used from the loading thread only; the promise is written beside it. |
| 50 | Calls a mod's init function through its function pointer. |
| 61 | Calls a mod's shutdown function. |
| 74 | `LoadLibraryW` loads the mod DLL. |
| 77 | `GetLastError` reads the error after a failed load. |
| 81 | `GetProcAddress` finds the init symbol. |
| 82 | `GetProcAddress` finds the shutdown symbol. |
| 88 | `transmute` turns the init symbol into `InitFn`. |
| 90 | `transmute` turns the shutdown symbol into `ShutdownFn`. |
| 99 | `disable_thread_library_calls`: its body calls Win32. |
| 101 | `DisableThreadLibraryCalls(module)`. |
| 111 | `module_path`: its body calls Win32 with the handle from `DllMain`. |
| 116 | `module_file(module)` reads that module's path. |
| 123 | `module_file`: its body calls Win32. |
| 128 | `GetModuleFileNameW` writes the module or process path into a large buffer. |
| 140 | `process_path` asks `GetModuleFileNameW(NULL, ...)` for the process executable path. |
| 158 | `CreateMutexW` claims the one runtime slot for this Larp folder in this process. |
| 163 | `GetLastError` checks whether the named mutex already existed. |
| 166 | `CloseHandle` closes a duplicate mutex handle; the first handle stays open until the process exits. |
| 190 | Second `unsafe extern "system"` block for the version APIs. |
| 216 | `GetFileVersionInfoSizeW` asks for the version block size. |
| 222 | `GetFileVersionInfoW` fills the version block. |
| 249 | Block that calls `VerQueryValueW` for the language and code page. |
| 266 | `VerQueryValueW` reads one value from the block. |
| 274 | `slice::from_raw_parts` reads the UTF-16 string that Win32 returned. |

## What was removed

Nothing. Every listed occurrence either crosses the Win32 or C ABI, calls a
host or mod function pointer, or reads a raw pointer that Win32 owns. Removing
one would mean changing the ABI or copying data differently, not deleting work.
The audit found no block that was unnecessary or that could become safe.

## What the DLL writes at startup

The DLL finds its own path from the module handle Windows gives to `DllMain`.
It never uses the current working directory or `argv[0]`. All files it writes
are under the LarpHook folder in the mods folder, for example
`Larp\mods\LarpHook\logs\larphook.log`, `data\session.json` and the package
storage files. A DLL in `Larp\bin\mods` maps back to `Larp\mods\LarpHook`.

At startup the DLL writes one `loaded` line to `larphook.log` with the loader
version, the full DLL path, the full process path from
`GetModuleFileNameW(NULL, ...)` and the time. At process exit it tries to
append a final `shutdown` line to the same log path. That append takes no
logger lock, catches every error and does not run for a plain `FreeLibrary`
unload. All of these writes stay in the LarpHook log folder.

If a folder or the log file cannot be written, startup continues without it.
There is no fallback to the working directory or the system temp folder, so
the DLL never writes outside the mods folder. `DllMain` always returns TRUE.
A second copy of the DLL under the same Larp folder starts no second runtime.

## What `install` and `uninstall` may write

These two commands are the only ones that change a mod folder while the game
is not running. They write under `<Larp>/mods/LarpHook/` and nowhere else:

- `install` reads the package file, unpacks it into `packages/.staging-<id>`,
  then moves that folder to `packages/<mod id>/` in one step. When a version
  is replaced, the old folder goes to `packages/.backup/` first and comes back
  if the move fails. Nothing outside `packages/` is written.
- `uninstall` removes `packages/<mod id>/` and `data/<mod id>/`. It keeps no
  copy and writes nothing else.

Both refuse before writing when a check fails. Neither starts the game, loads a
mod script, or changes `config.toml`, `trusted-keys.toml` or the log.

## The trust store

The trust store is `<Larp>/mods/LarpHook/trusted-keys.toml`: the list of
ed25519 public keys the loader accepts a signature from. The loader reads it at
start and on every reload. It holds no secret: each entry is a key id, 32
public bytes, an optional name and the day it was added.

`larphook-cli trust list` reads it and writes nothing.

`larphook-cli trust add` and `trust remove` change that one file and nothing
else. `add` parses the key first and refuses bytes that are not an ed25519
point, so a typo cannot become a trusted key. `remove` reads every installed
package first and says plainly which ones are signed by that key and will
report as `unknown key` (or, with `signature = "require"`, will not load).

Saving writes a temporary file next to the store and moves it into place in
one step, so an interrupted write leaves the old store intact.

## Turning one mod off

`larphook-cli disable <mod id>` adds one id to `[mods] disabled` in
`<Larp>/mods/LarpHook/config.toml`, and `larphook-cli enable <mod id>` removes
it. Those are the only writes: the command does not touch the package folder,
the storage folder, the trust store or any other setting in the config. It
parses the config first and refuses, with the file left as it was, when the
config has a problem; the rest of the config is written back unchanged.

The loader reads the list at start and skips those ids, so a turned-off mod is
still installed and can be turned on again. `ls` prints
`off (disabled by you)` for it and does not count it as a failure, because you
turned it off on purpose. A mod turned off this way cannot run either: the
loader never opens its script.

## Rules for a new block

1. Prefer safe code. A new block needs a reason that this list can state in one
   line.
2. Put the block as close to the unsafe operation as possible; do not wrap a
   whole function when one call needs it.
3. Add the line here, raise the total, and say what makes the block sound.
4. Run `cargo test -p larphook-core --test safety`.
