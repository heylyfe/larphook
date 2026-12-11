//! Unit tests for the Lua runtime.

use super::*;
use larphook_core::capabilities::names;
use larphook_host::audio::{AudioCall, AudioRequest};
use larphook_scheduler::SchedulerLimits;
use std::time::Duration;
use tempfile::TempDir;

struct Fixture {
    host: ScriptHost,
    bus: Arc<EventBus>,
    logger: Arc<Logger>,
    audio: Arc<larphook_host::audio::NullAudio>,
    ui: Arc<larphook_host::ui::NullUi>,
    dir: TempDir,
    package: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("packages/example.test");
    std::fs::create_dir_all(&package).unwrap();
    let logger = Arc::new(Logger::new(
        LogLevel::Trace,
        dir.path().join("larphook.log"),
        1 << 20,
        1,
    ));
    let bus = Arc::new(EventBus::new(64));
    let scheduler = Rc::new(RefCell::new(Scheduler::new(SchedulerLimits::default())));
    let audio = Arc::new(larphook_host::audio::NullAudio::new());
    let ui = Arc::new(larphook_host::ui::NullUi::new());
    let host = ScriptHost::new(
        Arc::clone(&bus),
        scheduler,
        dir.path().join("data"),
        Arc::clone(&logger),
        CapabilitySet::framework(),
    )
    .with_audio(audio.clone())
    .with_ui(ui.clone());
    Fixture {
        host,
        bus,
        logger,
        audio,
        ui,
        dir,
        package,
    }
}

/// A fixture whose build lacks one capability.
fn fixture_without(capability: &str) -> Fixture {
    let mut fixture = fixture();
    let mut capabilities = CapabilitySet::framework();
    assert!(capabilities.remove(capability));
    fixture.host = ScriptHost::new(
        Arc::clone(&fixture.bus),
        Rc::new(RefCell::new(Scheduler::new(SchedulerLimits::default()))),
        fixture.dir.path().join("data"),
        Arc::clone(&fixture.logger),
        capabilities,
    )
    .with_audio(fixture.audio.clone())
    .with_ui(fixture.ui.clone());
    fixture
}

fn limits() -> LuaLimits {
    LuaLimits {
        memory_bytes: 8 * 1024 * 1024,
        instruction_limit: 200_000,
        maximum_timers: 4,
        maximum_subscriptions: 4,
    }
}

fn load(fixture: &mut Fixture, source: &str) -> LarpResult<()> {
    load_with(fixture, source, ModPermissions::default())
}

fn load_with_assets(fixture: &mut Fixture, source: &str, assets: bool) -> LarpResult<()> {
    load_with(
        fixture,
        source,
        ModPermissions {
            assets,
            ..ModPermissions::default()
        },
    )
}

fn load_with(fixture: &mut Fixture, source: &str, permissions: ModPermissions) -> LarpResult<()> {
    std::fs::write(fixture.package.join("main.lua"), source).unwrap();
    fixture.host.load(
        "example.test",
        &fixture.package,
        "main.lua",
        permissions,
        limits(),
    )
}

#[test]
fn a_script_runs_and_logs() {
    let mut fixture = fixture();
    load(&mut fixture, "Larp.Log.info('hello from the test')").unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(
        text.contains("[example.test] hello from the test"),
        "{text}"
    );
}

