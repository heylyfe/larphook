"""Apply the several-mods piece by line anchors, not exact blocks."""
import pathlib
import sys


def read(path):
    return pathlib.Path(path).read_text().split("\n")


def write(path, lines):
    pathlib.Path(path).write_text("\n".join(lines))


def only(lines, text, what):
    hits = [i for i, line in enumerate(lines) if line == text]
    if len(hits) != 1:
        sys.exit(f"{what}: {len(hits)} line(s) equal {text!r}")
    return hits[0]


def replace(lines, at, count, new, what):
    lines[at:at + count] = new.split("\n")


def previous(lines, at, text, window, what):
    for i in range(at - 1, max(at - 1 - window, -1), -1):
        if lines[i] == text:
            return i
    sys.exit(f"{what}: no {text!r} in the {window} lines before line {at + 1}")


def load(path):
    lines = read(path)
    if "current_mod_id" in "\n".join(lines) or "folders: Vec<PathBuf>" in "\n".join(lines):
        print(f"{path}: already applied")
        return None
    return lines


LUA = "crates/larphook-lua/src/lib.rs"
lines = load(LUA)
if lines is not None:
    at = only(lines, "pub mod site;", LUA)
    replace(lines, at, 1, """pub mod site;

thread_local! {
    /// The mod whose Lua code is running on this thread. A host that records
    /// calls reads it, so each line can name the mod that made the call.
    static CURRENT_MOD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The mod whose Lua code is running on this thread, or `None` outside a mod.
///
/// A host is shared by every mod, so this is how it tells them apart. It is set
/// while one mod's code runs, and put back before the next mod gets a turn.
pub fn current_mod_id() -> Option<String> {
    CURRENT_MOD.with(|slot| slot.borrow().clone())
}

/// Run `body` with `id` as the current mod, then put back the mod that was
/// current before. A nested call puts back the outer mod.
fn with_mod<R>(id: &str, body: impl FnOnce() -> R) -> R {
    let previous = CURRENT_MOD.with(|slot| slot.replace(Some(id.to_owned())));
    let result = body();
    CURRENT_MOD.with(|slot| *slot.borrow_mut() = previous);
    result
}""", LUA)

    at = only(lines, "        let result = self.lua.load(&source).set_name(name).exec();", LUA)
    replace(lines, at, 1,
            "        let result = with_mod(&self.id, || self.lua.load(&source).set_name(name).exec());",
            LUA)

    at = only(lines, "    pub fn pump_prompts(&mut self) -> usize {", LUA)
    call = previous(lines, at, "        if let Err(error) = callback.call::<()>(()) {", 25, LUA)
    replace(lines, call, 1,
            "        if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {", LUA)

    at = only(lines, "            let Some(callback) = callback else { continue };", LUA)
    if lines[at + 2] != "            if let Err(error) = callback.call::<()>(()) {":
        sys.exit(f"{LUA}: the prompt callback call moved")
    replace(lines, at + 2, 1,
            "            if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {", LUA)

    at = only(lines, "        let activated = self.ui.take_activated();", LUA)
    replace(lines, at, 1,
            "        let activated = with_mod(&self.id, || self.ui.take_activated());", LUA)

    at = only(lines,
              "            if let Err(error) = function.call::<()>(payload) {",
              LUA)
    replace(lines, at, 1,
            "            if let Err(error) = with_mod(&self.id, || function.call::<()>(payload)) {",
            LUA)

    at = only(lines, "        self.run_unload_callback();", LUA)
    replace(lines, at, 1, """        let id = self.id.clone();
        with_mod(&id, || self.unload_effects(bus));
    }

    /// Remove every timer, subscription, prompt and sound of this mod, after
    /// its `Larp.OnUnload` callback.
    fn unload_effects(&mut self, bus: &EventBus) {
        self.run_unload_callback();""", LUA)

    at = only(lines,
              "        if let Ok(function) = self.lua.registry_value::<Function>(&key) {",
              LUA)
    replace(lines, at + 2, 1,
            "            if let Err(error) = with_mod(&self.id, || function.call::<()>(())) {", LUA)

    at = only(lines, "fn invoke(", LUA)
    call = None
    for i in range(at, at + 25):
        if lines[i].strip() == "match function.call::<()>(()) {":
            call = i
            break
    if call is None:
        sys.exit(f"{LUA}: the timer call in invoke() moved")
    replace(lines, call, 1, "    match with_mod(mod_id, || function.call::<()>(())) {", LUA)
    # The old block took the frame hook twice; keep the first take only.
    at = only(lines, "    fn unload_effects(&mut self, bus: &EventBus) {", LUA)
    takes = [
        i
        for i in range(at, at + 12)
        if lines[i] == "        if let Some(key) = self.on_frame.borrow_mut().take() {"
    ]
    if len(takes) == 2:
        first, second = takes
        if lines[second + 2] == "        }":
            del lines[second:second + 3]
    elif len(takes) != 1:
        sys.exit(f"{LUA}: expected one or two frame hook takes, found {len(takes)}")

    write(LUA, lines)
    print(f"{LUA}: applied 11 change(s)")

RT = "crates/larphook-runtime/src/lib.rs"
lines = load(RT)
if lines is not None:
    at = only(lines, "    /// Hot reload only: act on what the file watcher saw.", RT)
    replace(lines, at, 1, """    /// Unload one mod and keep every other mod running. The reason goes in the
    /// log with the mod id. Returns false when that mod is not loaded.
    pub fn unload(&mut self, id: &str, reason: &str) -> bool {
        if !self.report.loaded.iter().any(|loaded| loaded == id) {
            return false;
        }
        self.unload_mod(id, reason);
        true
    }

    /// Hot reload only: act on what the file watcher saw.""", RT)

    at = only(lines, "pub enum Startup {", RT)
    replace(lines, at, 1, """/// The mod whose Lua code is running on this thread, or `None` outside a mod.
///
/// A host is shared by every loaded mod, so this is how a host tells them
/// apart. The command-line mock uses it to name the mod on each log line.
pub fn current_mod_id() -> Option<String> {
    larphook_lua::current_mod_id()
}

pub enum Startup {""", RT)
    write(RT, lines)
    print(f"{RT}: applied 2 change(s)")

MAIN = "crates/larphook-cli/src/main.rs"
lines = read(MAIN)
at = only(lines, "    /// Run one mod folder against a stand-in game and print what it did.", MAIN)
replace(lines, at, 4, """    /// Run one or more mod folders against a stand-in game and print what they did.
    Mock {
        /// The mod folders, each of which holds `mod.toml`. Give several to run
        /// them together in one session.
        #[arg(required = true, value_name = "FOLDER")]
        folders: Vec<PathBuf>,""", MAIN)
at = only(lines, "        Command::Mock {", MAIN)
if lines[at + 1].strip() != "folder,":
    sys.exit(f"{MAIN}: Command::Mock does not bind `folder` next")
replace(lines, at + 1, 1, "            folders,", MAIN)
at = only(lines, "            return mock::run(mock::MockOptions {", MAIN)
if lines[at + 1].strip() != "folder,":
    sys.exit(f"{MAIN}: MockOptions does not take `folder` next")
replace(lines, at + 1, 1, "                folders,", MAIN)
write(MAIN, lines)
print(f"{MAIN}: applied 3 change(s)")
