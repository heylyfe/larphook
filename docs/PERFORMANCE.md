# Performance

These numbers come from one Linux container on 2026-12-12. Nothing here was
measured inside LarpCity: there is no game here, so game frame cost is unknown.

## Machine and build

| Item | Value |
|---|---|
| CPU | Intel Xeon Platinum 8488C, 2 vCPU, shared |
| Memory | 3 GB |
| OS | Linux x64 container (`ubuntu-24.04` image) |
| Rust | 1.98.1 |
| Build | `cargo test -p larphook-runtime --release --test benchmarks -- --ignored --nocapture --test-threads=1` |
| Version | LarpHook 0.3.0, Lua 5.4 vendored, no game and no GPU |

A shared vCPU means the numbers move: repeated runs of the same test differ by
up to about a third. Each figure is a mean over the whole run, and the figures
below are from one run, not the best of several.

## Numbers

| Path | Result | Per item |
|---|---|---|
| Idle runtime tick (no timers due, no events) | 259 ns | — |
| One script call from Rust into Lua (empty timer body) | 407 ns | — |
| One event dispatch to 10 listeners | 888 ns | 89 ns |
| One event dispatch to 100 listeners | 9.84 µs | 98 ns |
| 1000 timers scheduled, one tick with none due | 880 ns | 0.9 ns |
| 1000 timers due, one tick | 232 µs | 232 ns |
| Storage `set`, one key (write and rename) | 61–84 µs | — |
| Storage `get`, one key (read one file) | 4.9 µs | — |
| Lua `for` loop, 200 iterations, no storage | 160 ns per step | — |
| Lua timer callback with a body (`x = (x or 0) + 1`) | 469 ns per tick | — |
| One log line | 1.29 µs | — |
| One hot reload (unload, compile, load) | 303 µs | — |

How to read these:

- **Script call** is the framework's own call path: registry lookup, the
  instruction-budget reset, the `mlua` call and one scheduler turn. The timer
  body is empty, so the number holds the overhead a mod pays for every
  callback.
- **Event dispatch** includes the bus lock, the callback call and the timing
  record per listener. It does not include a Lua call; a Lua listener also pays
  the script call above.
- **Timers** are a sorted map keyed by due time. A tick with nothing due is one
  lookup, so 1000 idle timers are almost free. A tick runs at most
  `maximum_jobs_per_tick` timers; the default is 256.
- **Storage** is a file per key under `data/<mod id>/`. A set writes a
  temporary file and renames it, so it costs a disk write. A get reads one
  file. This is on the container's overlay filesystem, which is slower than a
  normal desktop disk; the numbers show the cost of the API, not a benchmark of
  the filesystem.
- **Everything is on this machine.** None of it is a game measurement, and a
  Windows machine with a real disk will give other numbers.

## What changed after measuring

Two costs were clear, and both fixes keep the API the same for mod authors:

- **Event dispatch no longer scans every subscriber.** Each event name has its
  own index, so a dispatch looks at the listeners of that event only instead of
  every subscription in the bus. The previous test report listed 12.3 µs for
  100 subscribers; the same test gives 9.8 µs here. It is a different container
  instance, so read that as a hint, not a measured speedup.
- **Event dispatch no longer allocates per dispatch.** The snapshot of
  callbacks is kept in the bus and reused, so a steady stream of events does not
  allocate once the buffer has grown.

Three things were left alone on purpose:

- **Storage `set` calls `create_dir_all` before every write.** The folder
  already exists by then, so the call is avoidable; removing it changed nothing
  measurable (61–84 µs either way, and the spread between runs is that wide), so
  it was not worth a behaviour change.
- **The Lua payload table is built for each callback**, because a mod may keep
  or change the table it receives.
- **The scheduler keeps its current shape.** A tick with nothing due is one
  lookup, so a thousand waiting timers cost less than a microsecond.
