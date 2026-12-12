# larphook-fuzz

Two small fuzz harnesses for the readers that take bytes from a stranger.

| Target | What it reads |
|---|---|
| `read_package` / `run_package` | the `.larpmod` archive: names, sizes, symlinks, manifest |
| `read_manifest` / `run_manifest` | `mod.toml` |

There is no external fuzzer and no new toolchain. Each run starts from a fixed
list of nasty inputs in `src/lib.rs` and applies small mutations with a seeded
generator, so a run is repeatable and needs only `cargo`.

## Run it

```text
cargo run -p larphook-fuzz --bin fuzz_package -- 30 1
cargo run -p larphook-fuzz --bin fuzz_manifest -- 30 1
```

`cargo test -p larphook-fuzz` runs every seed and a one-second run of each
target, so normal CI exercises them.

A finding prints the seed name and the input as hex. Add that input to the
seed list, fix the bug, and run the seed test again.

## What the seeds cover

- package: empty input, a file that is not a zip, a cut zip, `../`, absolute
  paths, a drive letter, backslashes, a symbolic link, a reserved Windows name
  (`CON`), a name with a trailing dot, a path over 512 bytes, a file used as a
  folder, an oversized manifest, a deeply nested manifest, more than 64 entries
  and one file over the size limit.
- manifest: empty input, bytes that are not UTF-8, a NUL byte, deep bracket
  nesting, a 40 KiB comment, a name of 1000 characters, an entry that escapes
  the folder, 1000 dependencies, an unknown table, an unterminated string and
  a wrong file type for the entry.
