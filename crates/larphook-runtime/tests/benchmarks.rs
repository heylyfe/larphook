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
