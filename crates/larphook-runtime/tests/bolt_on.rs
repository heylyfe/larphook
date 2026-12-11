//! The Bolt-On attachments package.
//!
//! Seven checks call the shipped `main.lua` in a Lua state with a small stub
//! `Larp` API (log and storage only). One check loads the package through the
//! real runtime. None of them starts LarpCity.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_runtime::{Runtime, StartOptions, Startup};
use mlua::Lua;

type Store = Rc<RefCell<HashMap<String, String>>>;

fn package_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/bolt-on")
}

struct Harness {
    lua: Lua,
    logs: Rc<RefCell<Vec<String>>>,
}

impl Harness {
    fn new(storage: Store) -> Self {
        let lua = Lua::new();
        let logs = Rc::new(RefCell::new(Vec::new()));

        let larp = lua.create_table().unwrap();
        larp.set("API_VERSION", 1).unwrap();
        larp.set("MOD_ID", "larp.bolt-on").unwrap();

        let log = lua.create_table().unwrap();
        for name in ["info", "warn", "error", "debug", "trace"] {
            let logs = Rc::clone(&logs);
            let write = lua
                .create_function(move |_, message: String| -> mlua::Result<()> {
                    logs.borrow_mut().push(message);
                    Ok(())
                })
                .unwrap();
            log.set(name, write).unwrap();
        }
        larp.set("Log", log).unwrap();

        let on_unload = lua
            .create_function(
                |lua, function: Option<mlua::Function>| -> mlua::Result<()> {
                    lua.globals().set("__unload", function)
                },
            )
            .unwrap();
        larp.set("OnUnload", on_unload).unwrap();

        let store = lua.create_table().unwrap();
        let read = {
            let storage = Rc::clone(&storage);
            lua.create_function(move |_, key: String| Ok(storage.borrow().get(&key).cloned()))
                .unwrap()
        };
        store.set("get", read).unwrap();
        let write = {
            let storage = Rc::clone(&storage);
            lua.create_function(
                move |_, (key, value): (String, String)| -> mlua::Result<bool> {
                    storage.borrow_mut().insert(key, value);
                    Ok(true)
                },
            )
            .unwrap()
        };
        store.set("set", write).unwrap();
        let remove = {
            let storage = Rc::clone(&storage);
            lua.create_function(move |_, key: String| -> mlua::Result<bool> {
                Ok(storage.borrow_mut().remove(&key).is_some())
            })
            .unwrap()
        };
        store.set("remove", remove).unwrap();
        larp.set("Storage", store).unwrap();

        lua.globals().set("Larp", larp).unwrap();
        Self { lua, logs }
    }

    fn load(&self) {
        let source = std::fs::read_to_string(package_dir().join("main.lua")).unwrap();
        self.lua
            .load(source.as_str())
            .set_name("bolt-on/main.lua")
            .exec()
            .unwrap();
    }

    fn eval(&self, code: &str) -> String {
        self.lua.load(code).eval::<String>().unwrap()
    }

    fn set_config(&self, source: &str) {
        let code = format!("Larp.Config = {source}");
        self.lua.load(code.as_str()).exec().unwrap();
    }

    fn fire_unload(&self) {
        self.lua
            .load("local callback = __unload; if callback then callback() end")
            .exec()
            .unwrap();
    }
}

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

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn load_in_real_runtime() -> String {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    copy_dir(&package_dir(), &layout.packages_dir().join("larp.bolt-on"));

    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("bolt-on must not disable the framework");
    };
    assert!(
        runtime.report().rejected.is_empty(),
        "bolt-on was rejected: {:?}",
        runtime.report().rejected
    );
    assert_eq!(runtime.report().loaded, ["larp.bolt-on"]);
    for tick in 0..3 {
        runtime.tick(tick * 1000);
    }
    runtime.shutdown();

    std::fs::read_to_string(layout.log_path()).unwrap()
}