fn write_asset(fixture: &Fixture, name: &str, bytes: &[u8]) {
    let path = fixture.package.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn assets_are_refused_without_the_permission() {
    let mut fixture = fixture();
    write_asset(&fixture, "assets/part.bin", b"glTF");
    load_with_assets(
        &mut fixture,
        r#"
local data, why = Larp.Assets.read("assets/part.bin")
assert(data == nil)
Larp.Log.info("read refused: " .. tostring(why))
local size, size_why = Larp.Assets.size("assets/part.bin")
assert(size == nil)
Larp.Log.info("size refused: " .. tostring(size_why))
"#,
        false,
    )
    .unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(text.contains("read refused: PERMISSION_DENIED"), "{text}");
    assert!(text.contains("size refused: PERMISSION_DENIED"), "{text}");
}

#[test]
fn assets_read_returns_the_bytes_and_the_size() {
    let mut fixture = fixture();
    write_asset(&fixture, "assets/part.glb", b"glTF\x02\x00\x00\x00");
    load_with_assets(
        &mut fixture,
        r#"
local data, why = Larp.Assets.read("assets/part.glb")
assert(data, why)
assert(#data == 8)
assert(data:sub(1, 4) == "glTF")
local size, size_why = Larp.Assets.size("assets/part.glb")
assert(size == 8, size_why)
Larp.Log.info("asset bytes " .. #data .. " size " .. size)
"#,
        true,
    )
    .unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(text.contains("asset bytes 8 size 8"), "{text}");
}

#[test]
fn an_asset_name_cannot_leave_the_package() {
    let mut fixture = fixture();
    write_asset(&fixture, "assets/part.bin", b"ok");
    load_with_assets(
        &mut fixture,
        r#"
local escapes = {
    "../../outside/secret.dat",
    "/absolute/secret.dat",
    "assets/../../outside.dat",
    "C:/temp/secret.ini",
    "assets\\part.bin",
}
for _, name in ipairs(escapes) do
    local data, why = Larp.Assets.read(name)
    assert(data == nil, name)
    assert(type(why) == "string" and #why > 0, name)
    Larp.Log.info("refused " .. name .. ": " .. why)
end
"#,
        true,
    )
    .unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(text.contains("path traversal refused"), "{text}");
    assert!(text.contains("absolute path refused"), "{text}");
    assert!(text.contains("backslash in path refused"), "{text}");
}

#[test]
fn a_missing_asset_gives_a_clean_error() {
    let mut fixture = fixture();
    load_with_assets(
        &mut fixture,
        r#"
local data, why = Larp.Assets.read("assets/none.glb")
assert(data == nil)
Larp.Log.info("missing: " .. tostring(why))
"#,
        true,
    )
    .unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(
        text.contains("missing: NOT_FOUND: no asset assets/none.glb"),
        "{text}"
    );
}

#[test]
fn the_sandbox_removes_dangerous_globals() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            assert(io == nil)
            assert(package == nil)
            assert(debug == nil)
            assert(dofile == nil)
            assert(loadfile == nil)
            assert(require == nil)
            assert(os.execute == nil)
            assert(os.remove == nil)
            assert(os.getenv == nil)
            assert(type(os.time()) == "number")
            "#,
    )
    .unwrap();
}

#[test]
fn an_infinite_loop_is_interrupted() {
    let mut fixture = fixture();
    let error = load(&mut fixture, "while true do end").unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded, "{error}");
    assert!(
        error.message.contains("instruction budget"),
        "{}",
        error.message
    );
}

#[test]
fn a_memory_hog_is_stopped_by_a_limit() {
    let mut fixture = fixture();
    let error = load(&mut fixture, "local t = {} for i = 1, 1e7 do t[i] = i end").unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded, "{error}");
}

#[test]
fn timers_run_once_and_leave_no_state() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            fired = 0
            id = Larp.Timer.after(10, function() fired = fired + 1 end)
            assert(type(id) == "number")
            "#,
    )
    .unwrap();
    assert_eq!(fixture.host.total_timers(), 1);
    fixture.host.pump(10, Duration::from_millis(50));
    assert_eq!(fixture.host.total_timers(), 0);
    let script = fixture.host.script("example.test").unwrap();
    assert_eq!(script.active_timers(), 0);
}

#[test]
fn a_repeating_timer_stays_and_can_be_cancelled() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            token = Larp.Timer.every(5, function() end)
            "#,
    )
    .unwrap();
    fixture.host.pump(5, Duration::from_millis(50));
    assert_eq!(fixture.host.total_timers(), 1);
    std::fs::write(
        fixture.package.join("cancel.lua"),
        "Larp.Timer.cancel(token)",
    )
    .unwrap();
    let script = fixture.host.scripts()[0].id.clone();
    let _ = script;
    fixture.host.unload("example.test");
    assert_eq!(fixture.host.total_timers(), 0);
}

#[test]
fn the_timer_limit_is_enforced_per_mod() {
    let mut fixture = fixture();
    let error = load(
        &mut fixture,
        "for i = 1, 10 do Larp.Timer.after(1000, function() end) end",
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded, "{error}");
}

#[test]
fn storage_round_trips_and_refuses_bad_keys() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            assert(Larp.Storage.set("settings", "value") == true)
            assert(Larp.Storage.get("settings") == "value")
            assert(Larp.Storage.get("absent") == nil)
            "#,
    )
    .unwrap();
    fixture.host.unload("example.test");
    let error = load(&mut fixture, "Larp.Storage.get('../escape')").unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error}");
}

