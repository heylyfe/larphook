//! `larphook-cli mock`: the stand-in game, its fake clock and its refusals.
//!
//! Every test runs the real binary, because that is what a mod author types.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    text: String,
    code: i32,
}

fn mock(folder: &Path, extra: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_larphook-cli"));
    command.arg("mock").arg(folder);
    for arg in extra {
        command.arg(arg);
    }
    let output = command.output().expect("the cli binary runs");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Run {
        text,
        code: output.status.code().unwrap_or(-1),
    }
}

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/mock-demo")
}

/// A mod folder with one `main.lua` and the permissions the test asks for.
fn mod_folder(dir: &Path, name: &str, main: &str, extra_permissions: &str) -> PathBuf {
    let folder = dir.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("mod.toml"),
        format!(
            "schema_version = 1\n\n[mod]\nid = \"example.{name}\"\nname = \"{name}\"\nversion = \"1.0.0\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\ninput = false\nui = false\nnetwork = false\nassets = true\naudio = true\n\"ui.prompts\" = true\n{extra_permissions}"
        ),
    )
    .unwrap();
    fs::write(folder.join("main.lua"), main).unwrap();
    folder
}

fn state(dir: &Path) -> String {
    dir.join("state").display().to_string()
}

/// The recorded calls, without their numbers and in order.
fn recorded(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            line.len() > 3
                && line.as_bytes()[0].is_ascii_digit()
                && line.as_bytes()[1].is_ascii_digit()
                && line.as_bytes()[2] == b' '
        })
        .map(|line| line[3..].to_owned())
        .collect()
}

fn count(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

#[test]
fn the_example_mod_records_every_call_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let folder = example();
    let values = folder.join("scene.toml").display().to_string();
    let answers = folder.join("answers.txt").display().to_string();
    let state = state(dir.path());
    let run = mock(
        &folder,
        &[
            "--seconds",
            "10",
            "--state",
            &state,
            "--values",
            &values,
            "--answers",
            &answers,
        ],
    );
    assert_eq!(run.code, 0, "the example must run cleanly:\n{}", run.text);
    assert_eq!(
        recorded(&run.text),
        [
            "draw.text \"LarpHook mock demo\" x=20 y=40 size=16",
            "draw.rect x=20 y=60 width=200 height=8",
            "audio.play \"assets/chime.wav\" volume=0.5",
            "prompt.add id=1 label=\"Open the locker\" distance=2.5",
            "prompt.answer id=1 with=\"open\"",
            "world.player",
            "world.get \"weather\"",
            "prompt.remove id=1",
            "audio.stop handle=1",
        ]
        .map(str::to_owned)
    );
    assert!(
        run.text.contains(
            "summary: 2 draws, 1 sound(s), 1 prompt(s) answered, 1 timer(s) fired, 0 error(s)"
        ),
        "{}",
        run.text
    );
    assert!(run.text.contains("exit 0: clean"), "{}", run.text);
    for needle in [
        "mock-demo run 1",
        "player at 12.5 0.0 -4.0",
        "weather rain",
        "asset bytes 8",
        "prompt answered",
        "timer fired once",
    ] {
        assert!(
            run.text.contains(needle),
            "missing {needle:?}:\n{}",
            run.text
        );
    }
}

#[test]
fn a_timer_moved_by_the_fake_clock_fires_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "late-timer",
        "Larp.Timer.after(10000, function()\n    Larp.Log.info(\"late tick\")\nend)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--seconds", "10", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("1 timer(s) fired"),
        "the summary must count one fire:\n{}",
        run.text
    );
    assert_eq!(
        count(&run.text, "late tick"),
        1,
        "the timer must run once:\n{}",
        run.text
    );
}

#[test]
fn a_second_run_reads_the_storage_the_first_run_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "counter",
        "local runs = tonumber(Larp.Storage.get(\"runs\") or \"0\") or 0\nruns = runs + 1\nLarp.Storage.set(\"runs\", tostring(runs))\nLarp.Log.info(\"runs=\" .. runs)\n",
        "",
    );
    let state = state(dir.path());
    let first = mock(&folder, &["--seconds", "1", "--state", &state]);
    assert_eq!(first.code, 0, "{}", first.text);
    assert!(first.text.contains("runs=1"), "{}", first.text);
    let second = mock(&folder, &["--seconds", "1", "--state", &state]);
    assert_eq!(second.code, 0, "{}", second.text);
    assert!(
        second.text.contains("runs=2"),
        "the second run must see the first run's storage:\n{}",
        second.text
    );
}

#[test]
fn a_world_value_the_mock_does_not_have_is_a_clean_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "no-value",
        "local weather, why = Larp.World.get(\"weather\")\nLarp.Log.info(\"weather \" .. tostring(weather) .. \" (\" .. tostring(why) .. \")\")\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--seconds", "1", "--state", &state]);
    assert_eq!(run.code, 0, "a refused read is not a crash:\n{}", run.text);
    assert!(
        run.text.contains("the mock has no world value weather"),
        "{}",
        run.text
    );
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn a_mod_that_asks_for_network_access_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "wants-network",
        "Larp.Log.info(\"never runs\")\n",
        "",
    );
    let manifest = fs::read_to_string(folder.join("mod.toml"))
        .unwrap()
        .replace("network = false", "network = true");
    fs::write(folder.join("mod.toml"), manifest).unwrap();
    let state = state(dir.path());
    let run = mock(&folder, &["--seconds", "1", "--state", &state]);
    assert_ne!(run.code, 0, "the mod must not load:\n{}", run.text);
    assert!(run.text.contains("refused:"), "{}", run.text);
    assert!(!run.text.contains("never runs"), "{}", run.text);
}
