# Samples

Three small mods. Each one is a complete package: copy its folder into
`Larp\mods\LarpHook\packages\` and start LarpCity through its `run --execute`
launcher.

| Folder | Shows |
|---|---|
| `settings-menu` | A settings value: defaults from `config.toml` (`Larp.Config`), choice kept in `Larp.Storage` |
| `event-loop` | One event subscription and one repeating timer, removed in `Larp.OnUnload` |
| `asset-permission` | A declared `assets = true` permission and a read through `Larp.Assets` |

Read [docs/MOD_AUTHORS.md](../docs/MOD_AUTHORS.md) first. The samples are
tested by `crates/larphook-runtime/tests/samples.rs`: each one loads, runs a
tick, reloads and unloads with no leftover script.