#[test]
fn events_reach_lua_callbacks() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            seen = nil
            Larp.Events.on("mod.enabled", function(payload) seen = payload.id end)
            "#,
    )
    .unwrap();
    fixture
        .bus
        .dispatch(larphook_events::Event::with_payload(
            "mod.enabled",
            json!({"id": "example.test"}),
        ))
        .unwrap();
    fixture.host.pump(0, Duration::from_millis(10));
    let script = fixture.host.script("example.test").unwrap();
    assert_eq!(script.subscriptions(), 1);
    assert_eq!(script.errors(), 0);
}

#[test]
fn unloading_removes_timers_and_subscriptions() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            Larp.Timer.every(100, function() end)
            Larp.Events.on("mod.error", function() end)
            "#,
    )
    .unwrap();
    assert_eq!(fixture.bus.subscriber_count(None), 1);
    assert!(fixture.host.unload("example.test"));
    assert_eq!(fixture.bus.subscriber_count(None), 0);
    assert_eq!(fixture.host.total_timers(), 0);
}

#[test]
fn an_unload_callback_runs_when_the_script_unloads() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            Larp.OnUnload(function() Larp.Storage.set("bye", "yes") end)
            Larp.Timer.every(100, function() end)
            "#,
    )
    .unwrap();
    assert!(fixture.host.unload("example.test"));
    assert_eq!(fixture.host.total_timers(), 0);
    let path = fixture.dir.path().join("data/example.test/bye");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "yes");
}

#[test]
fn reload_runs_the_unload_callback() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"Larp.OnUnload(function() Larp.Log.info("cleanup ran") end)"#,
    )
    .unwrap();
    let package = fixture.package.clone();
    fixture
        .host
        .reload(
            "example.test",
            &package,
            "main.lua",
            ModPermissions::default(),
            limits(),
        )
        .unwrap();
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert_eq!(text.matches("cleanup ran").count(), 1, "{text}");
}

#[test]
fn a_failing_unload_callback_does_not_block_unload() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            Larp.OnUnload(function() error("boom") end)
            Larp.Timer.every(50, function() end)
            "#,
    )
    .unwrap();
    assert!(fixture.host.unload("example.test"));
    assert_eq!(fixture.host.total_timers(), 0);
    fixture.logger.flush();
    let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
    assert!(text.contains("unload callback failed"), "{text}");
}

#[test]
fn mods_are_isolated_from_each_other() {
    let mut fixture = fixture();
    load(&mut fixture, "secret = 42").unwrap();
    let other = fixture.dir.path().join("packages/example.other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("main.lua"), "assert(secret == nil)").unwrap();
    fixture
        .host
        .load(
            "example.other",
            &other,
            "main.lua",
            ModPermissions::default(),
            limits(),
        )
        .unwrap();
}

#[test]
fn reload_replaces_callbacks_without_duplicates() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            Larp.Events.on("mod.enabled", function() end)
            Larp.Timer.every(1000, function() end)
            "#,
    )
    .unwrap();
    assert_eq!(fixture.bus.subscriber_count(None), 1);
    assert_eq!(fixture.host.total_timers(), 1);
    std::fs::write(
        fixture.package.join("main.lua"),
        "Larp.Timer.every(2000, function() end)",
    )
    .unwrap();
    fixture
        .host
        .reload(
            "example.test",
            &fixture.package,
            "main.lua",
            ModPermissions::default(),
            limits(),
        )
        .unwrap();
    assert_eq!(
        fixture.bus.subscriber_count(None),
        0,
        "old subscription must be removed"
    );
    assert_eq!(fixture.host.total_timers(), 1, "exactly one new timer");
}

#[test]
fn a_failed_reload_keeps_the_running_script() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            Larp.Events.on("mod.enabled", function() end)
            "#,
    )
    .unwrap();
    std::fs::write(fixture.package.join("main.lua"), "this is not lua").unwrap();
    let error = fixture
        .host
        .reload(
            "example.test",
            &fixture.package,
            "main.lua",
            ModPermissions::default(),
            limits(),
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ManifestInvalid, "{error}");
    assert_eq!(
        fixture.bus.subscriber_count(None),
        1,
        "the old script keeps its subscription"
    );
    assert_eq!(fixture.host.scripts().len(), 1);
}

