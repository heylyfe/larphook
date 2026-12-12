//! Write the two published pages: `docs/api.html` and `docs/index.html`.
//!
//! Usage: `cargo run -p larphook-lua --bin larphook-apidoc -- [api path] [index path]`.
//! The defaults are `docs/api.html` and `docs/index.html`, from the current
//! folder. The landing page reads `tools/site.toml`, in the same folder.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn write(path: &Path, text: &str) -> Result<(), ExitCode> {
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        eprintln!("could not create {}: {error}", parent.display());
        return Err(ExitCode::FAILURE);
    }
    if let Err(error) = std::fs::write(path, text.as_bytes()) {
        eprintln!("could not write {}: {error}", path.display());
        return Err(ExitCode::FAILURE);
    }
    println!("wrote {} ({} bytes)", path.display(), text.len());
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let api_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/api.html"));
    let index_path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/index.html"));

    let api = larphook_lua::api_page::render_html(env!("CARGO_PKG_VERSION"));
    if write(&api_path, &api).is_err() {
        return ExitCode::FAILURE;
    }

    let site = match larphook_lua::site::load(Path::new(larphook_lua::site::DATA_PATH)) {
        Ok(site) => site,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let index = larphook_lua::site::render_html(env!("CARGO_PKG_VERSION"), &site);
    if write(&index_path, &index).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
