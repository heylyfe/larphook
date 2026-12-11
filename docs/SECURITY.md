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

## What the framework refuses

- Path traversal, absolute paths, drive letters, backslashes and NUL bytes in
  package entries, entries and storage keys.
- Symbolic-link entries in `.larpmod` archives.
- Archives above 4,096 files, 64 MiB per file or 256 MiB total.
- Native packages in `packages/` unless `security.allow_native_packages = true`.
  Such code is not sandboxed: loading it runs code in the game process.
- Network permission unless the user enables it, and there is no network API.
- Auto-execution of downloaded packages: installation is an explicit command.
- Administrator rights, antivirus changes, authentication or licensing bypass.

## Installation safety

`tools/install.ps1`:

1. Refuses to run while `larp` is running.
2. Requires `bin\larp.exe` in the target folder.
3. Backs up every file it replaces into `mods\LarpHook\.install-backup-<stamp>\`.
4. Copies `LarpHook.dll`, `config.toml`, `compatibility.toml`.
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