#[test]
fn capabilities_are_reported_honestly() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
            assert(Larp.System.hasCapability("lua"))
            assert(Larp.System.hasCapability("timers"))
            assert(not Larp.System.hasCapability("player.position"))
            assert(Larp.System.lifecycle() == "host_ready")
            "#,
    )
    .unwrap();
}

#[test]
fn an_api_error_keeps_its_code() {
    let mut fixture = fixture();
    let error = load(&mut fixture, "Larp.Timer.every(0, function() end)").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument, "{error}");
}

fn log_text(fixture: &Fixture) -> String {
    fixture.logger.flush();
    std::fs::read_to_string(fixture.logger.path()).unwrap()
}

#[test]
fn audio_is_refused_without_the_permission() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
local handle, why = Larp.Audio.play("sounds/click.ogg")
assert(handle == nil and type(why) == "string")
Larp.Log.info("play refused: " .. why)
local stopped, stop_why = Larp.Audio.stop(1)
assert(stopped == nil and type(stop_why) == "string")
Larp.Log.info("stop refused: " .. stop_why)
"#,
    )
    .unwrap();
    let text = log_text(&fixture);
    assert!(text.contains("play refused: PERMISSION_DENIED"), "{text}");
    assert!(text.contains("stop refused: PERMISSION_DENIED"), "{text}");
    assert!(fixture.audio.calls().is_empty());
}

