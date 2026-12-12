"""Apply the edits for the mock piece, then check every one landed."""

from pathlib import Path

EDITS = []


def edit(path, old, new):
    EDITS.append((path, old, new))


edit(
    "crates/larphook-host/src/lib.rs",
    r'''pub mod audio;
pub mod native;
pub mod ui;
pub use audio::{AudioCall, AudioHandle, AudioHost, AudioRequest, NullAudio};
pub use native::{GuardedPlugin, NativePlugin, NativePluginLoader, UnsupportedLoader};
pub use ui::{NullUi, PromptHandle, PromptSpec, RegisteredPrompt, UiHost};''',
    r'''pub mod audio;
pub mod draw;
pub mod native;
pub mod ui;
pub mod world;
pub use audio::{AudioCall, AudioHandle, AudioHost, AudioRequest, NullAudio};
pub use draw::{DrawCall, DrawHost, NullDraw};
pub use native::{GuardedPlugin, NativePlugin, NativePluginLoader, UnsupportedLoader};
pub use ui::{NullUi, PromptHandle, PromptSpec, RegisteredPrompt, UiHost};
pub use world::{NullWorld, PlayerView, WorldHost};''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''use larphook_host::audio::{AudioHandle, AudioHost, AudioRequest};
use larphook_host::ui::{PromptHandle, PromptSpec, UiHost};''',
    r'''use larphook_host::audio::{AudioHandle, AudioHost, AudioRequest};
use larphook_host::draw::DrawHost;
use larphook_host::ui::{PromptHandle, PromptSpec, UiHost};
use larphook_host::world::{WorldHost, check_value_name};''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    audio_handles: Rc<RefCell<BTreeMap<u64, AudioHandle>>>,
    prompts: Rc<RefCell<BTreeMap<u64, PromptEntry>>>,
}''',
    r'''    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    draw: Arc<dyn DrawHost>,
    world: Arc<dyn WorldHost>,
    audio_handles: Rc<RefCell<BTreeMap<u64, AudioHandle>>>,
    prompts: Rc<RefCell<BTreeMap<u64, PromptEntry>>>,
}''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''        audio: Arc<dyn AudioHost>,
        ui: Arc<dyn UiHost>,
        config: serde_json::Value,
    ) -> LarpResult<Self> {''',
    r'''        audio: Arc<dyn AudioHost>,
        ui: Arc<dyn UiHost>,
        draw: Arc<dyn DrawHost>,
        world: Arc<dyn WorldHost>,
        config: serde_json::Value,
    ) -> LarpResult<Self> {''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''            audio,
            ui,
            audio_handles: Rc::new(RefCell::new(BTreeMap::new())),''',
    r'''            audio,
            ui,
            draw,
            world,
            audio_handles: Rc::new(RefCell::new(BTreeMap::new())),''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    scripts: Vec<ModScript>,
}''',
    r'''    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    draw: Arc<dyn DrawHost>,
    world: Arc<dyn WorldHost>,
    /// Timer callbacks that have run, over every script.
    fired: u64,
    scripts: Vec<ModScript>,
}''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''            audio: Arc::new(larphook_host::audio::NullAudio::new()),
            ui: Arc::new(larphook_host::ui::NullUi::new()),
            scripts: Vec::new(),''',
    r'''            audio: Arc::new(larphook_host::audio::NullAudio::new()),
            ui: Arc::new(larphook_host::ui::NullUi::new()),
            draw: Arc::new(larphook_host::draw::NullDraw::new()),
            world: Arc::new(larphook_host::world::NullWorld::new()),
            fired: 0,
            scripts: Vec::new(),''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''    /// Replace the prompt backend. The default draws nothing and records
    /// prompts.
    pub fn with_ui(mut self, ui: Arc<dyn UiHost>) -> Self {
        self.ui = ui;
        self
    }''',
    r'''    /// Replace the prompt backend. The default draws nothing and records
    /// prompts.
    pub fn with_ui(mut self, ui: Arc<dyn UiHost>) -> Self {
        self.ui = ui;
        self
    }

    /// Replace the drawing backend. The default refuses every call, because no
    /// render hook exists.
    pub fn with_draw(mut self, draw: Arc<dyn DrawHost>) -> Self {
        self.draw = draw;
        self
    }

    /// Replace the world-read backend. The default refuses every read, because
    /// no game read hook exists.
    pub fn with_world(mut self, world: Arc<dyn WorldHost>) -> Self {
        self.world = world;
        self
    }''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''            Arc::clone(&self.audio),
            Arc::clone(&self.ui),
            config,
        )?;''',
    r'''            Arc::clone(&self.audio),
            Arc::clone(&self.ui),
            Arc::clone(&self.draw),
            Arc::clone(&self.world),
            config,
        )?;''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''        let _ = self.scheduler.borrow_mut().tick(now_ms, budget);
        for script in &mut self.scripts {
            script.flush_timers();
        }
    }

    pub fn total_timers(&self) -> usize {
        self.scheduler.borrow().len()
    }''',
    r'''        let report = self.scheduler.borrow_mut().tick(now_ms, budget);
        self.fired += report.ran as u64;
        for script in &mut self.scripts {
            script.flush_timers();
        }
    }

    pub fn total_timers(&self) -> usize {
        self.scheduler.borrow().len()
    }

    /// Timer callbacks that have run, over every script, since the host
    /// started. The command-line mock puts this number in its summary.
    pub fn fired_timers(&self) -> u64 {
        self.fired
    }''',
)