/// The doc states the size of this suite and gives every test a table row. When
/// this test fails, fix `docs/ATTACHMENTS_MOD.md`.
#[test]
fn the_doc_lists_every_test_in_this_suite() {
    let read = |path: &str| {
        std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
            .unwrap_or_else(|error| panic!("read {path}: {error}"))
    };
    let source = read("tests/bolt_on.rs");
    let doc = read("../../docs/ATTACHMENTS_MOD.md");

    // Each `#[test]` line names the test on the line after it.
    let names: Vec<&str> = source
        .lines()
        .zip(source.lines().skip(1))
        .filter(|(line, _)| line.trim() == "#[test]")
        .map(|(_, signature)| {
            signature
                .trim_start()
                .trim_start_matches("fn ")
                .split('(')
                .next()
                .unwrap_or_default()
        })
        .collect();

    let line = doc
        .lines()
        .find(|line| line.contains("Bolt-On suite has"))
        .expect("the doc does not state the suite size");
    assert!(
        line.contains(&format!("has {} tests", names.len())),
        "doc says `{line}`, but this file has {} tests",
        names.len()
    );
    for name in &names {
        assert!(
            doc.lines()
                .any(|row| row.starts_with(&format!("| `{name}`"))),
            "the test table has no row for `{name}`"
        );
    }
}

