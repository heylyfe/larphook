//! `larphook-cli mock`: the stand-in game, its frame loop, its input script and
//! its refusals.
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
    mock_many(&[folder], extra)
}

/// One run with several mod folders, given in the order the command lists them.
fn mock_many(folders: &[&Path], extra: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_larphook-cli"));
    command.arg("mock");
    for folder in folders {
        command.arg(folder);
    }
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
            "schema_version = 1\n\n[mod]\nid = \"example.{name}\"\nname = \"{name}\"\nversion = \"1.0.0\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\ninput = true\nui = false\nnetwork = false\nassets = true\naudio = true\n\"ui.prompts\" = true\n{extra_permissions}"
        ),
    )
    .unwrap();
    fs::write(folder.join("main.lua"), main).unwrap();
    folder
}

fn script(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path.display().to_string()
}

fn state(dir: &Path) -> String {
    dir.join("state").display().to_string()
}

/// The recorded calls: the frame, the mod that made the call, and the call.
fn calls(text: &str) -> Vec<(u64, String, String)> {
    text.lines()
        .map(str::trim)
        .filter_map(|line| {
            let rest = line.strip_prefix('f')?;
            if rest.len() < 5 || rest.as_bytes()[4] != b' ' {
                return None;
            }
            let frame: u64 = rest[..4].parse().ok()?;
            let body = rest[5..].strip_prefix('[')?;
            let end = body.find("] ")?;
            Some((frame, body[..end].to_owned(), body[end + 2..].to_owned()))
        })
        .collect()
}

fn on_frame(text: &str, frame: u64) -> Vec<String> {
    calls(text)
        .into_iter()
        .filter(|(number, _, _)| *number == frame)
        .map(|(_, _, line)| line)
        .collect()
}

/// The calls of one mod, in order, without the frame and the mod id.
fn mod_calls(text: &str, id: &str) -> Vec<String> {
    calls(text)
        .into_iter()
        .filter(|(_, who, _)| who == id)
        .map(|(_, _, line)| line)
        .collect()
}

fn count(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

#[test]
fn the_example_mod_moves_a_shape_and_toggles_across_frames() {
    let dir = tempfile::tempdir().unwrap();
    let folder = example();
    let values = folder.join("scene.toml").display().to_string();
    let input = folder.join("input.txt").display().to_string();
    let state = state(dir.path());
    let run = mock(
        &folder,
        &[
            "--frames", "5", "--state", &state, "--values", &values, "--input", &input,
        ],
    );
    assert_eq!(run.code, 0, "the example must run cleanly:\n{}", run.text);

    // The load, before frame 1.
    let loaded: Vec<String> = on_frame(&run.text, 0);
    assert_eq!(
        loaded,
        [
            "audio.play \"assets/chime.wav\" volume=0.5",
            "prompt.add id=1 label=\"Open the locker\" distance=2.5",
            "world.player",
            "world.get \"weather\"",
        ]
        .map(str::to_owned),
        "{}",
        run.text
    );

    // Frame 1: the key read, a clear, a countdown and the first position.
    assert_eq!(
        on_frame(&run.text, 1),
        [
            "input.isDown \"p\"",
            "draw.clear",
            "draw.text \"countdown 2.98\" x=20 y=40 size=16",
            "draw.rect x=24 y=60 width=20 height=20",
        ]
        .map(str::to_owned),
        "{}",
        run.text
    );

    // The shape moves on each of the first three frames.
    let shapes: Vec<String> = calls(&run.text)
        .into_iter()
        .filter(|(frame, _, line)| *frame <= 3 && line.starts_with("draw.rect "))
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(
        shapes,
        [
            "draw.rect x=24 y=60 width=20 height=20",
            "draw.rect x=28 y=60 width=20 height=20",
            "draw.rect x=32 y=60 width=20 height=20",
        ]
        .map(str::to_owned),
        "{}",
        run.text
    );

    // The key goes down on frame 2, so the mod toggles once and keeps it.
    assert!(
        on_frame(&run.text, 2).contains(&"input.key.down key=p".to_owned()),
        "{}",
        run.text
    );
    assert!(
        on_frame(&run.text, 2).contains(&"draw.text \"paused\" x=20 y=90 size=16".to_owned()),
        "the toggle must show on the frame the key goes down:\n{}",
        run.text
    );
    assert!(
        on_frame(&run.text, 3).contains(&"input.key.up key=p".to_owned()),
        "{}",
        run.text
    );

    // The prompt is answered by the input script, and the mouse is clicked.
    assert!(
        on_frame(&run.text, 4).contains(&"input.prompt.choose id=1 with=\"open\"".to_owned()),
        "{}",
        run.text
    );
    assert!(
        on_frame(&run.text, 5).contains(&"input.mouse.click button=left x=640 y=360".to_owned()),
        "{}",
        run.text
    );
    for needle in ["mock-demo run 1", "prompt answered", "paused true"] {
        assert!(
            run.text.contains(needle),
            "missing {needle:?}:\n{}",
            run.text
        );
    }
    assert!(
        run.text.contains(
            "summary: 5 frame(s), 19 draws, 1 sound(s), 1 prompt(s) answered, 0 timer(s) fired, 4 input event(s), 0 error(s)"
        ),
        "{}",
        run.text
    );
    assert!(run.text.contains("exit 0: clean"), "{}", run.text);
}

#[test]
fn a_timer_fires_on_the_frame_it_is_due() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "due-timer",
        "Larp.Timer.after(32, function()\n    Larp.Log.info(\"due at \" .. Larp.Time.now())\nend)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--frames", "4", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("due at 32"),
        "the timer must see the fake clock at 32 ms:\n{}",
        run.text
    );
    assert_eq!(count(&run.text, "due at"), 1, "{}", run.text);
    assert!(run.text.contains("1 timer(s) fired"), "{}", run.text);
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