edit(
    "crates/larphook-lua/src/lib.rs",
    r'''        root.set("UI", ui).map_err(internal)?;

        // ---- Larp.Config (read-only snapshot)''',
    r'''        root.set("UI", ui).map_err(internal)?;

        // ---- Larp.Draw (host-backed; the null backend refuses with UNSUPPORTED)
        let draw = lua.create_table().map_err(internal)?;
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "text",
                lua.create_function(move |lua, (text, x, y, size): (String, f64, f64, f64)| {
                    match backend.text(text, x as f32, y as f32, size as f32) {
                        Ok(()) => Ok(single_value(Value::Boolean(true))),
                        Err(error) => {
                            refused(lua, format!("{}: {}", error.code, error.message))
                        }
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "rect",
                lua.create_function(move |lua, (x, y, width, height): (f64, f64, f64, f64)| {
                    match backend.rect(x as f32, y as f32, width as f32, height as f32) {
                        Ok(()) => Ok(single_value(Value::Boolean(true))),
                        Err(error) => {
                            refused(lua, format!("{}: {}", error.code, error.message))
                        }
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "clear",
                lua.create_function(move |lua, ()| match backend.clear() {
                    Ok(()) => Ok(single_value(Value::Boolean(true))),
                    Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("Draw", draw).map_err(internal)?;

        // ---- Larp.World (host-backed reads; `nil, reason` without a game)
        let world = lua.create_table().map_err(internal)?;
        {
            let backend = Arc::clone(&self.world);
            world.set(
                "player",
                lua.create_function(move |lua, ()| match backend.player() {
                    Ok(view) => {
                        let table = lua.create_table()?;
                        table.set("x", view.position[0])?;
                        table.set("y", view.position[1])?;
                        table.set("z", view.position[2])?;
                        table.set("heading", view.heading)?;
                        Ok(single_value(Value::Table(table)))
                    }
                    Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.world);
            world.set(
                "get",
                lua.create_function(move |lua, name: String| {
                    if let Err(error) = check_value_name(&name) {
                        return Err(raise(lua, error));
                    }
                    match backend.value(&name) {
                        Ok(value) => {
                            Ok(single_value(Value::String(lua.create_string(&value)?)))
                        }
                        Err(error) => {
                            refused(lua, format!("{}: {}", error.code, error.message))
                        }
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("World", world).map_err(internal)?;

        // ---- Larp.Config (read-only snapshot)''',
)