/// The GUI keeps its own copy of the catalogue. This test fails when that copy
/// drifts from the mod: ids, names, prices, effects, conditional effects, tags,
/// cosmetic and default flags, and the fit rules.
#[test]
fn the_gui_catalogue_matches_the_mod() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/bolt-on-gui/catalogue.json"
    ))
    .expect("read tools/bolt-on-gui/catalogue.json");
    let json: serde_json::Value = serde_json::from_str(&text).expect("parse the GUI catalogue");
    let items = json["items"].as_array().expect("items array");
    let count: usize = harness
        .eval("return tostring(BoltOn.count())")
        .parse()
        .expect("item count");
    assert_eq!(
        items.len(),
        count,
        "the GUI lists {} items, the mod has {count}",
        items.len()
    );

    let families = ["pistol", "smg", "rifle", "sniper", "lmg", "shotgun"];
    for item in items {
        let id = item["id"].as_str().expect("id");
        let slot = item["slot"].as_str().expect("slot");
        let out = harness.eval(&format!(
            r#"
local item = assert(BoltOn.item("{id}"))
local fits = {{}}
for _, family in ipairs({{"pistol","smg","rifle","sniper","lmg","shotgun"}}) do
    fits[#fits + 1] = tostring(BoltOn.fits("{id}", family))
end
local effects = {{}}
for key, value in pairs(item.effect) do
    effects[#effects + 1] = key .. "=" .. string.format("%.6f", value)
end
table.sort(effects)
local conditional = {{}}
if item.conditional then
    for stance, effects_in_stance in pairs(item.conditional) do
        for key, value in pairs(effects_in_stance) do
            conditional[#conditional + 1] =
                stance .. "." .. key .. "=" .. string.format("%.6f", value)
        end
    end
end
table.sort(conditional)
return table.concat({{
    item.name,
    tostring(item.price),
    table.concat(fits, ","),
    table.concat(effects, ","),
    table.concat(conditional, ","),
    table.concat(item.tags, ","),
    tostring(item.cosmetic),
    tostring(item.default),
}}, "|")
"#
        ));
        let mut parts = out.split('|');
        let name = parts.next().unwrap();
        let price: i64 = parts.next().unwrap().parse().unwrap();
        let fits: Vec<bool> = parts
            .next()
            .unwrap()
            .split(',')
            .map(|value| value == "true")
            .collect();
        let effects = parts.next().unwrap();
        let conditional = parts.next().unwrap();
        let tags = parts.next().unwrap();
        let cosmetic = parts.next().unwrap() == "true";
        let default = parts.next().unwrap() == "true";

        assert_eq!(item["name"].as_str().unwrap(), name, "{id}: name");
        assert_eq!(item["price"].as_i64().unwrap(), price, "{id}: price");
        let json_fits: Vec<bool> = families
            .iter()
            .map(|family| {
                json["families"][slot]
                    .as_array()
                    .is_some_and(|list| list.iter().any(|value| value.as_str() == Some(*family)))
            })
            .collect();
        assert_eq!(json_fits, fits, "{id}: fit rules");
        assert_eq!(effect_text(&item["effect"]), effects, "{id}: effects");
        assert_eq!(
            conditional_text(item.get("conditional")),
            conditional,
            "{id}: conditional effects"
        );
        let json_tags: Vec<&str> = item["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(json_tags.join(","), tags, "{id}: tags");
        assert_eq!(
            item["cosmetic"].as_bool().unwrap(),
            cosmetic,
            "{id}: cosmetic"
        );
        assert_eq!(item["default"].as_bool().unwrap(), default, "{id}: default");
    }
}

fn effect_text(value: &serde_json::Value) -> String {
    let Some(map) = value.as_object() else {
        return String::new();
    };
    let mut parts: Vec<String> = map
        .iter()
        .map(|(key, value)| format!("{key}={:.6}", value.as_f64().unwrap()))
        .collect();
    parts.sort();
    parts.join(",")
}

fn conditional_text(value: Option<&serde_json::Value>) -> String {
    let Some(map) = value.and_then(|value| value.as_object()) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for (stance, inner) in map {
        for (key, value) in inner.as_object().unwrap() {
            parts.push(format!("{stance}.{key}={:.6}", value.as_f64().unwrap()));
        }
    }
    parts.sort();
    parts.join(",")
}

#[test]
fn catalogue_loads() {
    let log = load_in_real_runtime();
    assert!(
        log.contains("catalogue 47 items in 9 slots"),
        "the runtime log has no catalogue line:\n{log}"
    );

    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    assert_eq!(harness.eval("return tostring(BoltOn.count())"), "47");
    assert_eq!(harness.eval("return tostring(BoltOn.self_check())"), "nil");
    assert!(
        harness
            .logs
            .borrow()
            .iter()
            .any(|line| line.contains("catalogue 47 items in 9 slots"))
    );
}

#[test]
fn every_item_trades_off() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let bad = harness.eval(
        r#"
local low = { damage = true, rate = true, range = true, capacity = true, move = true }
local high = { recoil = true, spread = true, ads = true, reload = true, noise = true }
local bad = {}
for _, entry in ipairs(BoltOn.items()) do
    if not entry.default and not entry.cosmetic then
        local cost = false
        for field, delta in pairs(entry.effect) do
            if (low[field] and delta < 0) or (high[field] and delta > 0) then
                cost = true
            end
        end
        if not cost then bad[#bad + 1] = entry.id end
    end
end
return table.concat(bad, ",")
"#,
    );
    assert_eq!(bad, "", "items with no cost: {bad}");
}

#[test]
fn fit_rules() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
local function show(id, family)
    local ok, why = BoltOn.fits(id, family)
    return tostring(ok) .. ":" .. tostring(why)
end
return table.concat({
    show("barrel.long", "pistol"),
    show("barrel.long", "rifle"),
    show("stock.heavy", "pistol"),
    show("optic.scope8x", "rifle"),
    show("ammo.ap", "shotgun"),
}, "|")
"#,
    );
    assert_eq!(
        out,
        "false:barrel.long does not fit a pistol|true:nil|false:stock.heavy does not fit a pistol|true:nil|true:nil"
    );

    let refused = harness.eval(
        r#"
local stats, why = BoltOn.plan("pistol", { barrel = "barrel.long" })
return tostring(stats) .. "|" .. tostring(why)
"#,
    );
    assert_eq!(
        refused,
        "nil|INVALID_ARGUMENT: barrel.long does not fit a pistol"
    );
}

#[test]
fn conflict_rules() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
local _, short_bipod = BoltOn.plan("rifle",
    { barrel = "barrel.short", underbarrel = "underbarrel.bipod" })
local _, drum_fold = BoltOn.plan("rifle",
    { magazine = "magazine.drum", stock = "stock.folding" })
local allowed = BoltOn.plan("rifle",
    { barrel = "barrel.long", underbarrel = "underbarrel.bipod" })
return tostring(short_bipod) .. "|" .. tostring(drum_fold) .. "|" .. tostring(allowed ~= nil)
"#,
    );
    assert_eq!(
        out,
        "INVALID_ARGUMENT: barrel.short cannot go with underbarrel.bipod|INVALID_ARGUMENT: magazine.drum cannot go with stock.folding|true"
    );
}

#[test]
fn worked_example() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
local stats, why = BoltOn.plan("rifle", {
    muzzle = "muzzle.suppressor",
    barrel = "barrel.long",
    optic = "optic.reddot",
    underbarrel = "underbarrel.angled",
    magazine = "magazine.extended",
    stock = "stock.heavy",
    ammo = "ammo.subsonic",
}, 30)
if stats == nil then return "error: " .. tostring(why) end
return string.format("%d %d %d %d %d %d %d %d %d %s %d %d",
    stats.damage, stats.recoil, stats.spread, stats.range, stats.ads,
    stats.noise, stats.move, stats.rounds, stats.pen, tostring(stats.zoom),
    stats.price, stats.capacity)
