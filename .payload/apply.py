"""Apply the docs and cli wiring for the `ls` command by line anchors."""
import pathlib
import sys

MAIN = "crates/larphook-cli/src/main.rs"
DOCS = "docs/MOD_AUTHORS.md"
SITE = "tools/site.toml"


def swap(path, old, new, added):
    text = pathlib.Path(path).read_text()
    if added in text:
        print(f"{path}: already applied")
        return
    if text.count(old) != 1:
        sys.exit(f"{path}: {text.count(old)} matches for {old.splitlines()[0]!r}")
    pathlib.Path(path).write_text(text.replace(old, new, 1))
    print(f"{path}: applied")


swap(
    MAIN,
    "mod doctor;\nmod mock;",
    "mod doctor;\nmod ls;\nmod mock;",
    "mod ls;",
)
swap(
    MAIN,
    "    /// Write a diagnostic ZIP next to the logs.\n    ExportDiagnostics,",
    "    /// Show every package, its signature and permissions, and why it would not load.\n"
    "    Ls {\n"
    "        /// The Larp folder that contains `mods`. Defaults to `--root`.\n"
    "        #[arg(value_name = \"ROOT\")]\n"
    "        path: Option<PathBuf>,\n"
    "        /// Print JSON with a fixed shape, for scripts.\n"
    "        #[arg(long)]\n"
    "        json: bool,\n"
    "    },\n"
    "    /// Write a diagnostic ZIP next to the logs.\n"
    "    ExportDiagnostics,",
    "        json: bool,\n    },",
)
swap(
    MAIN,
    "        Command::New { id, dir } => new_mod(&layout, &id, &dir),",
    "        Command::Ls { path, json } => {\n"
    "            return ls::run(ls::Options {\n"
    "                root: path.unwrap_or_else(|| cli.root.clone()),\n"
    "                json,\n"
    "            });\n"
    "        }\n"
    "        Command::New { id, dir } => new_mod(&layout, &id, &dir),",
    "Command::Ls { path, json }",
)
swap(
    DOCS,
    "## What cannot be done yet",
    """## Check your package before you ship

`larphook-cli ls` reads every package in a Larp folder and says what each one
asks for and whether it would load now:

```text
larphook-cli ls C:\\Larp
larphook-cli ls C:\\Larp --json
```

For each package it prints the id, the name, the version, the loader API range
that the mod asks for, the state of its signature, the permissions and whether
it would load now. When it would not, one plain sentence says why: a signature
the policy refuses, a missing permission, a package that fails a check, or a
folder that is not a mod. A package that cannot be read at all is listed with
its folder name and the reason, and the rest still print.

`ls` is read only: it writes nothing and runs no mod script. The packages print
in name order, and the run ends with one line of counts. The exit code is 0
when every package would load and 2 when at least one would not, so a build
script can use it as a check. `--json` prints the same data with a fixed shape.

## What cannot be done yet""",
    "## Check your package before you ship",
)
swap(
    SITE,
    '[[works]]\nname = "Diagnostics"',
    '[[works]]\nname = "See what is installed"\n'
    'detail = "larphook-cli ls prints every package in a folder and one plain sentence for each one that would not load, without running it."\n\n'
    '[[works]]\nname = "Diagnostics"',
    'name = "See what is installed"',
)
