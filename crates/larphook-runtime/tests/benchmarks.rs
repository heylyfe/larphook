//! Repeatable micro-benchmarks for the framework itself.
//!
//! These measure the script thread, the scheduler and the event bus on the
//! build machine. They are not a game benchmark: no LarpCity installation and
//! no GPU are involved. Run with:
//!
//!     cargo test -p larphook-runtime --release --test benchmarks -- --ignored --nocapture

use std::sync::Arc;
use std::time::{Duration, Instant};

use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::logging::{LogLevel, Logger};
use larphook_core::paths::Layout;
use larphook_events::{Event, EventBus};
use larphook_host::MockHost;
use larphook_runtime::{Runtime, StartOptions, Startup};
use larphook_scheduler::{Scheduler, SchedulerLimits};

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "v1.3.1-amd-rc.4".to_owned(),
        architecture: "x86_64".to_owned(),
        executable_sha256: "ab".repeat(32),
        executable_size: 10,
        larphook_version: env!("CARGO_PKG_VERSION").to_owned(),
        adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

fn runtime_with(id: &str, source: &str) -> (Runtime, Layout, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let package = layout.packages_dir().join(id);
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        format!(
            "schema_version = 1\n[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.lua\"\n"
        ),
    )
    .unwrap();
    std::fs::write(package.join("main.lua"), source).unwrap();
    let host = Arc::new(MockHost::new(build_info()));
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("benchmark runtime must start");
    };
    (*runtime, layout, dir)
}