"#,
    );
    assert_eq!(out, "93 60 92 91 117 28 79 45 1 1.2 4400 150");
}

#[test]
fn plan_rejects_unknown_item() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
local _, missing = BoltOn.plan("rifle", { muzzle = "muzzle.nope" })
local _, bad_slot = BoltOn.plan("rifle", { scope = "optic.reddot" })
local _, wrong_slot = BoltOn.plan("rifle", { muzzle = "optic.reddot" })
local _, bad_family = BoltOn.plan("tank", {})
return table.concat({ tostring(missing), tostring(bad_slot), tostring(wrong_slot), tostring(bad_family) }, "|")
"#,
    );
    assert_eq!(
        out,
        "NOT_FOUND: no item muzzle.nope|INVALID_ARGUMENT: unknown slot scope|INVALID_ARGUMENT: optic.reddot is not a muzzle|INVALID_ARGUMENT: unknown family tank"
    );
}

#[test]
fn save_and_load() {
    let storage = Rc::new(RefCell::new(HashMap::new()));
    {
        let harness = Harness::new(Rc::clone(&storage));
        harness.load();
        let saved = harness.eval(
            r#"
local ok, why = BoltOn.save("sneaky", "rifle",
    { muzzle = "muzzle.suppressor", optic = "optic.reddot" })
return tostring(ok) .. "|" .. tostring(why)
"#,
        );
        assert_eq!(saved, "true|nil");

        let refused = harness.eval(
            r#"
local ok, why = BoltOn.save("Bad Name", "rifle", {})
return tostring(ok) .. "|" .. tostring(why)
"#,
        );
        assert!(refused.starts_with("nil|INVALID_ARGUMENT:"), "{refused}");
    }

    assert!(storage.borrow().contains_key("loadout.sneaky"));

    // A second state is a restart: the storage map is the only thing kept.
    let harness = Harness::new(Rc::clone(&storage));
    harness.load();
    let out = harness.eval(
        r#"
local family, loadout = BoltOn.load("sneaky")
if family == nil then return "error: " .. tostring(loadout) end
local stats = assert(BoltOn.plan(family, loadout))
return family .. "|" .. tostring(loadout.muzzle) .. "|" .. tostring(loadout.optic)
    .. "|" .. tostring(stats.noise)
"#,
    );
    assert_eq!(out, "rifle|muzzle.suppressor|optic.reddot|45");
}

#[test]
fn sheet_lists_each_change() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    harness.eval(
        r#"
assert(BoltOn.save("quiet", "rifle",
    { muzzle = "muzzle.suppressor", optic = "optic.reddot" }))
return "saved"
"#,
    );

    let sheet = harness.eval(r#"return BoltOn.sheet("quiet") or "error""#);
    let expected = "Bolt-On loadout quiet (rifle)\n\
        damage 92  recoil 88  spread 96  range 88\n\
        aim 98  reload 100  noise 45  move 95\n\
        zoom 1.20  pen 1  capacity 100%\n\
        price 1700\n\
        muzzle.suppressor: damage -8, recoil -12, range -12, aim +6, noise -55, move -3, price 1200\n\
        optic.reddot: spread -4, aim -8, move -2, zoom +0.20, price 500\n\
        net vs stock: damage -8, recoil -12, spread -4, range -12, aim -2, noise -55, move -5, zoom +0.20";
    assert_eq!(sheet, expected);

    let with_rounds = harness.eval(r#"return BoltOn.sheet("quiet", 30)"#);
    assert!(with_rounds.contains("rounds 30"), "{with_rounds}");
}

#[test]
fn revert_restores_the_original() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
local base = {
    damage = 100, recoil = 100, spread = 100, range = 100, ads = 100,
    reload = 100, noise = 100, move = 100, capacity = 100, zoom = 1.0, pen = 1,
    model = "stock",
}
local function copy(source)
    local out = {}
    for key, value in pairs(source) do out[key] = value end
    return out
end
gun = copy(base)
local target = {
    read = function(_) return copy(gun) end,
    write = function(_, stats)
        gun.damage = stats.damage
        gun.recoil = stats.recoil
        gun.noise = stats.noise
        gun.ads = stats.ads
        return true
    end,
    restore = function(_, original)
        for key, value in pairs(original) do gun[key] = value end
        return true
    end,
}
assert(BoltOn.set_target(target))
assert(BoltOn.save("quiet", "rifle", { muzzle = "muzzle.suppressor" }))
local ok, why = BoltOn.apply("quiet", "gun-1")
if not ok then return "apply failed: " .. tostring(why) end
local after = gun.noise .. "|" .. gun.damage .. "|" .. BoltOn.applied()
assert(BoltOn.revert("gun-1"))
return after .. "|" .. gun.noise .. "|" .. gun.damage .. "|" .. gun.model
    .. "|" .. BoltOn.applied()
"#,
    );
    assert_eq!(out, "45|92|1|100|100|stock|0");

    let missing = harness.eval(r#"local _, why = BoltOn.revert("nope"); return tostring(why)"#);
    assert_eq!(missing, "NOT_FOUND: no attachments on nope");
}