const INPUT_MOD: &str = "Larp.OnFrame(function()\n    local down = Larp.Input.isDown(\"w\")\n    Larp.Draw.text(tostring(down), 10, 10, 12)\nend)\n";

#[test]
fn a_held_key_stays_down_until_its_up_line() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "held",
        "Larp.OnFrame(function()\n    Larp.Draw.text(Larp.Input.isDown(\"w\") and \"held\" or \"free\", 10, 10, 12)\nend)\n",
        "",
    );
    let input = script(dir.path(), "input.txt", "2 key.down w\n");
    let state = state(dir.path());
    let run = mock(
        &folder,
        &["--frames", "4", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    let texts: Vec<String> = calls(&run.text)
        .into_iter()
        .filter(|(_, _, line)| line.starts_with("draw.text "))
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(
        texts,
        [
            "draw.text \"free\" x=10 y=10 size=12",
            "draw.text \"held\" x=10 y=10 size=12",
            "draw.text \"held\" x=10 y=10 size=12",
            "draw.text \"held\" x=10 y=10 size=12",
        ]
        .map(str::to_owned),
        "the key must stay down:\n{}",
        run.text
    );
}

#[test]
fn a_key_up_line_releases_a_held_key() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(dir.path(), "released", INPUT_MOD, "");
    let input = script(dir.path(), "input.txt", "2 key.down w\n4 key.up w\n");
    let state = state(dir.path());
    let run = mock(
        &folder,
        &["--frames", "5", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    let texts: Vec<String> = calls(&run.text)
        .into_iter()
        .filter(|(_, _, line)| line.starts_with("draw.text "))
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(
        texts,
        [
            "draw.text \"false\" x=10 y=10 size=12",
            "draw.text \"true\" x=10 y=10 size=12",
            "draw.text \"true\" x=10 y=10 size=12",
            "draw.text \"false\" x=10 y=10 size=12",
            "draw.text \"false\" x=10 y=10 size=12",
        ]
        .map(str::to_owned),
        "the key must be free from frame 4 on:\n{}",
        run.text
    );
}

#[test]
fn a_mouse_click_lasts_one_frame_and_moves_the_mouse() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "click",
        "Larp.OnFrame(function()\n    local mouse = Larp.Input.mouse()\n    local click = Larp.Input.isDown(\"mouse.left\")\n    Larp.Draw.text(string.format(\"click=%s mouse=%d,%d\", tostring(click), mouse.x, mouse.y), 10, 10, 12)\nend)\n",
        "",
    );
    let input = script(dir.path(), "input.txt", "3 mouse.click left 640 360\n");
    let state = state(dir.path());
    let run = mock(
        &folder,
        &["--frames", "4", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        on_frame(&run.text, 3)
            .contains(&"draw.text \"click=true mouse=640,360\" x=10 y=10 size=12".to_owned()),
        "the click must show on its frame:\n{}",
        run.text
    );
    assert!(
        on_frame(&run.text, 4)
            .contains(&"draw.text \"click=false mouse=640,360\" x=10 y=10 size=12".to_owned()),
        "the click must end:\n{}",
        run.text
    );
    assert!(
        on_frame(&run.text, 3).contains(&"input.mouse.click button=left x=640 y=360".to_owned()),
        "{}",
        run.text
    );
}

#[test]
fn a_prompt_is_answered_from_the_input_script() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "prompt",
        "Larp.UI.prompt({\n    label = \"Choose\",\n    distance = 1.0,\n    on_activate = function() Larp.Log.info(\"chosen\") end,\n})\n",
        "",
    );
    let input = script(dir.path(), "input.txt", "3 prompt.choose \"Yes\"\n");
    let state = state(dir.path());
    let run = mock(
        &folder,
        &["--frames", "4", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        on_frame(&run.text, 3).contains(&"input.prompt.choose id=1 with=\"Yes\"".to_owned()),
        "{}",
        run.text
    );
    assert!(run.text.contains("chosen"), "{}", run.text);
    assert!(run.text.contains("1 prompt(s) answered"), "{}", run.text);
}

