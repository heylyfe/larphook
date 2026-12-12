use super::*;
use larphook_host::MockHost;
use tempfile::tempdir;

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "v1.3.1-amd-rc.4".to_owned(),
        architecture: "x86_64".to_owned(),
        executable_sha256: "ab".repeat(32),
        executable_size: 10,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

fn mock_host() -> Arc<MockHost> {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    host
}

fn manifest_for(release: &str, architecture: &str) -> CompatibilityManifest {
    CompatibilityManifest::parse(&format!(
        "schema_version = 1\n[build]\nrelease = \"{release}\"\narchitecture = \"{architecture}\"\nadapter_version = \"{VERSION}\"\n[capabilities]\nlua = true\n"
    ))
    .unwrap()
}

#[test]
fn host_build_info_uses_the_release_the_host_supplies() {
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let build = host_build_info(&layout, &HostBuild::new("v1.3.1-amd-rc.4", "x86_64"));
    assert_eq!(build.release, "v1.3.1-amd-rc.4");
    assert_eq!(build.architecture, "x86_64");
    let report = manifest_for("v1.3.1-amd-rc.4", "x86_64").check(&build);
    assert_eq!(report.status, CompatibilityStatus::Verified);
    assert!(report.capabilities.has("lua"));
}

#[cfg(windows)]
#[test]
fn host_build_reads_the_release_from_the_executable() {
    let source = std::path::Path::new("C:\\Windows\\System32\\notepad.exe");
    if !source.is_file() {
        return;
    }
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    std::fs::create_dir_all(layout.root().join("bin")).unwrap();
    std::fs::copy(source, layout.root().join("bin").join("larp.exe")).unwrap();
    let host = host_build(&layout);
    assert!(!host.is_empty(), "the copy has a version resource");
    let build = host_build_info(&layout, &host);
    assert_ne!(build.release, "unknown");
    assert!(!build.executable_sha256.is_empty());
    println!("host_build release {}", build.release);
}

#[cfg(windows)]
#[test]
fn host_build_stays_unknown_without_an_executable() {
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    assert!(host_build(&layout).is_empty());
}

#[test]
fn host_build_info_reports_unknown_when_the_host_supplies_nothing() {
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let build = host_build_info(&layout, &HostBuild::default());
    assert_eq!(build.release, "unknown");
    assert_eq!(build.architecture, std::env::consts::ARCH);
    let report = manifest_for("v1.3.1-amd-rc.4", std::env::consts::ARCH).check(&build);
    assert_eq!(report.status, CompatibilityStatus::Incompatible);
    for name in larphook_core::capabilities::GAME_CAPABILITIES {
        assert!(!report.capabilities.has(name), "{name} must stay off");
    }
}

fn layout_with_mod(dir: &tempfile::TempDir, id: &str, main: &str) -> Layout {
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let package = layout.packages_dir().join(id);
    std::fs::create_dir_all(&package).unwrap();
    let manifest = format!(
        r#"
schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
"#
    );
    std::fs::write(package.join("mod.toml"), manifest).unwrap();
    std::fs::write(package.join("main.lua"), main).unwrap();
    layout
}

#[test]
fn startup_loads_a_valid_package_and_writes_a_session() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
    else {
        panic!("expected a running runtime");
    };
    assert_eq!(runtime.report().loaded, ["example.hud"]);
    assert!(runtime.report().rejected.is_empty());
    runtime.tick(0);
    runtime.shutdown();

    let logger = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        logger.contains(&format!("LarpHook {} starting", env!("CARGO_PKG_VERSION"))),
        "{logger}"
    );
    assert!(
        logger.contains("[packages] [example.hud] loaded"),
        "{logger}"
    );
    assert!(logger.contains("[lua] [example.hud] loaded"), "{logger}");
    let session = larphook_diagnostics::read_session(&layout.session_path()).unwrap();
    assert!(session.clean_shutdown);
    assert_eq!(session.loaded_mods, ["example.hud"]);
}

#[test]
fn a_broken_package_does_not_stop_a_valid_one() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.good", "Larp.Log.info('good')");
    let broken = layout.packages_dir().join("example.broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("mod.toml"), "this is not toml").unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert_eq!(runtime.report().loaded, ["example.good"]);
    assert!(
        runtime
            .report()
            .rejected
            .iter()
            .any(|r| r.id == "example.broken")
    );
    runtime.shutdown();
}

#[test]
fn safe_mode_loads_no_packages() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions { safe_mode: true }).unwrap()
    else {
        panic!()
    };
    assert!(runtime.report().loaded.is_empty());
    runtime.shutdown();
}

#[test]
fn disabled_framework_starts_nothing() {
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let config = Config {
        framework: larphook_core::config::FrameworkConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };
    config.save_atomic(&layout.config_path()).unwrap();
    let startup = Runtime::start(layout, mock_host(), StartOptions::default()).unwrap();
    assert!(matches!(startup, Startup::Disabled));
}

#[test]
fn a_mod_the_player_turned_off_is_not_loaded() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
    let mut config = Config::default();
    config.mods.disabled.push("example.hud".to_owned());
    layout.ensure_dirs().unwrap();
    config.save_atomic(&layout.config_path()).unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert!(runtime.report().loaded.is_empty());
    assert!(
        runtime.report().rejected.is_empty(),
        "a mod you turned off on purpose is not a failure"
    );
    runtime.shutdown();
    let text = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(text.contains("you turned this mod off"), "{text}");
}