edit(
    "crates/larphook-lua/src/api.rs",
    r'''// ---- Larp.Config and Larp.Diagnostics --------------------------------------''',
    r'''// ---- Larp.Draw --------------------------------------------------------------

const DRAW: &[Entry] = &[
    Entry {
        table: "Larp.Draw",
        name: "",
        kind: Kind::Data,
        summary: "Draw text or a rectangle. No render hook exists yet, so the loader refuses every call with UNSUPPORTED; a stand-in host can record it.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "local ok, why = Larp.Draw.text(\"Hello\", 20, 40, 16)\nif not ok then\n    Larp.Log.info(why)\nend",
    },
    Entry {
        table: "Larp.Draw",
        name: "text",
        kind: Kind::Function,
        summary: "Ask the host to draw one line of text at a screen position.",
        params: &[
            Param {
                name: "text",
                ty: "string",
                optional: false,
                description: "1 to 256 bytes. Empty text is refused.",
            },
            Param {
                name: "x",
                ty: "integer",
                optional: false,
                description: "Screen x, in points from the left edge.",
            },
            Param {
                name: "y",
                ty: "integer",
                optional: false,
                description: "Screen y, in points from the top edge.",
            },
            Param {
                name: "size",
                ty: "number",
                optional: false,
                description: "Font size in points, 1 to 200.",
            },
        ],
        returns: "true, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: the text is empty, or a number is out of range or not finite",
            "LIMIT_EXCEEDED: the text is longer than 256 bytes",
            "UNSUPPORTED: this build has no render hook",
        ],
        permission: None,
        capability: None,
        example: "Larp.Draw.text(\"Ticks: 3\", 20, 40, 16)",
    },
    Entry {
        table: "Larp.Draw",
        name: "rect",
        kind: Kind::Function,
        summary: "Ask the host to draw one filled rectangle at a screen position.",
        params: &[
            Param {
                name: "x",
                ty: "integer",
                optional: false,
                description: "Screen x, in points from the left edge.",
            },
            Param {
                name: "y",
                ty: "integer",
                optional: false,
                description: "Screen y, in points from the top edge.",
            },
            Param {
                name: "width",
                ty: "number",
                optional: false,
                description: "Width in points, 0 to 10000.",
            },
            Param {
                name: "height",
                ty: "number",
                optional: false,
                description: "Height in points, 0 to 10000.",
            },
        ],
        returns: "true, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: a number is negative, too large or not finite",
            "UNSUPPORTED: this build has no render hook",
        ],
        permission: None,
        capability: None,
        example: "Larp.Draw.rect(20, 60, 120, 8)",
    },
    Entry {
        table: "Larp.Draw",
        name: "clear",
        kind: Kind::Function,
        summary: "Ask the host to remove everything this mod drew.",
        params: &[],
        returns: "true, or nil and a reason string",
        errors: &["UNSUPPORTED: this build has no render hook"],
        permission: None,
        capability: None,
        example: "Larp.Draw.clear()",
    },
];

// ---- Larp.World -------------------------------------------------------------

const WORLD: &[Entry] = &[
    Entry {
        table: "Larp.World",
        name: "",
        kind: Kind::Data,
        summary: "Read the player and named world values. No game read hook exists yet, so the loader refuses every read with UNSUPPORTED.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "local player = Larp.World.player()\nif player then\n    Larp.Log.info(\"x \" .. player.x)\nend",
    },
    Entry {
        table: "Larp.World",
        name: "player",
        kind: Kind::Function,
        summary: "Read where the player is and which way they face.",
        params: &[],
        returns: "table with x, y, z and heading, or nil and a reason string",
        errors: &["UNSUPPORTED: this build has no game read hook"],
        permission: None,
        capability: None,
        example: "local player, why = Larp.World.player()\nif player then\n    Larp.Log.info(player.x .. \", \" .. player.y)\nelse\n    Larp.Log.info(why)\nend",
    },
    Entry {
        table: "Larp.World",
        name: "get",
        kind: Kind::Function,
        summary: "Read one named world value that the host provides.",
        params: &[Param {
            name: "name",
            ty: "string",
            optional: false,
            description: "1 to 64 bytes, letters, digits, dots, dashes and underscores.",
        }],
        returns: "string, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: the name is empty or holds another character",
            "UNSUPPORTED: this build has no game read hook, or the host has no such value",
        ],
        permission: None,
        capability: None,
        example: "local weather, why = Larp.World.get(\"weather\")\nif weather then\n    Larp.Log.info(\"weather is \" .. weather)\nend",
    },
];

// ---- Larp.Config and Larp.Diagnostics --------------------------------------''',
)