#[test]
fn a_mod_that_draws_outside_a_frame_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "load-draw",
        "Larp.Draw.text(\"hi\", 10, 10, 12)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--frames", "2", "--state", &state]);
    assert_eq!(
        run.code, 2,
        "a load-time draw must fail the run:\n{}",
        run.text
    );
    assert!(
        run.text.contains(
            "draw calls must come from Larp.OnFrame: the stand-in draws inside a frame only"
        ),
        "{}",
        run.text
    );
    assert!(
        run.text.contains("refused reason=outside_a_frame"),
        "{}",
        run.text
    );
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn a_frame_hook_that_errors_stops_the_run_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "frame-error",
        "Larp.OnFrame(function()\n    error(\"boom\")\nend)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--frames", "10", "--state", &state]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("boom"), "{}", run.text);
    assert!(
        run.text.contains("stopped: example.frame-error: frame 1:"),
        "the error must name the mod and the frame:\n{}",
        run.text
    );
    assert!(
        run.text.contains("example.frame-error: 1 frame(s)"),
        "the run must stop that mod after one frame:\n{}",
        run.text
    );
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn a_runaway_frame_hook_stops_at_its_instruction_budget() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "runaway",
        "Larp.OnFrame(function()\n    while true do end\nend)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock(&folder, &["--frames", "50", "--state", &state]);
    assert_ne!(run.code, 0, "the mod must not pass:\n{}", run.text);
    assert!(
        run.text.contains("LIMIT_EXCEEDED") || run.text.contains("instruction budget"),
        "{}",
        run.text
    );
    assert!(
        run.text.contains("stopped: example.runaway: frame 1"),
        "the stop must name the mod and the frame:\n{}",
        run.text
    );
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn a_frame_count_above_the_cap_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(dir.path(), "cap", "", "");
    let state = state(dir.path());
    let run = mock(&folder, &["--frames", "100001", "--state", &state]);
    assert_eq!(run.code, 1, "{}", run.text);
    assert!(
        run.text.contains("above the cap of 100000 frames"),
        "{}",
        run.text
    );
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn an_unknown_input_event_is_refused_before_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(dir.path(), "bad-input", "Larp.Log.info(\"ran\")\n", "");
    let input = script(dir.path(), "input.txt", "2 jump high\n");
    let state = state(dir.path());
    let run = mock(
        &folder,
        &["--frames", "2", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 1, "{}", run.text);
    assert!(
        run.text.contains("unknown event or mod \"jump\""),
        "{}",
        run.text
    );
    assert!(
        !run.text.contains("ran\n"),
        "the mod must not run:\n{}",
        run.text
    );
}

