"""Apply the several-mods piece to the small hunks of three big files."""
import pathlib

PAIRS = {
    'crates/larphook-lua/src/lib.rs': [
        ('pub mod api;\npub mod api_page;\npub mod site;', "pub mod api;\npub mod api_page;\npub mod site;\n\nthread_local! {\n    /// The mod whose Lua code is running on this thread. A host that records\n    /// calls reads it, so each line can name the mod that made the call.\n    static CURRENT_MOD: RefCell<Option<String>> = const { RefCell::new(None) };\n}\n\n/// The mod whose Lua code is running on this thread, or `None` outside a mod.\n///\n/// A host is shared by every mod, so this is how it tells them apart. It is set\n/// while one mod's code runs, and put back before the next mod gets a turn.\npub fn current_mod_id() -> Option<String> {\n    CURRENT_MOD.with(|slot| slot.borrow().clone())\n}\n\n/// Run `body` with `id` as the current mod, then put back the mod that was\n/// current before. A nested call puts back the outer mod.\nfn with_mod<R>(id: &str, body: impl FnOnce() -> R) -> R {\n    let previous = CURRENT_MOD.with(|slot| slot.replace(Some(id.to_owned())));\n    let result = body();\n    CURRENT_MOD.with(|slot| *slot.borrow_mut() = previous);\n    result\n}"),
        ('        let result = self.lua.load(&source).set_name(name).exec();', '        let result = with_mod(&self.id, || self.lua.load(&source).set_name(name).exec());'),
        ('        if let Err(error) = callback.call::<()>(()) {\n            self.record_error(&error);\n        }\n        true\n    }\n\n    /// Run callbacks for prompts the host reports as activated. Returns the\n    /// number of callbacks run.', '        if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {\n            self.record_error(&error);\n        }\n        true\n    }\n\n    /// Run callbacks for prompts the host reports as activated. Returns the\n    /// number of callbacks run.'),
        ('        let activated = self.ui.take_activated();', '        let activated = with_mod(&self.id, || self.ui.take_activated());'),
        ('            let Some(callback) = callback else { continue };\n            self.reset_fuel();\n            if let Err(error) = callback.call::<()>(()) {', '            let Some(callback) = callback else { continue };\n            self.reset_fuel();\n            if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {'),
        ('            if let Err(error) = function.call::<()>(payload) {', '            if let Err(error) = with_mod(&self.id, || function.call::<()>(payload)) {'),
        ('    pub fn unload(&mut self, bus: &EventBus) {\n        self.run_unload_callback();\n        if let Some(key) = self.on_frame.borrow_mut().take() {\n            let _ = self.lua.remove_registry_value(key);\n        }\n        if let Some(key) = self.on_frame.borrow_mut().take() {\n            let _ = self.lua.remove_registry_value(key);\n        }\n        self.flush_timers();', '    pub fn unload(&mut self, bus: &EventBus) {\n        let id = self.id.clone();\n        with_mod(&id, || self.unload_effects(bus));\n    }\n\n    /// Remove every timer, subscription, prompt and sound of this mod, after\n    /// its `Larp.OnUnload` callback.\n    fn unload_effects(&mut self, bus: &EventBus) {\n        self.run_unload_callback();\n        if let Some(key) = self.on_frame.borrow_mut().take() {\n            let _ = self.lua.remove_registry_value(key);\n        }\n        self.flush_timers();'),
        ('            if let Err(error) = function.call::<()>(()) {', '            if let Err(error) = with_mod(&self.id, || function.call::<()>(())) {'),
        ('    match function.call::<()>(()) {', '    match with_mod(mod_id, || function.call::<()>(())) {'),
    ],
    'crates/larphook-runtime/src/lib.rs': [
        ('    /// Hot reload only: act on what the file watcher saw.\n    fn poll_changes(&mut self) {', '    /// Unload one mod and keep every other mod running. The reason goes in the\n    /// log with the mod id. Returns false when that mod is not loaded.\n    pub fn unload(&mut self, id: &str, reason: &str) -> bool {\n        if !self.report.loaded.iter().any(|loaded| loaded == id) {\n            return false;\n        }\n        self.unload_mod(id, reason);\n        true\n    }\n\n    /// Hot reload only: act on what the file watcher saw.\n    fn poll_changes(&mut self) {'),
        ('pub enum Startup {', '/// The mod whose Lua code is running on this thread, or `None` outside a mod.\n///\n/// A host is shared by every loaded mod, so this is how a host tells them\n/// apart. The command-line mock uses it to name the mod on each log line.\npub fn current_mod_id() -> Option<String> {\n    larphook_lua::current_mod_id()\n}\n\npub enum Startup {'),
    ],
    'crates/larphook-cli/src/main.rs': [
        ('    /// Run one mod folder against a stand-in game and print what it did.\n    Mock {\n        /// The mod folder, which holds `mod.toml`.\n        folder: PathBuf,', '    /// Run one or more mod folders against a stand-in game and print what they did.\n    Mock {\n        /// The mod folders, each of which holds `mod.toml`. Give several to run\n        /// them together in one session.\n        #[arg(required = true, value_name = "FOLDER")]\n        folders: Vec<PathBuf>,'),
        ('        Command::Mock {\n            folder,\n            frames,', '        Command::Mock {\n            folders,\n            frames,'),
        ('            return mock::run(mock::MockOptions {\n                folder,\n                frames,', '            return mock::run(mock::MockOptions {\n                folders,\n                frames,'),
    ],
}

changed = 0
for path, items in PAIRS.items():
    file = pathlib.Path(path)
    text = file.read_text()
    for old, new in items:
        if new in text:
            continue
        if old not in text:
            raise SystemExit(f"{path}: a piece of the edit does not match")
        if text.count(old) != 1:
            raise SystemExit(f"{path}: a piece of the edit is not unique")
        text = text.replace(old, new)
        changed += 1
    file.write_text(text)
print(f"applied {changed} change(s)")