edit(
    "crates/larphook-lua/src/api.rs",
    r'''    UI[0],
    UI[1],
    UI[2],
    UI[3],
    CONFIG[0],''',
    r'''    UI[0],
    UI[1],
    UI[2],
    UI[3],
    DRAW[0],
    DRAW[1],
    DRAW[2],
    DRAW[3],
    WORLD[0],
    WORLD[1],
    WORLD[2],
    CONFIG[0],''',
)

edit(
    "crates/larphook-runtime/src/lib.rs",
    r'''#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Ignore config.framework.enabled and load nothing but diagnostics.
    pub safe_mode: bool,
}''',
    r'''#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Ignore config.framework.enabled and load nothing but diagnostics.
    pub safe_mode: bool,
}

/// Backends a caller may inject into the script host. A `None` field keeps the
/// loader default, which records or refuses and never touches a game. The
/// command-line mock uses this to see every call a mod makes.
#[derive(Clone, Default)]
pub struct ScriptBackends {
    pub audio: Option<Arc<dyn larphook_host::AudioHost>>,
    pub ui: Option<Arc<dyn larphook_host::UiHost>>,
    pub draw: Option<Arc<dyn larphook_host::DrawHost>>,
    pub world: Option<Arc<dyn larphook_host::WorldHost>>,
}''',
)

edit(
    "crates/larphook-runtime/src/lib.rs",
    r'''    pub fn start_with_loader(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
    ) -> LarpResult<Startup> {
        layout.ensure_dirs()?;''',
    r'''    pub fn start_with_loader(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
    ) -> LarpResult<Startup> {
        Self::start_with_backends(layout, host, options, loader, ScriptBackends::default())
    }

    /// Start with injected script backends. Without them the loader defaults
    /// are used: audio and prompts are recorded by null backends, and drawing
    /// and world reads are refused.
    pub fn start_with_backends(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
        backends: ScriptBackends,
    ) -> LarpResult<Startup> {
        layout.ensure_dirs()?;''',
)

edit(
    "crates/larphook-runtime/src/lib.rs",
    r'''            capabilities.clone(),
        );
        let mut native = Vec::new();
        scripts.set_lifecycle(host.lifecycle_state());''',
    r'''            capabilities.clone(),
        );
        if let Some(audio) = backends.audio {
            scripts = scripts.with_audio(audio);
        }
        if let Some(ui) = backends.ui {
            scripts = scripts.with_ui(ui);
        }
        if let Some(draw) = backends.draw {
            scripts = scripts.with_draw(draw);
        }
        if let Some(world) = backends.world {
            scripts = scripts.with_world(world);
        }
        let mut native = Vec::new();
        scripts.set_lifecycle(host.lifecycle_state());''',
)

edit(
    "crates/larphook-runtime/src/lib.rs",
    r'''    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }''',
    r'''    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Timer callbacks that have run since the runtime started.
    pub fn fired_timers(&self) -> u64 {
        self.scripts.fired_timers()
    }''',
)

edit(
    "crates/larphook-cli/src/main.rs",
    r'''mod doctor;
mod run;''',
    r'''mod doctor;
mod mock;
mod run;''',
)