#[test]
fn the_screen_shows_the_first_frames_and_the_file_keeps_all() {
    let dir = tempfile::tempdir().unwrap();
    let folder = mod_folder(
        dir.path(),
        "many-frames",
        "Larp.OnFrame(function()\n    local now = Larp.Time.now()\n    for i = 1, 3 do\n        Larp.Draw.rect(i * 10, now / 16, 5, 5)\n    end\nend)\n",
        "",
    );
    let state = state(dir.path());
    let every = dir.path().join("every.log").display().to_string();
    let run = mock(
        &folder,
        &["--frames", "40", "--state", &state, "--frames-log", &every],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("35 more frame(s) not shown"),
        "the screen must stop after the first frames:\n{}",
        run.text
    );
    assert!(
        !run.text.contains("f0040"),
        "the screen must not print the last frames:\n{}",
        run.text
    );
    let full = fs::read_to_string(&every).unwrap();
    assert_eq!(
        calls(&full).len(),
        120,
        "the file must keep all 40 frames of 3 draws:\n{full}"
    );
    assert!(
        full.contains("f0040 [example.many-frames] draw.rect"),
        "{}",
        full
    );
    let last: Vec<String> = on_frame(&full, 40);
    assert_eq!(
        last,
        [
            "draw.rect x=10 y=40 width=5 height=5",
            "draw.rect x=20 y=40 width=5 height=5",
            "draw.rect x=30 y=40 width=5 height=5",
        ]
        .map(str::to_owned)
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
    let first = mock(&folder, &["--frames", "2", "--state", &state]);
    assert_eq!(first.code, 0, "{}", first.text);
    assert!(first.text.contains("runs=1"), "{}", first.text);
    let second = mock(&folder, &["--frames", "2", "--state", &state]);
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
    let run = mock(&folder, &["--frames", "2", "--state", &state]);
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
    let run = mock(&folder, &["--frames", "2", "--state", &state]);
    assert_ne!(run.code, 0, "the mod must not load:\n{}", run.text);
    assert!(run.text.contains("refused:"), "{}", run.text);
    assert!(!run.text.contains("never runs"), "{}", run.text);
}

const DRAW_NAME: &str = "Larp.OnFrame(function()\n    Larp.Draw.text(\"NAME\", 1, 1, 10)\nend)\n";

fn draw_named(name: &str) -> String {
    DRAW_NAME.replace("NAME", name)
}

#[test]
fn several_mods_run_in_one_session_in_load_order() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(dir.path(), "a", &draw_named("a"), "");
    let b = mod_folder(dir.path(), "b", &draw_named("b"), "");
    let c = mod_folder(dir.path(), "c", &draw_named("c"), "");
    let state = state(dir.path());
    // Listed out of order on purpose: the loader sorts mods by id.
    let run = mock_many(&[&c, &a, &b], &["--frames", "2", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("mods: 3"), "{}", run.text);
    assert!(
        run.text.contains("note: the loader sorts mods by id"),
        "a different order must be said out loud:\n{}",
        run.text
    );
    let frame_one: Vec<String> = calls(&run.text)
        .into_iter()
        .filter(|(frame, _, _)| *frame == 1)
        .map(|(_, id, _)| id)
        .collect();
    assert_eq!(
        frame_one,
        ["example.a", "example.b", "example.c"].map(str::to_owned),
        "each frame must run the mods in load order:\n{}",
        run.text
    );
    for id in ["example.a", "example.b", "example.c"] {
        assert!(
            run.text
                .contains(&format!("  {id}: 2 frame(s), 2 call line(s), 0 error(s)")),
            "the summary must count {id}:\n{}",
            run.text
        );
    }
}

#[test]
fn a_global_stays_inside_one_mod() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(
        dir.path(),
        "globals-a",
        "shared = 5\nLarp.OnFrame(function()\n    Larp.Draw.text(\"a=\" .. tostring(shared), 1, 1, 10)\nend)\n",
        "",
    );
    let b = mod_folder(
        dir.path(),
        "globals-b",
        "Larp.OnFrame(function()\n    Larp.Draw.text(\"b=\" .. tostring(shared), 1, 1, 10)\nend)\n",
        "",
    );
    let state = state(dir.path());
    let run = mock_many(&[&a, &b], &["--frames", "1", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        mod_calls(&run.text, "example.globals-a")
            .contains(&"draw.text \"a=5\" x=1 y=1 size=10".to_owned()),
        "mod a must see its own global:\n{}",
        run.text
    );
    assert!(
        mod_calls(&run.text, "example.globals-b")
            .contains(&"draw.text \"b=nil\" x=1 y=1 size=10".to_owned()),
        "mod b must not see a global of mod a:\n{}",
        run.text
    );
}

#[test]
fn each_mod_reads_back_only_its_own_storage() {
    let dir = tempfile::tempdir().unwrap();
    let main = |value: &str| {
        format!(
            "Larp.Storage.set(\"key\", \"{value}\")\nLarp.OnFrame(function()\n    Larp.Draw.text(tostring(Larp.Storage.get(\"key\")), 1, 1, 10)\nend)\n"
        )
    };
    let a = mod_folder(dir.path(), "storage-a", &main("A"), "");
    let b = mod_folder(dir.path(), "storage-b", &main("B"), "");
    let state = state(dir.path());
    let run = mock_many(&[&a, &b], &["--frames", "1", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    let drawn = |id: &str| -> Vec<String> {
        mod_calls(&run.text, id)
            .into_iter()
            .filter(|line| line.starts_with("draw.text "))
            .collect()
    };
    assert_eq!(
        drawn("example.storage-a"),
        ["draw.text \"A\" x=1 y=1 size=10".to_owned()],
        "{}",
        run.text
    );
    assert_eq!(
        drawn("example.storage-b"),
        ["draw.text \"B\" x=1 y=1 size=10".to_owned()],
        "the same key must hold one value per mod:\n{}",
        run.text
    );
}

const ONE_SECOND_TIMER: &str =
    "Larp.Timer.after(1000, function()\n    Larp.Log.info(\"tick\")\nend)\n";

#[test]
fn each_mod_fires_its_own_timer_once() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(dir.path(), "timer-a", ONE_SECOND_TIMER, "");
    let b = mod_folder(dir.path(), "timer-b", ONE_SECOND_TIMER, "");
    let state = state(dir.path());
    let run = mock_many(&[&a, &b], &["--frames", "70", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("2 timer(s) fired"),
        "each timer must fire once:\n{}",
        run.text
    );
    assert_eq!(
        count(&run.text, "tick"),
        2,
        "two timers, two ticks:\n{}",
        run.text
    );
}

#[test]
fn a_mod_that_errors_leaves_the_run_and_the_others_finish() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(
        dir.path(),
        "flaky",
        "local n = 0\nLarp.OnFrame(function()\n    n = n + 1\n    if n == 2 then error(\"boom\") end\n    Larp.Draw.text(\"a\", 1, 1, 10)\nend)\n",
        "",
    );
    let b = mod_folder(dir.path(), "steady-b", &draw_named("b"), "");
    let c = mod_folder(dir.path(), "steady-c", &draw_named("c"), "");
    let state = state(dir.path());
    let run = mock_many(&[&a, &b, &c], &["--frames", "5", "--state", &state]);
    assert_eq!(
        run.code, 2,
        "one mod failed, so the run exits 2:\n{}",
        run.text
    );
    assert!(
        run.text.contains("stopped: example.flaky: frame 2:") && run.text.contains("boom"),
        "the error must name the mod and the frame:\n{}",
        run.text
    );
    assert!(
        run.text
            .contains("  example.flaky: 2 frame(s), 1 call line(s), 1 error(s)"),
        "the summary must count the failed mod:\n{}",
        run.text
    );
    for id in ["example.steady-b", "example.steady-c"] {
        assert!(
            run.text
                .contains(&format!("  {id}: 5 frame(s), 5 call line(s), 0 error(s)")),
            "{id} must finish every frame:\n{}",
            run.text
        );
    }
    assert!(
        mod_calls(&run.text, "example.steady-b").len() == 5,
        "the other mods must keep drawing after the error:\n{}",
        run.text
    );
}

#[test]
fn a_runaway_mod_is_unloaded_and_the_others_finish() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(
        dir.path(),
        "runaway",
        "Larp.OnFrame(function()\n    while true do end\nend)\n",
        "",
    );
    let b = mod_folder(dir.path(), "calm-b", &draw_named("b"), "");
    let c = mod_folder(dir.path(), "calm-c", &draw_named("c"), "");
    let state = state(dir.path());
    let run = mock_many(&[&a, &b, &c], &["--frames", "4", "--state", &state]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("stopped: example.runaway: frame 1"),
        "the runaway mod must be named:\n{}",
        run.text
    );
    assert!(
        run.text.contains("LIMIT_EXCEEDED") || run.text.contains("instruction budget"),
        "{}",
        run.text
    );
    for id in ["example.calm-b", "example.calm-c"] {
        assert!(
            run.text
                .contains(&format!("  {id}: 4 frame(s), 4 call line(s), 0 error(s)")),
            "{id} must finish every frame:\n{}",
            run.text
        );
    }
    assert!(!run.text.contains("panic"), "{}", run.text);
}

#[test]
fn a_refused_mod_does_not_stop_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(
        dir.path(),
        "wants-network",
        "Larp.Log.info(\"never runs\")\n",
        "",
    );
    let manifest = fs::read_to_string(a.join("mod.toml"))
        .unwrap()
        .replace("network = false", "network = true");
    fs::write(a.join("mod.toml"), manifest).unwrap();
    let b = mod_folder(dir.path(), "allowed-b", &draw_named("b"), "");
    let c = mod_folder(dir.path(), "allowed-c", &draw_named("c"), "");
    let state = state(dir.path());
    let run = mock_many(&[&a, &b, &c], &["--frames", "2", "--state", &state]);
    assert_eq!(run.code, 1, "a refused mod exits 1:\n{}", run.text);
    assert!(
        run.text.contains("example.wants-network") && run.text.contains("refused:"),
        "the refusal must name the mod:\n{}",
        run.text
    );
    assert!(!run.text.contains("never runs"), "{}", run.text);
    for id in ["example.allowed-b", "example.allowed-c"] {
        assert!(
            run.text
                .contains(&format!("  {id}: 2 frame(s), 2 call line(s), 0 error(s)")),
            "{id} must load and run:\n{}",
            run.text
        );
    }
}