fn report(name: &str, iterations: u64, elapsed: Duration) {
    let per = elapsed.as_nanos() as f64 / iterations as f64;
    println!(
        "{name}: {iterations} iterations, {:.1} ns each, {:.3} ms total",
        per,
        elapsed.as_secs_f64() * 1000.0
    );
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_idle_pump() {
    let (mut runtime, _, _dir) = runtime_with("bench.idle", "");
    let iterations = 20_000;
    let start = Instant::now();
    for index in 0..iterations {
        runtime.tick(index);
    }
    report("idle pump", iterations, start.elapsed());
    runtime.shutdown();
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_lua_timer_dispatch() {
    let (mut runtime, _, _dir) = runtime_with(
        "bench.timer",
        "Larp.Timer.every(1, function() x = (x or 0) + 1 end)",
    );
    let iterations = 10_000;
    let start = Instant::now();
    for index in 1..=iterations {
        runtime.tick(index);
    }
    report("lua timer per tick", iterations, start.elapsed());
    runtime.shutdown();
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_event_dispatch() {
    let bus = EventBus::new(4096);
    for _ in 0..100 {
        bus.subscribe("frame.update", "bench.mod", Arc::new(|_| Ok(())))
            .unwrap();
    }
    let iterations = 2_000;
    let start = Instant::now();
    for _ in 0..iterations {
        bus.dispatch(Event::new("frame.update")).unwrap();
    }
    let elapsed = start.elapsed();
    report("100-subscriber event dispatch", iterations, elapsed);
    println!(
        "  per subscriber: {:.1} ns",
        elapsed.as_nanos() as f64 / (iterations as f64 * 100.0)
    );
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_reload_cycles() {
    let (mut runtime, layout, _dir) = runtime_with("bench.reload", "x = 1");
    let package = layout.packages_dir().join("bench.reload");
    let iterations = 100;
    let start = Instant::now();
    for index in 0..iterations {
        std::fs::write(package.join("main.lua"), format!("x = {index}")).unwrap();
        runtime.reload("bench.reload").unwrap();
    }
    report("reload cycle", iterations, start.elapsed());
    runtime.shutdown();
}

/// One call from Rust into Lua through the framework path: a timer that is due
/// on every tick and does nothing, so the number holds the registry lookup, the
/// instruction budget reset, the `mlua` call and the scheduler turn.
#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_script_call() {
    let (mut runtime, _, _dir) = runtime_with("bench.call", "Larp.Timer.every(1, function() end)");
    let iterations = 20_000;
    let start = Instant::now();
    for index in 1..=iterations {
        runtime.tick(index);
    }
    report(
        "script call (empty timer callback)",
        iterations,
        start.elapsed(),
    );
    runtime.shutdown();
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_event_dispatch_ten() {
    let bus = EventBus::new(4096);
    for _ in 0..10 {
        bus.subscribe("frame.update", "bench.mod", Arc::new(|_| Ok(())))
            .unwrap();
    }
    let iterations = 50_000;
    let start = Instant::now();
    for _ in 0..iterations {
        bus.dispatch(Event::new("frame.update")).unwrap();
    }
    let elapsed = start.elapsed();
    report("event dispatch to 10 listeners", iterations, elapsed);
    println!(
        "  per listener: {:.1} ns",
        elapsed.as_nanos() as f64 / (iterations as f64 * 10.0)
    );
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_thousand_timers() {
    let limits = SchedulerLimits {
        maximum_jobs: 4096,
        maximum_jobs_per_tick: 4096,
    };
    let mut scheduler = Scheduler::new(limits);
    for index in 0..1000u64 {
        scheduler
            .schedule_every("bench.mod", 1000, move || {
                std::hint::black_box(index);
                Ok(())
            })
            .unwrap();
    }
    let start = Instant::now();
    let idle = scheduler.tick(999, Duration::from_millis(50));
    println!(
        "1000 timers waiting, one tick: {} ran, {:.1} ns for the tick",
        idle.ran,
        start.elapsed().as_nanos() as f64
    );

    let start = Instant::now();
    let busy = scheduler.tick(1000, Duration::from_secs(30));
    let elapsed = start.elapsed();
    println!(
        "1000 due timers, one tick: {} ran, {:.1} ns each, {:.3} ms total",
        busy.ran,
        elapsed.as_nanos() as f64 / busy.ran.max(1) as f64,
        elapsed.as_secs_f64() * 1000.0
    );
    assert_eq!(busy.ran, 1000, "every due timer must run once");
    assert_eq!(scheduler.len(), 1000, "repeating timers stay scheduled");
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_storage() {
    let ops = 200usize;
    let rounds = 10u64;
    let loop_only = format!(
        "Larp.Timer.every(1, function()\n  for i = 1, {ops} do local v = \"value \" .. i end\nend)"
    );
    let (mut runtime, _, _dir) = runtime_with("bench.loop", &loop_only);
    let start = Instant::now();
    for round in 1..=rounds {
        runtime.tick(round);
    }
    report("lua loop, no storage", rounds * ops as u64, start.elapsed());
    runtime.shutdown();

    let set = format!(
        "Larp.Timer.every(1, function()\n  for i = 1, {ops} do Larp.Storage.set(\"k\" .. i, \"value \" .. i) end\nend)"
    );
    let (mut runtime, _, _dir) = runtime_with("bench.set", &set);
    let start = Instant::now();
    for round in 1..=rounds {
        runtime.tick(round);
    }
    report("storage set", rounds * ops as u64, start.elapsed());
    runtime.shutdown();

    let get = format!(
        "for i = 1, {ops} do Larp.Storage.set(\"k\" .. i, \"value \" .. i) end\nLarp.Timer.every(1, function()\n  for i = 1, {ops} do local v = Larp.Storage.get(\"k\" .. i) end\nend)"
    );
    let (mut runtime, _, _dir) = runtime_with("bench.get", &get);
    let start = Instant::now();
    for round in 1..=rounds {
        runtime.tick(round);
    }
    report("storage get", rounds * ops as u64, start.elapsed());
    runtime.shutdown();
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn bench_log_throughput() {
    let dir = tempfile::tempdir().unwrap();
    let logger = Logger::new(
        LogLevel::Info,
        dir.path().join("larphook.log"),
        64 * 1024 * 1024,
        1,
    );
    let iterations = 50_000;
    let start = Instant::now();
    for index in 0..iterations {
        logger.log(
            LogLevel::Info,
            "bench",
            Some("bench.mod"),
            None,
            &format!("line {index}"),
        );
    }
    logger.flush();
    report("log line", iterations, start.elapsed());
}