#[test]
fn unload_reverts_every_gun() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let applied = harness.eval(
        r#"
local function copy(source)
    local out = {}
    for key, value in pairs(source) do out[key] = value end
    return out
end
local base = { noise = 100, damage = 100 }
guns = { a = copy(base), b = copy(base) }
local target = {
    read = function(id) return copy(guns[id]) end,
    write = function(id, stats) guns[id].noise = stats.noise return true end,
    restore = function(id, original) guns[id] = copy(original) return true end,
}
assert(BoltOn.set_target(target))
assert(BoltOn.save("quiet", "rifle", { muzzle = "muzzle.suppressor" }))
assert(BoltOn.apply("quiet", "a"))
assert(BoltOn.apply("quiet", "b"))
return guns.a.noise .. "|" .. guns.b.noise .. "|" .. BoltOn.applied()
"#,
    );
    assert_eq!(applied, "45|45|2");

    harness.fire_unload();
    let after =
        harness.eval(r#"return guns.a.noise .. "|" .. guns.b.noise .. "|" .. BoltOn.applied()"#);
    assert_eq!(after, "100|100|0");
}

#[test]
fn apply_writes_no_storage() {
    let storage = Rc::new(RefCell::new(HashMap::new()));
    let harness = Harness::new(Rc::clone(&storage));
    harness.load();
    harness.eval(
        r#"
local gun = { noise = 100, damage = 100 }
local target = {
    read = function(_) return { noise = gun.noise, damage = gun.damage } end,
    write = function(_, stats) gun.noise = stats.noise return true end,
    restore = function(_, original) gun.noise = original.noise return true end,
}
assert(BoltOn.set_target(target))
assert(BoltOn.save("quiet", "rifle", { muzzle = "muzzle.suppressor" }))
assert(BoltOn.apply("quiet", "gun-1"))
return "ok"
"#,
    );
    let keys: Vec<String> = storage.borrow().keys().cloned().collect();
    assert_eq!(
        keys,
        ["loadout.quiet"],
        "apply wrote extra storage: {keys:?}"
    );
}

#[test]
fn config_loadout_is_planned() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.set_config(
        "{ family = \"rifle\", rounds = 30, items = { muzzle = \"muzzle.suppressor\", optic = \"optic.reddot\" } }",
    );
    harness.load();
    let logs = harness.logs.borrow();
    let line = logs
        .iter()
        .find(|line| line.contains("config loadout rifle:"))
        .expect("no planned loadout line");
    assert!(line.contains("damage 92"), "{line}");
    assert!(line.contains("noise 45"), "{line}");
    assert!(line.contains("rounds 30"), "{line}");
}

#[test]
fn config_loadout_shows_each_change() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.set_config(
        "{ family = \"rifle\", items = { muzzle = \"muzzle.suppressor\", optic = \"optic.reddot\" } }",
    );
    harness.load();
    let logs = harness.logs.borrow();
    let changes: Vec<&String> = logs
        .iter()
        .filter(|line| line.contains("change ") || line.contains("net vs stock: "))
        .collect();
    assert_eq!(changes.len(), 3, "{logs:?}");
    assert!(
        changes[0]
            .contains("change muzzle.suppressor: damage -8, recoil -12, range -12, aim +6, noise -55, move -3, price 1200"),
        "{}",
        changes[0]
    );
    assert!(
        changes[1]
            .contains("change optic.reddot: spread -4, aim -8, move -2, zoom +0.20, price 500"),
        "{}",
        changes[1]
    );
    assert!(
        changes[2].contains(
            "net vs stock: damage -8, recoil -12, spread -4, range -12, aim -2, noise -55, move -5, zoom +0.20"
        ),
        "{}",
        changes[2]
    );
}

