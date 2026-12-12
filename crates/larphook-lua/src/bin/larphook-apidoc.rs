//! Write `docs/api.html` from the entry table.
//!
//! Usage: `cargo run -p larphook-lua --bin larphook-apidoc -- [path]`.
//! The default path is `docs/api.html`, relative to the current folder.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/api.html"));
    let page = larphook_lua::api_page::render_html(env!("CARGO_PKG_VERSION"));
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        eprintln!("could not create {}: {error}", parent.display());
        return ExitCode::FAILURE;
    }
    if let Err(error) = std::fs::write(&path, page.as_bytes()) {
        eprintln!("could not write {}: {error}", path.display());
        return ExitCode::FAILURE;
    }
    println!("wrote {} ({} bytes)", path.display(), page.len());
    ExitCode::SUCCESS
}