#[test]
fn each_mod_keeps_its_own_asset_folder() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(dir.path(), "assets-a", "Larp.Log.info(\"a\")\n", "");
    let b = mod_folder(dir.path(), "assets-b", "Larp.Log.info(\"b\")\n", "");
    for (folder, text) in [(&a, "from a"), (&b, "from b")] {
        fs::create_dir_all(folder.join("assets")).unwrap();
        fs::write(folder.join("assets/marker.txt"), text).unwrap();
    }
    let state = state(dir.path());
    let run = mock_many(&[&a, &b], &["--frames", "1", "--state", &state]);
    assert_eq!(run.code, 0, "{}", run.text);
    let read = |id: &str| {
        fs::read_to_string(
            dir.path()
                .join("state/mods/LarpHook/packages")
                .join(id)
                .join("assets/marker.txt"),
        )
        .unwrap()
    };
    assert_eq!(read("example.assets-a"), "from a", "{}", run.text);
    assert_eq!(
        read("example.assets-b"),
        "from b",
        "each mod must keep its own assets:\n{}",
        run.text
    );
}

#[test]
fn an_input_line_can_name_one_mod() {
    let dir = tempfile::tempdir().unwrap();
    let main = |name: &str| {
        format!(
            "Larp.OnFrame(function()\n    Larp.Draw.text(\"{name}=\" .. tostring(Larp.Input.isDown(\"p\")), 1, 1, 10)\nend)\n"
        )
    };
    let a = mod_folder(dir.path(), "keyed-a", &main("a"), "");
    let b = mod_folder(dir.path(), "keyed-b", &main("b"), "");
    let input = script(dir.path(), "input.txt", "2 example.keyed-a key.down p\n");
    let state = state(dir.path());
    let run = mock_many(
        &[&a, &b],
        &["--frames", "2", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(
        mod_calls(&run.text, "example.keyed-a")
            .into_iter()
            .filter(|line| line.starts_with("draw.text "))
            .collect::<Vec<_>>(),
        [
            "draw.text \"a=false\" x=1 y=1 size=10".to_owned(),
            "draw.text \"a=true\" x=1 y=1 size=10".to_owned(),
        ],
        "{}",
        run.text
    );
    assert_eq!(
        mod_calls(&run.text, "example.keyed-b")
            .into_iter()
            .filter(|line| line.starts_with("draw.text "))
            .collect::<Vec<_>>(),
        [
            "draw.text \"b=false\" x=1 y=1 size=10".to_owned(),
            "draw.text \"b=false\" x=1 y=1 size=10".to_owned(),
        ],
        "the key must reach only the mod the line names:\n{}",
        run.text
    );
}

#[test]
fn an_input_line_without_a_mod_id_is_refused_when_several_run() {
    let dir = tempfile::tempdir().unwrap();
    let a = mod_folder(dir.path(), "needs-id-a", "Larp.Log.info(\"ran\")\n", "");
    let b = mod_folder(dir.path(), "needs-id-b", "Larp.Log.info(\"ran\")\n", "");
    let input = script(dir.path(), "input.txt", "2 key.down w\n");
    let state = state(dir.path());
    let run = mock_many(
        &[&a, &b],
        &["--frames", "2", "--state", &state, "--input", &input],
    );
    assert_eq!(run.code, 1, "{}", run.text);
    assert!(
        run.text.contains("say which one the line is for"),
        "{}",
        run.text
    );
}
