//! `larphook-cli run` integration tests: the built binary loads a mod folder,
//! runs the timers on the fast clock, fires an event, and reports a refusal, a
//! Lua error, a native panic and a hot reload with the documented exit code.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const CLI: &str = env!("CARGO_BIN_EXE_larphook-cli");

struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Outcome {
    let output = Command::new(CLI).args(args).output().expect("run the CLI");
    Outcome {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn lua_mod(dir: &Path, id: &str, lua: &str) -> PathBuf {
    let root = dir.join(id);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("mod.toml"),
        format!(
            "schema_version = 1\n\
             [mod]\n\
             id = \"{id}\"\n\
             name = \"{id}\"\n\
             version = \"1.0.0\"\n\
             author = \"Test\"\n\
             description = \"Test mod\"\n\
             type = \"lua\"\n\
             entry = \"main.lua\"\n\
             [compatibility]\n\
             larphook = \">=0.1.0, <1.0.0\"\n\
             [permissions]\n\
             storage = false\n"
        ),
    )
    .unwrap();
    fs::write(root.join("main.lua"), lua).unwrap();
    root
}

fn native_mod(dir: &Path, id: &str) -> PathBuf {
    let root = dir.join(id);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("mod.toml"),
        format!(
            "schema_version = 1\n\
             [mod]\n\
             id = \"{id}\"\n\
             name = \"{id}\"\n\
             version = \"1.0.0\"\n\
             author = \"Test\"\n\
             description = \"Test native mod\"\n\
             type = \"native\"\n\
             entry = \"{id}.dll\"\n\
             [compatibility]\n\
             larphook = \">=0.1.0, <1.0.0\"\n\
             [permissions]\n\
             storage = false\n"
        ),
    )
    .unwrap();
    fs::write(root.join(format!("{id}.dll")), b"MZ").unwrap();
    root
}

#[test]
fn a_sample_mod_loads_runs_three_ticks_and_unloads_in_a_moment() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/event-loop");
    let start = Instant::now();
    let outcome = run(&["run", "--root", sample.to_str().unwrap(), "--seconds", "3"]);
    let elapsed = start.elapsed();
    assert_eq!(
        outcome.code,
        Some(0),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(outcome.stdout.contains("clock: fast"), "{}", outcome.stdout);
    assert!(
        outcome.stdout.contains("event loop ready in"),
        "{}",
        outcome.stdout
    );
    for tick in 1..=3 {
        assert!(
            outcome.stdout.contains(&format!("loop tick {tick}")),
            "tick {tick} is missing:\n{}",
            outcome.stdout
        );
    }
    assert!(
        outcome.stdout.contains("event loop stopped cleanly"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("unload sample.event-loop"),
        "{}",
        outcome.stdout
    );
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
}

#[test]
fn an_event_reaches_the_handler() {
    let dir = tempfile::tempdir().unwrap();
    let root = lua_mod(
        dir.path(),
        "example.ping",
        r#"
Larp.Events.on("test.ping", function(payload)
    Larp.Log.info("pong " .. tostring(payload.text))
end)
"#,
    );
    let outcome = run(&[
        "run",
        "--root",
        root.to_str().unwrap(),
        "--seconds",
        "1",
        "--event",
        "test.ping",
        "--payload",
        r#"{"text":"hello"}"#,
    ]);
    assert_eq!(
        outcome.code,
        Some(0),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("event test.ping"),
        "{}",
        outcome.stdout
    );
    assert!(outcome.stdout.contains("pong hello"), "{}", outcome.stdout);
}

#[test]
fn a_broken_mod_is_refused_with_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("example.broken");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("mod.toml"), "this is not toml =").unwrap();
    let outcome = run(&["run", "--root", root.to_str().unwrap(), "--seconds", "1"]);
    assert_eq!(
        outcome.code,
        Some(1),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("example.broken"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("MANIFEST_INVALID"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("exit 1: a mod was refused"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn a_lua_error_gives_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let root = lua_mod(
        dir.path(),
        "example.faulty",
        "Larp.Timer.every(1000, function()\n    error(\"boom from timer\")\nend)\n",
    );
    let outcome = run(&["run", "--root", root.to_str().unwrap(), "--seconds", "3"]);
    assert_eq!(
        outcome.code,
        Some(2),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("boom from timer"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("exit 2: a Lua error"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn a_native_panic_gives_exit_3_and_the_other_mods_unload() {
    let dir = tempfile::tempdir().unwrap();
    lua_mod(
        dir.path(),
        "example.quiet",
        "Larp.OnUnload(function()\n    Larp.Log.info(\"quiet stopped\")\nend)\n",
    );
    native_mod(dir.path(), "test.boom");
    let outcome = run(&[
        "run",
        "--root",
        dir.path().to_str().unwrap(),
        "--seconds",
        "1",
        "--simulate-panic",
        "test.boom",
    ]);
    assert_eq!(
        outcome.code,
        Some(3),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("panicked during init"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("quiet stopped"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("unload example.quiet"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("exit 3: a panic was caught"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn hot_reload_gives_exactly_one_reload_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = lua_mod(
        dir.path(),
        "example.reload",
        "Larp.Log.info(\"reload ready\")\n\
         Larp.Timer.every(1000, function()\n    Larp.Log.info(\"reload tick\")\nend)\n",
    );
    let file = root.join("main.lua");
    let outcome = run(&[
        "run",
        "--root",
        root.to_str().unwrap(),
        "--seconds",
        "2",
        "--reload",
        file.to_str().unwrap(),
    ]);
    assert_eq!(
        outcome.code,
        Some(0),
        "{}\n{}",
        outcome.stdout,
        outcome.stderr
    );
    assert!(
        outcome.stdout.contains("reload: touched"),
        "{}",
        outcome.stdout
    );
    assert_eq!(
        outcome.stdout.matches("file changed, reloaded").count(),
        1,
        "one reload line:\n{}",
        outcome.stdout
    );
    assert_eq!(
        outcome.stdout.matches("reload ready").count(),
        2,
        "the mod loaded again:\n{}",
        outcome.stdout
    );
    assert!(
        fs::read_to_string(&file).unwrap().contains("reload ready"),
        "the file in the source folder keeps its content"
    );
}

#[test]
fn two_identical_runs_print_identical_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = lua_mod(
        dir.path(),
        "example.stable",
        "Larp.Log.info(\"stable ready\")\n\
         Larp.Timer.every(1000, function()\n    Larp.Log.info(\"stable tick\")\nend)\n",
    );
    let args = ["run", "--root", root.to_str().unwrap(), "--seconds", "3"];
    let first = run(&args);
    let second = run(&args);
    assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.code, second.code);
}