edit(
    "crates/larphook-cli/src/main.rs",
    r'''    /// Write a ready Lua mod from a template. Never overwrites a file.''',
    r'''    /// Run one mod folder against a stand-in game and print what it did.
    Mock {
        /// The mod folder, which holds `mod.toml`.
        folder: PathBuf,
        /// Seconds of fake mod time to run. One jump: a due timer fires once.
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Where storage and config live. Defaults to `<folder>/.larphook-mock`,
        /// so a second run sees what the first wrote.
        #[arg(long)]
        state: Option<PathBuf>,
        /// One prompt answer per line, used in order.
        #[arg(long)]
        answers: Option<PathBuf>,
        /// World values: `weather = "rain"` and a `[player]` table.
        #[arg(long)]
        values: Option<PathBuf>,
        /// Also write the log to this file.
        #[arg(long)]
        log: Option<PathBuf>,
        /// Fire this framework event after the mod loads.
        #[arg(long)]
        event: Option<String>,
    },
    /// Write a ready Lua mod from a template. Never overwrites a file.''',
)

edit(
    "crates/larphook-cli/src/main.rs",
    r'''        Command::New { id, dir } => new_mod(&layout, &id, &dir),''',
    r'''        Command::Mock {
            folder,
            seconds,
            state,
            answers,
            values,
            log,
            event,
        } => {
            return mock::run(mock::MockOptions {
                folder,
                seconds,
                state,
                answers,
                values,
                log,
                event,
            });
        }
        Command::New { id, dir } => new_mod(&layout, &id, &dir),''',
)

edit(
    "crates/larphook-cli/Cargo.toml",
    r'''tempfile.workspace = true
zip.workspace = true''',
    r'''tempfile.workspace = true
toml.workspace = true
zip.workspace = true''',
)

edit(
    "docs/MOD_AUTHORS.md",
    r'''## Test a mod

1. Start with a sample.''',
    r'''## Test a mod

The fastest way to see a mod run is `larphook-cli mock path/to/my-mod`. It runs
the mod against a stand-in game, records every draw, sound, prompt, world read
and storage write in order, answers prompts from a file of answers and moves a
fake clock forward, so a timer due in ten seconds fires at once. It needs no
game and no game data. See [MOCK.md](MOCK.md).

1. Start with a sample.''',
)

edit(
    "docs/MOD_AUTHORS.md",
    r'''4. Run the real runtime in a test. The recording backends are the default:
   `larphook_host::audio::NullAudio` records every call and plays nothing, and
   `larphook_host::ui::NullUi` records prompts and draws nothing. Use
   `ScriptHost::with_audio` and `with_ui` to pass your own recorder.''',
    r'''4. Run the real runtime in a test. The default backends are the null ones:
   `larphook_host::audio::NullAudio` records every call and plays nothing,
   `larphook_host::ui::NullUi` records prompts and draws nothing,
   `larphook_host::draw::NullDraw` refuses every draw and
   `larphook_host::world::NullWorld` refuses every world read, because no
   render or read hook exists. Use `ScriptHost::with_audio`, `with_ui`,
   `with_draw` and `with_world` to pass your own recorder.''',
)

edit(
    "tools/site.toml",
    r'''detail = "No verified game hook exists yet. A mod cannot draw on the screen, play a sound, show a prompt, or read the player and the world."''',
    r'''detail = "No verified game hook exists yet. Drawing, sound, prompts and player or world reads reach a stand-in at most, never the game, so a mod cannot see or change anything inside LarpCity."''',
)

edit(
    ".gitignore",
    r'''/target
/package/mods/LarpHook.dll
*.larpmod
*.zip
''',
    r'''/target
/package/mods/LarpHook.dll
*.larpmod
*.zip
# The stand-in game keeps storage and config here.
.larphook-mock/
''',
)


def main():
    for path, old, new in EDITS:
        file = Path(path)
        text = file.read_text()
        if new in text and old not in text:
            continue
        if old not in text:
            raise SystemExit(f"edit did not match {path}: {old.splitlines()[0][:60]}")
        if text.count(old) != 1:
            raise SystemExit(f"edit matched {text.count(old)} times in {path}")
        file.write_text(text.replace(old, new, 1))
        print(f"edited {path}")


main()
