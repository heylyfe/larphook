# Security

## Trust model

- **Lua mods are untrusted and limited.** Separate state, no file or process
  access, no network, memory and instruction limits, timer and subscription caps.
  Isolation is a safety measure, not a proof: a script can still spend its full
  budget every tick.
- **Native plugins are trusted.** They run inside the game process with its
  privileges. LarpHook cannot sandbox them. The ABI only controls the interface,
  not the code.
- **The game and its files are never modified.** No proxy DLL, no executable
  replacement, no asset edits, no memory writes.

## Limits for files a stranger wrote

Every input below is checked before it is parsed or written. A refusal is one
sentence with a stable error code, and a refused archive leaves no file in
`packages/`.

| Input | Checked limit |
|---|---|
| `.larpmod` entries | 4,096 entries |
| one unpacked file | 64 MiB |
| one unpacked archive | 256 MiB |
| one entry path | 512 bytes total, 255 bytes per part |
| `mod.toml` | 32 KiB |
| bracket nesting in any TOML | 32 |
| `signature.toml` | 1 MiB, 4,096 signed files |
| `trusted-keys.toml` | 1 MiB, 256 keys |
| `compatibility.toml` | 64 KiB, 64 capability flags |
| `config.toml` | 64 KiB |
| one asset through `Larp.Assets.read` | 64 MiB, name 512 bytes |
| `mod.toml` fields | name 80, description 1000, author 200, entry 260, version range 200, 64 dependencies per table |
| signature or trust-store hex | key 32 bytes, signature 64 bytes |
| `build` fields in `compatibility.toml` | 200 bytes each |

A TOML file that is too large, holds a NUL byte or nests brackets past the
limit is refused before the parser touches it. A signature path must stay
inside the package.

## What the framework refuses

- Path traversal, absolute paths, drive letters, backslashes and NUL bytes in
  package entries, entries and storage keys.
- Symbolic-link entries in `.larpmod` archives, and symbolic-link assets.
- Duplicate entry names, including names that differ only by case, a name used
  as both a file and a folder, and one entry inside another file.
- Names that end a part with a dot or a space, and names Windows reserves
  (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`).
- Archives above 4,096 files, 64 MiB per file or 256 MiB total.
- A `mod.toml`, `signature.toml` or trust store over its limit, a deeply nested
  table, a signature blob of the wrong length, and a signature that lists one
  file twice.
- Native packages in `packages/` unless `security.allow_native_packages = true`.
  Such code is not sandboxed: loading it runs code in the game process.
- Network permission unless the user enables it, and there is no network API.
- A package that is unsigned, signed by an unknown key or changed when
  `compatibility.toml` sets `signature = "require"`.
- Auto-execution of downloaded packages: installation is an explicit command.
- Administrator rights, antivirus changes, authentication or licensing bypass.

## Package signing: what it proves and what it does not

A `.larpmod` can carry an ed25519 signature. The block covers the path and
SHA-256 hash of every shipped file, so a changed file, an added file or a
missing file breaks it.

- A signature proves **which key signed a package** and that the signed files
  did not change after signing.
- A signature does **not** prove the code is safe. A trusted key can sign
  hostile code. Read the Lua and check the permissions before you trust a key.
- The framework does not decide who to trust. You add a public key to
  `trusted-keys.toml` with `larphook-cli mods trust <public-key-file>`.
- `signature.toml` itself and the user's `config.toml` are not covered. The
  config file belongs to the player, so an edit does not break a signature.
- The private key is never logged and never read by the loader. Keep it out of
  every package and out of version control.

The policy in `compatibility.toml` decides what happens at load: `off` does not
check, `warn` loads the package and writes one log line, `require` refuses it
with a clear error and no panic.

## Executable hash pinning

`compatibility.toml` can pin the SHA-256 of the game executable. The loader
hashes `<Larp>\bin\larp.exe` in 64 KiB chunks, so a large executable is never
read into memory whole, and compares the result with `[build]
executable_sha256`. `exe_hash` decides what happens:

- `off`: the file is not read and no hash is checked.
- `warn` (default): a different hash, or a missing file, writes one line to the
  log and the game starts as before.
- `require`: a different hash stops startup with `INCOMPATIBLE_BUILD` and a
  clear message. A missing file still only warns, because a broken install
  must never be refused for an absent file.

The pin proves the executable is the one whose hash was written down. It does
not prove the file is trustworthy: read the hash from your own install with
`larphook-cli verify-executable --root <Larp folder>`.

## Native plugin guard

Every native plugin call (`LarpHook_PluginInit` and `LarpHook_PluginShutdown`)
runs inside a Rust panic guard. A panic is caught, logged once with the plugin
id, the plugin is marked failed, and a second call is refused with an error
instead of running it again. The other mods keep running and the loader stays
up.

This is a guard, not a sandbox. An illegal instruction, a stack overflow or a
hard memory fault inside native code still kills the game process. Nothing can
recover the process after that. Enable `security.allow_native_packages` only
for code you trust.

## Installation safety

`tools/install.ps1`:

1. Refuses to run while `larp` is running.
2. Requires `bin\larp.exe` in the target folder.
3. Backs up every file it replaces into `mods\LarpHook\.install-backup-<stamp>\`.
4. Copies `larphook.dll`, `config.toml`, `compatibility.toml`.
5. Does not touch `packages/`, `data/`, `logs/` or other mods.
6. Records every installed path in `.installed-files.txt`.

`tools/uninstall.ps1` removes only paths from that record, keeps user data
unless `-PurgeData` is given, and restores backups when present.

## Recovery

- A `LARP_NO_MODS=1` launch bypasses all mods; LarpHook never removes that.
- `framework.safe_mode = true` loads no packages.
- Broken config is moved aside, never deleted.
- An unclean session is reported; no mod is blamed automatically.
- Repeated Lua errors quarantine the mod.

Native crashes cannot be recovered. Process-level corruption after a native
fault is not something this framework pretends to survive.

## Reporting

`larphook-cli export-diagnostics` writes a ZIP with framework logs, the session
record, config and build summary. Mod data folders, packages, saves and
credentials are excluded.
