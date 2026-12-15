# Security and trust model

Status: read this before running a mod you did not write.

## Short version

- **Native mods are fully trusted.** A DLL in `Larp\mods\` or a native package
  runs with all the rights of the game process. Nothing in LarpHook can
  sandbox it.
- **Lua mods are limited, not sandboxed against a hostile host.** The Lua
  runtime restricts which standard libraries and globals a script sees, and
  enforces time, instruction and memory limits. That stops an accidental or
  careless script from escaping its own folder or hanging the game. It is not
  a security boundary against a determined attacker.
- **No mod can read or change game state today.** LarpCity gives mods no
  callbacks, and the DLL path builds a `DetachedHost` that refuses every game
  operation.
- **The loader never changes a game file.** It writes only inside
  `Larp\mods\LarpHook\`.
- **No network access is provided.** `network = true` in a mod manifest is
  refused. A native mod can still use the network directly; LarpHook cannot
  stop it.

## What a package may contain

- `mod.toml`: the package manifest. Size-capped, one level of validation, no
  NUL bytes, no control characters in the fields that end up in logs or UI.
- Lua entry and assets: read-only files inside the package folder. Paths are
  joined lexically and refused when they are absolute, contain `..`, contain a
  backslash, contain `:`, or contain a NUL byte (`crates/larphook-core/src/paths.rs`).
- Native entry (`.dll` or `.asi`): loaded only when
  `security.allow_native_packages = true` in `config.toml`. Off by default.
- `signature.toml`: optional. When present it must cover every file with a
  path and SHA-256.

Nothing else is read. A package cannot contain a symlink that is followed, and
archives that create symlinks are refused.

## Signature policy

`compatibility.toml` sets `signature`:

- `off`: signatures are ignored.
- `warn`: the default. An unsigned, unknown-key or changed package still loads,
  and the loader logs one warning line naming the mod.
- `require`: the package refuses to load unless its signature matches a key in
  `trusted-keys.toml`.

`trusted-keys.toml` holds the public keys the user added with
`larphook-cli trust add` (or `larphook-cli mods trust`). A private key never
belongs in a package; `larphook-cli mods keygen` writes it where the user asks,
and `mods sign` reads it from the user's machine.

## Executable hash pinning

`compatibility.toml` sets `exe_hash`:

- `off`: the executable hash is not checked.
- `warn`: the default. A different or missing hash is logged.
- `require`: startup refuses to run the framework when the hash differs.

`[build] executable_sha256` is optional. When empty, the hash is not compared;
the loader writes a warning in the log. The pin is meant to catch a different
`larp.exe` under a configuration meant for another build, not to prove that
LarpCity is safe.

## Trust decisions a user makes

1. Running LarpCity with `mods\larphook.dll` present trusts LarpHook's code.
2. Setting `security.allow_native_packages = true` trusts every native package
   in `packages/` and every DLL in `mods\` that LarpCity loads.
3. Adding a public key with `trust` trusts every package that key signed.
4. `signature = "require"` only helps when the trusted key list is one the user
   chose. Do not trust a key because a package includes it.
4. `exe_hash = "require"` helps only when the pin in `compatibility.toml` came
   from the user's own `larp.exe`.

## Installer safety

The PowerShell install script (`tools/install.ps1`):

1. Refuses to run while `larp` is running.
2. Requires `bin\larp.exe` in the target folder.
3. Backs up every file it replaces into `mods\LarpHook\.install-backup-<stamp>\`.
4. Copies `larphook.dll`, `config.toml`, `compatibility.toml`.
5. Does not touch `packages/`, `data/`, `logs/` or other mods.
6. Records every installed path in `.installed-files.txt`.

Set `LARP_NO_MODS=1` to stop LarpCity from loading any mod, including
LarpHook.

## Reporting

Open an issue at the repository: https://github.com/heylyfe/larphook/issues
Do not paste game files, personal data or full memory dumps.