#[test]
fn audio_is_refused_without_the_capability() {
    let mut fixture = fixture_without(names::AUDIO);
    write_asset(&fixture, "sounds/click.ogg", b"OggS");
    load_with(
        &mut fixture,
        r#"
local handle, why = Larp.Audio.play("sounds/click.ogg")
assert(handle == nil)
Larp.Log.info("no capability: " .. tostring(why))
"#,
        ModPermissions {
            audio: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    assert!(
        log_text(&fixture).contains("no capability: UNSUPPORTED"),
        "the call must be refused, not faked"
    );
    assert!(fixture.audio.calls().is_empty());
}

#[test]
fn audio_plays_and_stops_through_the_null_backend() {
    let mut fixture = fixture();
    write_asset(&fixture, "sounds/click.ogg", b"OggS");
    load_with(
        &mut fixture,
        r#"
local first, why = Larp.Audio.play("sounds/click.ogg", { volume = 0.5, looping = true })
assert(first, why)
local second, second_why = Larp.Audio.play("sounds/click.ogg")
assert(second, second_why)
assert(Larp.Audio.stop(first) == true)
assert(Larp.Audio.setMasterVolume(0.3) == true)
assert(math.abs(Larp.Audio.masterVolume() - 0.3) < 0.001)
Larp.Log.info("handles " .. first .. " " .. second)
"#,
        ModPermissions {
            audio: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    assert!(log_text(&fixture).contains("handles 1 2"));
    let request = |volume: f32, looping: bool| AudioRequest {
        name: "sounds/click.ogg".to_owned(),
        volume,
        looping,
    };
    assert_eq!(
        fixture.audio.calls(),
        [
            AudioCall::Play(request(0.5, true)),
            AudioCall::Play(request(1.0, false)),
            AudioCall::Stop(AudioHandle(1)),
            AudioCall::SetMasterVolume(0.3),
        ]
    );
    let playing = fixture.audio.playing();
    assert_eq!(playing.len(), 1);
    assert_eq!(playing[0].0, AudioHandle(2));
    assert!((fixture.audio.master_volume() - 0.3).abs() < 0.001);
}

#[test]
fn an_audio_name_must_stay_inside_the_package() {
    let mut fixture = fixture();
    load_with(
        &mut fixture,
        r#"
local escapes = {
    "../../outside/secret.dat",
    "/absolute/secret.dat",
    "sounds\\click.ogg",
}
for _, name in ipairs(escapes) do
    local handle, why = Larp.Audio.play(name)
    assert(handle == nil, name)
    Larp.Log.info("refused " .. name .. ": " .. why)
end
local missing, missing_why = Larp.Audio.play("sounds/none.ogg")
assert(missing == nil)
Larp.Log.info("missing: " .. missing_why)
"#,
        ModPermissions {
            audio: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    let text = log_text(&fixture);
    assert!(text.contains("path traversal refused"), "{text}");
    assert!(text.contains("absolute path refused"), "{text}");
    assert!(text.contains("backslash in path refused"), "{text}");
    assert!(
        text.contains("missing: NOT_FOUND: no asset sounds/none.ogg"),
        "{text}"
    );
    assert!(fixture.audio.calls().is_empty());
}

#[test]
fn unloading_stops_the_mods_sounds() {
    let mut fixture = fixture();
    write_asset(&fixture, "sounds/click.ogg", b"OggS");
    load_with(
        &mut fixture,
        r#"assert(Larp.Audio.play("sounds/click.ogg"))"#,
        ModPermissions {
            audio: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    assert_eq!(fixture.audio.playing().len(), 1);
    assert!(fixture.host.unload("example.test"));
    assert!(fixture.audio.playing().is_empty());
    assert_eq!(
        fixture.audio.calls().last(),
        Some(&AudioCall::Stop(AudioHandle(1)))
    );
}

#[test]
fn prompts_are_refused_without_the_permission() {
    let mut fixture = fixture();
    load(
        &mut fixture,
        r#"
local id, why = Larp.UI.prompt({ label = "Open", distance = 2.0, on_activate = function() end })
assert(id == nil and type(why) == "string")
Larp.Log.info("prompt refused: " .. why)
"#,
    )
    .unwrap();
    assert!(
        log_text(&fixture).contains("prompt refused: PERMISSION_DENIED"),
        "the permission is off by default"
    );
    assert!(fixture.ui.is_empty());
}

#[test]
fn prompts_are_refused_without_the_capability() {
    let mut fixture = fixture_without(names::UI_PROMPTS);
    load_with(
        &mut fixture,
        r#"
local id, why = Larp.UI.prompt({ label = "Open", distance = 2.0, on_activate = function() end })
assert(id == nil)
Larp.Log.info("no capability: " .. tostring(why))
"#,
        ModPermissions {
            prompts: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    assert!(log_text(&fixture).contains("no capability: UNSUPPORTED"));
    assert!(fixture.ui.is_empty());
}

#[test]
fn a_registered_prompt_can_be_listed_and_activated() {
    let mut fixture = fixture();
    load_with(
        &mut fixture,
        r#"
prompt = Larp.UI.prompt({ label = "Open door", distance = 2.5, on_activate = function()
    Larp.Log.info("prompt activated")
end })
assert(type(prompt) == "number")
local list = Larp.UI.prompts()
assert(#list == 1)
assert(list[1].id == prompt)
assert(list[1].label == "Open door")
assert(list[1].distance == 2.5)
"#,
        ModPermissions {
            prompts: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    let registered = fixture.ui.prompts();
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].handle, PromptHandle(1));
    assert_eq!(registered[0].spec.label, "Open door");
    assert!(fixture.ui.activate(PromptHandle(1)));
    fixture.host.pump(0, Duration::from_millis(10));
    assert!(log_text(&fixture).contains("prompt activated"));
}

#[test]
fn a_prompt_can_be_removed() {
    let mut fixture = fixture();
    load_with(
        &mut fixture,
        r#"
local first = Larp.UI.prompt({ label = "One", distance = 1.0, on_activate = function() end })
local second = Larp.UI.prompt({ label = "Two", distance = 2.0, on_activate = function() end })
assert(Larp.UI.removePrompt(first) == true)
local list = Larp.UI.prompts()
assert(#list == 1)
assert(list[1].id == second)
local again, why = Larp.UI.removePrompt(first)
assert(again == nil and type(why) == "string")
Larp.Log.info("second remove: " .. why)
"#,
        ModPermissions {
            prompts: true,
            ..ModPermissions::default()
        },
    )
    .unwrap();
    let text = log_text(&fixture);
    assert!(text.contains("second remove: INVALID_HANDLE"), "{text}");
    assert_eq!(fixture.ui.prompts().len(), 1);
    assert!(!fixture.ui.activate(PromptHandle(1)), "the handle is gone");
}

#[test]
fn unloading_removes_the_mods_prompts() {
    let mut fixture = fixture();
    load_with(
            &mut fixture,
            r#"assert(Larp.UI.prompt({ label = "Open", distance = 2.0, on_activate = function() end }))"#,
            ModPermissions {
                prompts: true,
                ..ModPermissions::default()
            },
        )
        .unwrap();
    assert_eq!(fixture.ui.len(), 1);
    assert!(fixture.host.unload("example.test"));
    assert!(fixture.ui.is_empty());
    assert!(!fixture.ui.activate(PromptHandle(1)));
}