#[test]
fn an_unclean_previous_session_is_reported() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
    layout.ensure_dirs().unwrap();
    // Simulate a crash: session present, clean_shutdown false.
    let (mut tracker, _) =
        SessionTracker::begin(layout.session_path(), VERSION, "v1.3.1-amd-rc.4:ab").unwrap();
    tracker.stage("packages").unwrap();
    tracker.loaded_mod("example.hud").unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert!(runtime.report().recovered.is_some());
    runtime.shutdown();
}

#[test]
fn a_mod_with_repeated_timer_errors_is_quarantined() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(
        &dir,
        "example.bad",
        "Larp.Timer.every(1, function() error('boom') end)",
    );
    let mut config = Config::default();
    config.lua.error_quarantine_threshold = 2;
    layout.ensure_dirs().unwrap();
    config.save_atomic(&layout.config_path()).unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert_eq!(runtime.report().loaded, ["example.bad"]);
    runtime.tick(1);
    runtime.tick(2);
    assert!(
        runtime.report().loaded.is_empty(),
        "the mod must be quarantined"
    );
    runtime.shutdown();
}

#[test]
fn a_mod_can_subscribe_to_framework_ready() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(
        &dir,
        "example.ready",
        r#"
        Larp.Events.on("framework.ready", function(payload)
            Larp.Log.info("ready " .. tostring(payload.version))
        end)
        "#,
    );
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    runtime.tick(0);
    runtime.shutdown();
    let text = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        text.contains(&format!("ready {}", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
}

#[test]
fn native_packages_are_rejected_honestly() {
    let dir = tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let package = layout.packages_dir().join("example.native");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        r#"
schema_version = 1
[mod]
id = "example.native"
name = "Native"
version = "1.0.0"
type = "native"
entry = "plugin.dll"
"#,
    )
    .unwrap();
    std::fs::write(package.join("plugin.dll"), "MZ").unwrap();
    let config = Config {
        security: larphook_core::config::SecurityConfig {
            allow_native_packages: true,
            ..Default::default()
        },
        ..Default::default()
    };
    config.save_atomic(&layout.config_path()).unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert!(runtime.report().loaded.is_empty());
    assert!(
        runtime
            .report()
            .rejected
            .iter()
            .any(|r| r.id == "example.native" && r.code == ErrorCode::Unsupported)
    );
    runtime.shutdown();
}

#[test]
fn a_reload_changes_behaviour_and_keeps_one_script() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.reload", "Larp.Log.info('one')");
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    std::fs::write(
        layout.packages_dir().join("example.reload/main.lua"),
        "Larp.Log.info('two')",
    )
    .unwrap();
    runtime.reload("example.reload").unwrap();
    std::fs::write(
        layout.packages_dir().join("example.reload/main.lua"),
        "this is not lua",
    )
    .unwrap();
    assert!(runtime.reload("example.reload").is_err());
    assert_eq!(runtime.report().loaded, ["example.reload"]);
    runtime.shutdown();
    let text = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        text.contains("two"),
        "the successful reload must have run: {text}"
    );
    assert!(
        text.contains("syntax error"),
        "the failed reload must be logged: {text}"
    );
}

#[test]
fn a_reload_marker_triggers_a_reload_when_hot_reload_is_on() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.reload", "");
    layout.ensure_dirs().unwrap();
    std::fs::write(
        layout.larphook_dir().join("compatibility.toml"),
        "schema_version = 1\nhot_reload = true\n[build]\nrelease = \"v1.3.1-amd-rc.4\"\narchitecture = \"x86_64\"\nadapter_version = \"0.2.0\"\n",
    )
    .unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    std::fs::write(
        layout.packages_dir().join("example.reload/main.lua"),
        "Larp.Log.info('reloaded from marker')",
    )
    .unwrap();
    std::fs::write(layout.packages_dir().join(".reload-example.reload"), "").unwrap();
    std::thread::sleep(Duration::from_millis(260));
    runtime.tick(10);
    assert!(
        !layout
            .packages_dir()
            .join(".reload-example.reload")
            .exists()
    );
    runtime.shutdown();
    let text = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(text.contains("reloaded from marker"), "{text}");
}

#[test]
fn the_native_abi_reports_this_build() {
    // The ABI state is process-wide and set by `Runtime::start`, so start a
    // runtime here instead of depending on another test having done it.
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.abi", "");
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!("expected a running runtime");
    };
    let api = api();
    assert!(api.is_compatible());
    assert!(api.capability(c"lua"));
    assert!(!api.capability(c"player.position"));
    let version = api.version.expect("version function");
    // SAFETY: the host returns a static NUL-terminated string.
    let text = unsafe { std::ffi::CStr::from_ptr(version()) };
    assert_eq!(text.to_str().unwrap(), VERSION);
    runtime.shutdown();
}

#[test]
fn world_transitions_and_game_commands_are_refused_without_a_host() {
    let dir = tempdir().unwrap();
    let layout = layout_with_mod(&dir, "example.hud", "");
    let Startup::Running(runtime) =
        Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    assert_eq!(runtime.lifecycle(), LifecycleState::HostReady);
    assert!(!runtime.report().capabilities.has("player.position"));
    runtime.shutdown();
}
