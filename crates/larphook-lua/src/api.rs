//! The one table of Lua API entries.
//!
//! The loader's Lua API is described here and only here. `docs/api.html` is
//! generated from this table by `larphook-apidoc`, and
//! `crates/larphook-lua/tests/api_doc.rs` fails when a name in this table is
//! missing from a real Lua state, or when a name in the state has no entry.
//!
//! An entry with an empty `name` describes the table itself. An entry with an
//! empty `table` describes a global.

/// What a name in the `Larp` table is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A Lua function.
    Function,
    /// A constant string, number or boolean.
    Value,
    /// A table of data with no functions of its own.
    Data,
}

/// One parameter of a function.
pub struct Param {
    pub name: &'static str,
    /// Lua type, as a mod author sees it: `string`, `integer`, `table`.
    pub ty: &'static str,
    pub optional: bool,
    pub description: &'static str,
}

/// One call, constant, global or data table.
#[derive(Clone, Copy)]
pub struct Entry {
    /// Owning table: `Larp`, `Larp.Storage`, or `""` for a global.
    pub table: &'static str,
    /// Member name, or `""` when the entry describes the table itself.
    pub name: &'static str,
    pub kind: Kind,
    pub summary: &'static str,
    pub params: &'static [Param],
    pub returns: &'static str,
    /// Each item starts with the error code a script sees.
    pub errors: &'static [&'static str],
    /// Permission in `mod.toml`, when the call needs one.
    pub permission: Option<&'static str>,
    /// Capability the build must provide, when the call needs one.
    pub capability: Option<&'static str>,
    /// A short program that runs as written.
    pub example: &'static str,
}

/// The full address of an entry: `Larp.Storage.set`, `Larp.Timer`, `print`.
pub fn key(entry: &Entry) -> String {
    match (entry.table.is_empty(), entry.name.is_empty()) {
        (true, _) => entry.name.to_owned(),
        (false, true) => entry.table.to_owned(),
        (false, false) => format!("{}.{}", entry.table, entry.name),
    }
}