#[test]
fn config_loadout_reports_a_bad_item() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.set_config("{ family = \"rifle\", items = { muzzle = \"muzzle.nope\" } }");
    harness.load();
    let logs = harness.logs.borrow();
    assert!(
        logs.iter()
            .any(|line| line.contains("config loadout: NOT_FOUND: no item muzzle.nope")),
        "{logs:?}"
    );
}

#[test]
fn the_shipped_config_prints_a_plan() {
    let log = load_in_real_runtime();
    assert!(log.contains("config loadout rifle:"), "{log}");
    for part in [
        "change muzzle.suppressor: damage -8, recoil -12, range -12, aim +6, noise -55, move -3, price 1200",
        "change barrel.long: damage +6, range +18, aim +10, noise +8, move -4, price 900",
        "change optic.reddot: spread -4, aim -8, move -2, zoom +0.20, price 500",
        "change underbarrel.angled: recoil -8, spread -4, aim -5, move -2, price 400",
        "change magazine.extended: reload +12, capacity +50, move -2, price 500",
        "change stock.heavy: recoil -20, aim +14, move -8, price 600",
        "change ammo.subsonic: damage -5, range -15, noise -25, price 300",
        "net vs stock: damage -7, recoil -40, spread -8, range -9, aim +17, reload +12, noise -72, capacity +50, move -21, zoom +0.20",
        "damage 93",
        "recoil 60",
        "spread 92",
        "range 91",
        "aim 117",
        "noise 28",
        "move 79",
        "capacity 150",
        "rounds 45",
        "price 4400",
    ] {
        assert!(log.contains(part), "{part} is missing from the log:\n{log}");
    }
}

#[test]
fn a_failed_restore_stays_for_a_retry() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let out = harness.eval(
        r#"
tries = 0
gun = { noise = 100 }
local target = {
    read = function(_) return { noise = gun.noise } end,
    write = function(_, stats) gun.noise = stats.noise return true end,
    restore = function(_, original)
        tries = tries + 1
        if tries == 1 then return nil, "busy" end
        gun.noise = original.noise
        return true
    end,
}
assert(BoltOn.set_target(target))
assert(BoltOn.save("quiet", "rifle", { muzzle = "muzzle.suppressor" }))
assert(BoltOn.apply("quiet", "gun-1"))
local first, first_failed = BoltOn.revert_all()
local left = BoltOn.applied()
local second = BoltOn.revert_all()
return first .. "|" .. first_failed .. "|" .. left .. "|" .. second .. "|" .. gun.noise
"#,
    );
    assert_eq!(out, "0|1|1|1|100");
}

#[test]
fn hot_reload_puts_the_guns_back() {
    let harness = Harness::new(Rc::new(RefCell::new(HashMap::new())));
    harness.load();
    let applied = harness.eval(
        r#"
gun = { noise = 100, damage = 100 }
local target = {
    read = function(_) return { noise = gun.noise, damage = gun.damage } end,
    write = function(_, stats) gun.noise = stats.noise return true end,
    restore = function(_, original) gun.noise = original.noise return true end,
}
assert(BoltOn.set_target(target))
assert(BoltOn.save("quiet", "rifle", { muzzle = "muzzle.suppressor" }))
assert(BoltOn.apply("quiet", "gun-1"))
return gun.noise .. "|" .. BoltOn.applied()
"#,
    );
    assert_eq!(applied, "45|1");

    harness.fire_unload();
    let after = harness.eval(r#"return gun.noise .. "|" .. BoltOn.applied()"#);
    assert_eq!(after, "100|0");
}

#[test]
fn applier_is_unsupported() {
    let storage = Rc::new(RefCell::new(HashMap::new()));
    let harness = Harness::new(Rc::clone(&storage));
    harness.load();
    let before = storage.borrow().clone();
    let out = harness.eval(
        r#"
local ok, why = BoltOn.apply("sneaky")
return tostring(ok) .. "|" .. tostring(why)
"#,
    );
    assert_eq!(out, "nil|UNSUPPORTED: no verified weapon interface");
    assert_eq!(*storage.borrow(), before);
}
