//! `larphook-cli doctor`: it shows the last loader proof line from the log.

use std::fs;
use std::process::Command;

#[test]
fn doctor_prints_the_last_load_line_from_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Larp Game Folder");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/larp.exe"), b"fake game build").unwrap();
    fs::create_dir_all(root.join("mods/LarpHook/packages")).unwrap();
    fs::create_dir_all(root.join("mods/LarpHook/logs")).unwrap();
    fs::write(root.join("mods/larphook.dll"), b"fake loader").unwrap();
    let log = concat!(
        r"[2026-12-15T09:00:00.000Z] [INFO ] [loader] loaded: LarpHook 0.5.0 | dll C:\Old\Larp\mods\larphook.dll | process C:\Old\Larp\bin\larp.exe | time 2026-12-15T09:00:00.000Z",
        "\n",
        r"[2026-12-15T09:00:01.000Z] [INFO ] [loader] loaded: LarpHook 0.5.0 | dll C:\Larp Game Folder\mods\larphook.dll | process C:\Larp Game Folder\bin\larp.exe | time 2026-12-15T09:00:01.000Z",
        "\n",
        "[2026-12-15T09:00:02.000Z] [INFO ] [core] shutdown\n"
    );
    fs::write(root.join("mods/LarpHook/logs/larphook.log"), log).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_larphook-cli"))
        .arg("--root")
        .arg(&root)
        .arg("doctor")
        .output()
        .expect("the cli binary runs");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{text}");

    let last_load: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("last load:"))
        .collect();
    assert_eq!(last_load.len(), 1, "{text}");
    assert_eq!(
        last_load[0],
        r"[ OK ] last load: LarpHook 0.5.0 | dll C:\Larp Game Folder\mods\larphook.dll | process C:\Larp Game Folder\bin\larp.exe | time 2026-12-15T09:00:01.000Z",
        "{text}"
    );
}