/// The text the page searches, and the text the test searches.
///
/// Only letters, digits, spaces, dots, underscores and dashes stay, so the
/// value is safe inside an HTML attribute.
pub fn search_text(entry: &Entry) -> String {
    let mut text = String::new();
    for part in [
        key(entry),
        entry.summary.to_owned(),
        entry.returns.to_owned(),
        entry
            .params
            .iter()
            .map(|param| format!("{} {}", param.name, param.ty))
            .collect::<Vec<_>>()
            .join(" "),
        entry.errors.join(" "),
        entry.permission.unwrap_or("").to_owned(),
    ] {
        text.push(' ');
        text.push_str(&part);
    }
    text.to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '.' | '_' | '-') {
                ch
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- Larp -------------------------------------------------------------------

const CORE: &[Entry] = &[
    Entry {
        table: "Larp",
        name: "API_VERSION",
        kind: Kind::Value,
        summary: "The Lua API version number, which is 1 today.",
        params: &[],
        returns: "integer",
        errors: &[],
        permission: None,
        capability: None,
        example: "if Larp.API_VERSION < 1 then\n    error(\"this mod needs Lua API 1\")\nend",
    },
    Entry {
        table: "Larp",
        name: "VERSION",
        kind: Kind::Value,
        summary: "The loader version that runs this script.",
        params: &[],
        returns: "string, for example \"0.5.0\"",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"LarpHook \" .. Larp.VERSION)",
    },
    Entry {
        table: "Larp",
        name: "MOD_ID",
        kind: Kind::Value,
        summary: "The mod id from mod.toml.",
        params: &[],
        returns: "string",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"starting \" .. Larp.MOD_ID)",
    },
    Entry {
        table: "Larp",
        name: "OnUnload",
        kind: Kind::Function,
        summary: "Set one function to run when the mod unloads or reloads.",
        params: &[Param {
            name: "callback",
            ty: "function",
            optional: true,
            description: "The function to run. nil clears it.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.OnUnload(function()\n    Larp.Storage.set(\"closed\", \"yes\")\nend)",
    },
    Entry {
        table: "Larp",
        name: "OnFrame",
        kind: Kind::Function,
        summary: "Set one function to run once per host frame. No game frame loop is verified yet, so the loader never calls it; the mock calls it once per fake frame.",
        params: &[Param {
            name: "callback",
            ty: "function",
            optional: true,
            description: "The function to run each frame. nil clears it.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.OnFrame(function()\n    Larp.Draw.text(\"frame \" .. Larp.Time.now(), 10, 10, 14)\nend)",
    },
];

// ---- Larp.System ------------------------------------------------------------

const SYSTEM: &[Entry] = &[
    Entry {
        table: "Larp.System",
        name: "",
        kind: Kind::Data,
        summary: "Facts about this build and the lifecycle. Nothing here changes the game.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"version \" .. Larp.System.version())",
    },
    Entry {
        table: "Larp.System",
        name: "hasCapability",
        kind: Kind::Function,
        summary: "Tell whether this build provides one capability.",
        params: &[Param {
            name: "name",
            ty: "string",
            optional: false,
            description: "Capability name, for example \"audio\" or \"ui.prompts\".",
        }],
        returns: "boolean: false for a name the build does not know",
        errors: &[],
        permission: None,
        capability: None,
        example: "if Larp.System.hasCapability(\"audio\") then\n    Larp.Log.info(\"audio is on\")\nend",
    },
    Entry {
        table: "Larp.System",
        name: "capabilities",
        kind: Kind::Function,
        summary: "List every capability this build provides.",
        params: &[],
        returns: "string[]",
        errors: &[],
        permission: None,
        capability: None,
        example: "for _, name in ipairs(Larp.System.capabilities()) do\n    Larp.Log.info(name)\nend",
    },
    Entry {
        table: "Larp.System",
        name: "version",
        kind: Kind::Function,
        summary: "Return the loader version.",
        params: &[],
        returns: "string",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"loader \" .. Larp.System.version())",
    },
    Entry {
        table: "Larp.System",
        name: "lifecycle",
        kind: Kind::Function,
        summary: "Return the current lifecycle state.",
        params: &[],
        returns: "string, for example \"host_ready\"",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"state \" .. Larp.System.lifecycle())",
    },
];

// ---- Larp.Log ---------------------------------------------------------------

const LOG_FUNCTIONS: &[Entry] = &[
    Entry {
        table: "Larp.Log",
        name: "error",
        kind: Kind::Function,
        summary: "Write one line to the log at error level.",
        params: &[Param {
            name: "message",
            ty: "any",
            optional: false,
            description: "Text to log. A value that is not a string is shown as a Lua value.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.error(\"the door is stuck\")",
    },
    Entry {
        table: "Larp.Log",
        name: "warn",
        kind: Kind::Function,
        summary: "Write one line to the log at warn level.",
        params: &[Param {
            name: "message",
            ty: "any",
            optional: false,
            description: "Text to log.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.warn(\"no config file, using defaults\")",
    },
    Entry {
        table: "Larp.Log",
        name: "info",
        kind: Kind::Function,
        summary: "Write one line to the log at info level.",
        params: &[Param {
            name: "message",
            ty: "any",
            optional: false,
            description: "Text to log.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"mod started\")",
    },
    Entry {
        table: "Larp.Log",
        name: "debug",
        kind: Kind::Function,
        summary: "Write one line to the log at debug level.",
        params: &[Param {
            name: "message",
            ty: "any",
            optional: false,
            description: "Text to log.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.debug(\"tick\")",
    },
    Entry {
        table: "Larp.Log",
        name: "trace",
        kind: Kind::Function,
        summary: "Write one line to the log at trace level.",
        params: &[Param {
            name: "message",
            ty: "any",
            optional: false,
            description: "Text to log.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.trace(\"entered update\")",
    },
];

const LOG_TABLE: &[Entry] = &[Entry {
    table: "Larp.Log",
    name: "",
    kind: Kind::Data,
    summary: "Write lines to mods/LarpHook/logs/larphook.log with the mod id on each line.",
    params: &[],
    returns: "table",
    errors: &[],
    permission: None,
    capability: None,
    example: "Larp.Log.info(\"hello\")",
}];

// ---- Larp.Events ------------------------------------------------------------

const EVENTS: &[Entry] = &[
    Entry {
        table: "Larp.Events",
        name: "",
        kind: Kind::Data,
        summary: "Subscribe to the events the loader emits. A callback runs between frames, not inside one.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Events.on(\"framework.ready\", function(payload)\n    Larp.Log.info(\"ready\")\nend)",
    },
    Entry {
        table: "Larp.Events",
        name: "on",
        kind: Kind::Function,
        summary: "Call a function each time a named event arrives.",
        params: &[
            Param {
                name: "name",
                ty: "string",
                optional: false,
                description: "Event name, 1 to 64 characters, for example \"framework.ready\".",
            },
            Param {
                name: "callback",
                ty: "function",
                optional: false,
                description: "Called with the event payload table.",
            },
        ],
        returns: "integer: a handle for Larp.Events.off",
        errors: &[
            "INVALID_ARGUMENT: the name is empty or longer than 64 characters",
            "LIMIT_EXCEEDED: the subscription limit is reached",
        ],
        permission: None,
        capability: None,
        example: "local handle = Larp.Events.on(\"framework.lifecycle\", function(payload)\n    Larp.Log.info(payload.state)\nend)",
    },
    Entry {
        table: "Larp.Events",
        name: "off",
        kind: Kind::Function,
        summary: "Stop one subscription.",
        params: &[Param {
            name: "handle",
            ty: "integer",
            optional: false,
            description: "The value that Larp.Events.on returned.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "local handle = Larp.Events.on(\"mod.reloaded\", function() end)\nLarp.Events.off(handle)",
    },
];

// ---- Larp.Timer -------------------------------------------------------------

const TIMER: &[Entry] = &[
    Entry {
        table: "Larp.Timer",
        name: "",
        kind: Kind::Data,
        summary: "Run a function later, once or on an interval. Timers run on the script thread.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Timer.after(1000, function() Larp.Log.info(\"one second\") end)",
    },
    Entry {
        table: "Larp.Timer",
        name: "after",
        kind: Kind::Function,
        summary: "Run a function one time after a delay.",
        params: &[
            Param {
                name: "delay_ms",
                ty: "integer",
                optional: false,
                description: "Delay in milliseconds, 0 to 86400000.",
            },
            Param {
                name: "callback",
                ty: "function",
                optional: false,
                description: "The function to run once.",
            },
        ],
        returns: "integer: a token for Larp.Timer.cancel",
        errors: &[
            "INVALID_ARGUMENT: the delay is more than 24 hours",
            "LIMIT_EXCEEDED: the timer limit is reached",
        ],
        permission: None,
        capability: None,
        example: "local token = Larp.Timer.after(500, function()\n    Larp.Log.info(\"half a second\")\nend)",
    },
    Entry {
        table: "Larp.Timer",
        name: "every",
        kind: Kind::Function,
        summary: "Run a function on an interval until it is cancelled.",
        params: &[
            Param {
                name: "interval_ms",
                ty: "integer",
                optional: false,
                description: "Interval in milliseconds, 1 to 86400000.",
            },
            Param {
                name: "callback",
                ty: "function",
                optional: false,
                description: "The function to run each interval.",
            },
        ],
        returns: "integer: a token for Larp.Timer.cancel",
        errors: &[
            "INVALID_ARGUMENT: the interval is 0 or more than 24 hours",
            "LIMIT_EXCEEDED: the timer limit is reached",
        ],
        permission: None,
        capability: None,
        example: "Larp.Timer.every(5000, function()\n    Larp.Log.info(\"five seconds\")\nend)",
    },
    Entry {
        table: "Larp.Timer",
        name: "cancel",
        kind: Kind::Function,
        summary: "Stop a timer that has not run yet.",
        params: &[Param {
            name: "token",
            ty: "integer",
            optional: false,
            description: "The value that after or every returned.",
        }],
        returns: "nil",
        errors: &[],
        permission: None,
        capability: None,
        example: "local token = Larp.Timer.every(1000, function() end)\nLarp.Timer.cancel(token)",
    },
];

// ---- Larp.Storage -----------------------------------------------------------

const STORAGE: &[Entry] = &[
    Entry {
        table: "Larp.Storage",
        name: "",
        kind: Kind::Data,
        summary: "Small key and value store in data/<mod id>/. It is on unless mod.toml turns the storage permission off.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: Some("storage"),
        capability: None,
        example: "Larp.Storage.set(\"visits\", \"1\")\nLarp.Log.info(\"visits \" .. tostring(Larp.Storage.get(\"visits\")))",
    },
    Entry {
        table: "Larp.Storage",
        name: "set",
        kind: Kind::Function,
        summary: "Write one string value under a key.",
        params: &[
            Param {
                name: "key",
                ty: "string",
                optional: false,
                description: "1 to 64 characters from a-z, 0-9, dot, dash and underscore. No two dots in a row.",
            },
            Param {
                name: "value",
                ty: "string",
                optional: false,
                description: "The text to store, at most 65536 bytes.",
            },
        ],
        returns: "boolean: true when the value is written",
        errors: &[
            "PERMISSION_DENIED: the key is not allowed",
            "LIMIT_EXCEEDED: the value is larger than 64 KiB",
            "IO: the file could not be written",
        ],
        permission: Some("storage"),
        capability: None,
        example: "Larp.Storage.set(\"last_seen\", \"2026-12-12\")",
    },
    Entry {
        table: "Larp.Storage",
        name: "get",
        kind: Kind::Function,
        summary: "Read the value under a key.",
        params: &[Param {
            name: "key",
            ty: "string",
            optional: false,
            description: "The key to read.",
        }],
        returns: "string, or nil when the key was never set",
        errors: &[
            "PERMISSION_DENIED: the key is not allowed",
            "LIMIT_EXCEEDED: the stored value is larger than 64 KiB",
        ],
        permission: Some("storage"),
        capability: None,
        example: "local value = Larp.Storage.get(\"last_seen\")\nif value then\n    Larp.Log.info(value)\nend",
    },
    Entry {
        table: "Larp.Storage",
        name: "remove",
        kind: Kind::Function,
        summary: "Delete the value under a key.",
        params: &[Param {
            name: "key",
            ty: "string",
            optional: false,
            description: "The key to delete.",
        }],
        returns: "boolean: true when a value was removed",
        errors: &["PERMISSION_DENIED: the key is not allowed"],
        permission: Some("storage"),
        capability: None,
        example: "Larp.Storage.remove(\"last_seen\")",
    },
];

// ---- Larp.Assets ------------------------------------------------------------

const ASSETS: &[Entry] = &[
    Entry {
        table: "Larp.Assets",
        name: "",
        kind: Kind::Data,
        summary: "Read files the package ships. Reading a file does not draw it.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: Some("assets"),
        capability: Some("assets"),
        example: "local bytes = Larp.Assets.read(\"assets/data.json\")",
    },
    Entry {
        table: "Larp.Assets",
        name: "read",
        kind: Kind::Function,
        summary: "Return the bytes of one file inside the package.",
        params: &[Param {
            name: "name",
            ty: "string",
            optional: false,
            description: "Relative path inside the package, at most 512 bytes. No drive letter, no backslash and no two dots in a row.",
        }],
        returns: "string of bytes, or nil and a reason string",
        errors: &[
            "PERMISSION_DENIED: the assets permission is off, or the name is not safe",
            "NOT_FOUND: the package has no such file",
            "LIMIT_EXCEEDED: the file is larger than 64 MiB, or the name is too long",
            "IO: the file could not be read",
        ],
        permission: Some("assets"),
        capability: Some("assets"),
        example: "local bytes, why = Larp.Assets.read(\"assets/data.json\")\nif not bytes then\n    Larp.Log.warn(\"no data: \" .. why)\n    return\nend\nLarp.Log.info(#bytes .. \" bytes\")",
    },
    Entry {
        table: "Larp.Assets",
        name: "size",
        kind: Kind::Function,
        summary: "Return the byte count of one file inside the package.",
        params: &[Param {
            name: "name",
            ty: "string",
            optional: false,
            description: "Relative path inside the package.",
        }],
        returns: "integer byte count, or nil and a reason string",
        errors: &[
            "PERMISSION_DENIED: the assets permission is off, or the name is not safe",
            "NOT_FOUND: the package has no such file",
            "IO: the file could not be read",
        ],
        permission: Some("assets"),
        capability: Some("assets"),
        example: "local size, why = Larp.Assets.size(\"assets/data.json\")\nif size then\n    Larp.Log.info(size .. \" bytes\")\nend",
    },
];

// ---- Larp.Audio -------------------------------------------------------------

const AUDIO: &[Entry] = &[
    Entry {
        table: "Larp.Audio",
        name: "",
        kind: Kind::Data,
        summary: "Ask the host to play a sound. No game hook exists yet, so nothing is heard.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: Some("audio"),
        capability: Some("audio"),
        example: "Larp.Audio.setMasterVolume(0.5)",
    },
    Entry {
        table: "Larp.Audio",
        name: "play",
        kind: Kind::Function,
        summary: "Ask the host to play one sound file from the package.",
        params: &[
            Param {
                name: "name",
                ty: "string",
                optional: false,
                description: "Relative path inside the package, for example \"sounds/click.ogg\".",
            },
            Param {
                name: "opts",
                ty: "table",
                optional: true,
                description: "volume (number, 0 to 1, default 1.0) and looping (boolean, default false).",
            },
        ],
        returns: "integer handle, or nil and a reason string",
        errors: &[
            "PERMISSION_DENIED: the audio permission is off",
            "UNSUPPORTED: this build has no audio capability",
            "NOT_FOUND: the package has no such file",
            "INVALID_ARGUMENT: volume is not between 0 and 1",
            "IO: the host could not start the sound",
        ],
        permission: Some("audio"),
        capability: Some("audio"),
        example: "local handle, why = Larp.Audio.play(\"sounds/click.ogg\", { volume = 0.8 })\nif not handle then\n    Larp.Log.warn(\"no sound: \" .. why)\nend",
    },
    Entry {
        table: "Larp.Audio",
        name: "stop",
        kind: Kind::Function,
        summary: "Stop one sound this mod started.",
        params: &[Param {
            name: "handle",
            ty: "integer",
            optional: false,
            description: "The value that play returned.",
        }],
        returns: "true, or nil and a reason string",
        errors: &[
            "INVALID_HANDLE: no sound with this handle",
            "PERMISSION_DENIED: the audio permission is off",
            "UNSUPPORTED: this build has no audio capability",
        ],
        permission: Some("audio"),
        capability: Some("audio"),
        example: "local handle = Larp.Audio.play(\"sounds/click.ogg\")\nif handle then\n    Larp.Audio.stop(handle)\nend",
    },
    Entry {
        table: "Larp.Audio",
        name: "setMasterVolume",
        kind: Kind::Function,
        summary: "Set the master volume for the sounds this mod plays.",
        params: &[Param {
            name: "volume",
            ty: "number",
            optional: false,
            description: "0.0 to 1.0.",
        }],
        returns: "true, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: volume is not between 0 and 1",
            "PERMISSION_DENIED: the audio permission is off",
            "UNSUPPORTED: this build has no audio capability",
        ],
        permission: Some("audio"),
        capability: Some("audio"),
        example: "Larp.Audio.setMasterVolume(0.25)",
    },
    Entry {
        table: "Larp.Audio",
        name: "masterVolume",
        kind: Kind::Function,
        summary: "Return the current master volume.",
        params: &[],
        returns: "number: 0.0 to 1.0",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"volume \" .. Larp.Audio.masterVolume())",
    },
];

// ---- Larp.UI ----------------------------------------------------------------

const UI: &[Entry] = &[
    Entry {
        table: "Larp.UI",
        name: "",
        kind: Kind::Data,
        summary: "Ask the host for an interaction prompt. No game hook exists yet, so nothing is drawn.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: Some("ui.prompts"),
        capability: Some("ui.prompts"),
        example: "Larp.Log.info(#Larp.UI.prompts() .. \" prompts\")",
    },
    Entry {
        table: "Larp.UI",
        name: "prompt",
        kind: Kind::Function,
        summary: "Register one prompt and get its id.",
        params: &[Param {
            name: "spec",
            ty: "table",
            optional: false,
            description: "label (string, 1 to 80 characters), distance (number, 0 to 50), on_activate (function).",
        }],
        returns: "integer prompt id, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: the label or the distance is out of range",
            "PERMISSION_DENIED: the ui.prompts permission is off",
            "UNSUPPORTED: this build has no prompt capability",
        ],
        permission: Some("ui.prompts"),
        capability: Some("ui.prompts"),
        example: "local id, why = Larp.UI.prompt({\n    label = \"Open door\",\n    distance = 2.5,\n    on_activate = function() Larp.Log.info(\"opened\") end,\n})",
    },
    Entry {
        table: "Larp.UI",
        name: "removePrompt",
        kind: Kind::Function,
        summary: "Remove one prompt this mod registered.",
        params: &[Param {
            name: "id",
            ty: "integer",
            optional: false,
            description: "The value that prompt returned.",
        }],
        returns: "true, or nil and a reason string",
        errors: &[
            "INVALID_HANDLE: no prompt with this id",
            "PERMISSION_DENIED: the ui.prompts permission is off",
            "UNSUPPORTED: this build has no prompt capability",
        ],
        permission: Some("ui.prompts"),
        capability: Some("ui.prompts"),
        example: "local id = Larp.UI.prompt({ label = \"Open door\", distance = 2, on_activate = function() end })\nif id then\n    Larp.UI.removePrompt(id)\nend",
    },
    Entry {
        table: "Larp.UI",
        name: "prompts",
        kind: Kind::Function,
        summary: "List the prompts this mod registered.",
        params: &[],
        returns: "table[]: one table per prompt, with id, label and distance",
        errors: &[],
        permission: None,
        capability: None,
        example: "for _, prompt in ipairs(Larp.UI.prompts()) do\n    Larp.Log.info(prompt.label)\nend",
    },
];

// ---- Larp.Draw --------------------------------------------------------------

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

// ---- Larp.Time --------------------------------------------------------------

const TIME: &[Entry] = &[
    Entry {
        table: "Larp.Time",
        name: "",
        kind: Kind::Data,
        summary: "Read the host clock. It needs no game: the loader reports elapsed time, and the mock reports the fake clock its frames move.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"now \" .. Larp.Time.now() .. \" ms\")",
    },
    Entry {
        table: "Larp.Time",
        name: "now",
        kind: Kind::Function,
        summary: "Milliseconds since the host started. It never goes backwards, and under the mock it moves once per frame.",
        params: &[],
        returns: "integer",
        errors: &[],
        permission: None,
        capability: None,
        example: "local start = Larp.Time.now()\nLarp.Timer.after(500, function()\n    Larp.Log.info(\"after \" .. (Larp.Time.now() - start) .. \" ms\")\nend)",
    },
];

// ---- Larp.Input -------------------------------------------------------------

const INPUT: &[Entry] = &[
    Entry {
        table: "Larp.Input",
        name: "",
        kind: Kind::Data,
        summary: "Read a held key or the mouse. No input hook exists yet, so the loader refuses every read with UNSUPPORTED; the mock answers from its input script.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "if Larp.Input.isDown(\"w\") then\n    Larp.Log.info(\"walking\")\nend",
    },
    Entry {
        table: "Larp.Input",
        name: "isDown",
        kind: Kind::Function,
        summary: "Tell whether one key is held down now.",
        params: &[Param {
            name: "key",
            ty: "string",
            optional: false,
            description: "Lowercase name, for example \"w\", \"space\" or \"mouse.left\".",
        }],
        returns: "boolean, or nil and a reason string",
        errors: &[
            "INVALID_ARGUMENT: the name is empty or holds a character other than a letter, digit, dot, dash or underscore",
            "UNSUPPORTED: this build has no input hook",
        ],
        permission: None,
        capability: None,
        example: "local down, why = Larp.Input.isDown(\"w\")\nif down == nil then\n    Larp.Log.info(why)\nend",
    },
    Entry {
        table: "Larp.Input",
        name: "mouse",
        kind: Kind::Function,
        summary: "Read the mouse position in screen points.",
        params: &[],
        returns: "table with x and y, or nil and a reason string",
        errors: &["UNSUPPORTED: this build has no input hook"],
        permission: None,
        capability: None,
        example: "local mouse, why = Larp.Input.mouse()\nif mouse then\n    Larp.Log.info(mouse.x .. \", \" .. mouse.y)\nend",
    },
];

// ---- Larp.Config and Larp.Diagnostics --------------------------------------

const CONFIG: &[Entry] = &[Entry {
    table: "Larp.Config",
    name: "",
    kind: Kind::Data,
    summary: "Read-only copy of the mod's own config.toml, taken at load. It has no functions.",
    params: &[],
    returns: "table, empty when the mod has no config.toml",
    errors: &[],
    permission: None,
    capability: None,
    example: "local speed = Larp.Config.speed or 1.0\nLarp.Log.info(\"speed \" .. tostring(speed))",
}];

const DIAGNOSTICS: &[Entry] = &[
    Entry {
        table: "Larp.Diagnostics",
        name: "",
        kind: Kind::Data,
        summary: "Counters for this mod, for a status line or a bug report.",
        params: &[],
        returns: "table",
        errors: &[],
        permission: None,
        capability: None,
        example: "Larp.Log.info(\"errors \" .. Larp.Diagnostics.info().errors)",
    },
    Entry {
        table: "Larp.Diagnostics",
        name: "info",
        kind: Kind::Function,
        summary: "Return the counters and the build facts of this mod.",
        params: &[],
        returns: "table: mod_id, version, api_version, errors, timers, subscriptions, sounds, prompts, capabilities",
        errors: &[],
        permission: None,
        capability: None,
        example: "local info = Larp.Diagnostics.info()\nLarp.Log.info(info.mod_id .. \" has \" .. info.errors .. \" errors\")",
    },
];

// ---- print ------------------------------------------------------------------

const GLOBALS: &[Entry] = &[Entry {
    table: "",
    name: "print",
    kind: Kind::Function,
    summary: "Write one line to the log at info level. It replaces the Lua print.",
    params: &[Param {
        name: "message",
        ty: "any",
        optional: false,
        description: "Text to log.",
    }],
    returns: "nil",
    errors: &[],
    permission: None,
    capability: None,
    example: "print(\"hello from the mod\")",
}];

/// Every entry, in page order: core, then one section per table, then globals.
pub const ENTRIES: &[Entry] = &[
    CORE[0],
    CORE[1],
    CORE[2],
    CORE[3],
    CORE[4],
    SYSTEM[0],
    SYSTEM[1],
    SYSTEM[2],
    SYSTEM[3],
    SYSTEM[4],
    LOG_TABLE[0],
    LOG_FUNCTIONS[0],
    LOG_FUNCTIONS[1],
    LOG_FUNCTIONS[2],
    LOG_FUNCTIONS[3],
    LOG_FUNCTIONS[4],
    EVENTS[0],
    EVENTS[1],
    EVENTS[2],
    TIMER[0],
    TIMER[1],
    TIMER[2],
    TIMER[3],
    STORAGE[0],
    STORAGE[1],
    STORAGE[2],
    STORAGE[3],
    ASSETS[0],
    ASSETS[1],
    ASSETS[2],
    AUDIO[0],
    AUDIO[1],
    AUDIO[2],
    AUDIO[3],
    AUDIO[4],
    UI[0],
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
    TIME[0],
    TIME[1],
    INPUT[0],
    INPUT[1],
    INPUT[2],
    CONFIG[0],
    DIAGNOSTICS[0],
    DIAGNOSTICS[1],
    GLOBALS[0],
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_key_is_unique() {
        let keys: BTreeSet<String> = ENTRIES.iter().map(key).collect();
        assert_eq!(keys.len(), ENTRIES.len(), "two entries share a name");
    }

    #[test]
    fn an_entry_has_a_summary_a_return_and_an_example() {
        for entry in ENTRIES {
            assert!(!entry.summary.is_empty(), "{} has no summary", key(entry));
            assert!(!entry.returns.is_empty(), "{} has no return", key(entry));
            assert!(!entry.example.is_empty(), "{} has no example", key(entry));
            assert!(
                entry.summary.ends_with('.'),
                "{} summary is not one sentence",
                key(entry)
            );
        }
    }

    #[test]
    fn a_permission_is_named_like_a_manifest_key() {
        for entry in ENTRIES {
            if let Some(permission) = entry.permission {
                assert!(
                    permission
                        .chars()
                        .all(|ch| ch.is_ascii_lowercase() || ch == '.' || ch == '_'),
                    "{} names a bad permission {permission}",
                    key(entry)
                );
            }
        }
    }
}
