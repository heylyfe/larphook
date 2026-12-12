//! Seeded fuzz harnesses for the two readers that take bytes from a stranger:
//! the `.larpmod` reader and the `mod.toml` parser.
//!
//! There is no external fuzzer and no new toolchain. Each run starts from a
//! fixed list of nasty inputs (`package_seeds`, `manifest_seeds`), applies
//! small deterministic mutations, and stops at a deadline. A panic becomes a
//! finding with the input that produced it, so it can be added to the list and
//! fixed. `cargo test` runs both harnesses for about a second each, so every
//! CI run exercises them; the `fuzz_package` and `fuzz_manifest` binaries run
//! the same code for longer by hand.

mod engine;
mod seeds;
mod targets;

pub use engine::run;
pub use seeds::{manifest_seed_results, manifest_seeds, package_seed_results, package_seeds};
pub use targets::{fuzz_limits, read_manifest, read_package};

/// A named input that a hostile mod author could send.
#[derive(Debug, Clone)]
pub struct Seed {
    pub name: &'static str,
    pub bytes: Vec<u8>,
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub iterations: usize,
    pub finding: Option<String>,
}

impl Report {
    /// True when nothing panicked and nothing hung.
    pub fn is_clean(&self) -> bool {
        self.finding.is_none()
    }
}

/// Fuzz the package reader for `seconds`, starting from `seed`.
pub fn run_package(seconds: f64, seed: u64) -> Report {
    run(&package_seeds(), seconds, seed, read_package)
}

/// Fuzz the manifest parser for `seconds`, starting from `seed`.
pub fn run_manifest(seconds: f64, seed: u64) -> Report {
    run(&manifest_seeds(), seconds, seed, read_manifest)
}

/// Mutate one seed: flip, cut, insert or overwrite bytes.
fn mutate(seeds: &[(String, Vec<u8>)], state: &mut u64) -> (String, Vec<u8>) {
    let index = (next(state) as usize) % seeds.len();
    let (name, base) = &seeds[index];
    let mut input = base.clone();
    let rounds = 1 + (next(state) as usize) % 8;
    for _ in 0..rounds {
        match next(state) % 5 {
            0 if !input.is_empty() => {
                let at = (next(state) as usize) % input.len();
                input[at] ^= 1 << (next(state) % 8);
            }
            1 if input.len() > 1 => {
                let at = (next(state) as usize) % input.len();
                input.truncate(at.max(1));
            }
            2 => {
                let at = (next(state) as usize) % (input.len() + 1);
                input.insert(at, (next(state) & 0xff) as u8);
            }
            3 if !input.is_empty() => {
                let at = (next(state) as usize) % input.len();
                input[at] = (next(state) & 0xff) as u8;
            }
            4 if input.len() < 128 * 1024 => {
                input.extend_from_slice(b"..");
                input.extend_from_slice(b"/..");
                input.extend_from_slice(b"/CON");
                input.push(0);
            }
            _ => {}
        }
    }
    (name.clone(), input)
}

fn next(state: &mut u64) -> u64 {
    let mut value = *state;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    *state = value;
    value
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let shown = &bytes[..bytes.len().min(256)];
    let mut text = String::with_capacity(shown.len() * 2);
    for byte in shown {
        let _ = write!(text, "{byte:02x}");
    }
    if bytes.len() > shown.len() {
        text.push_str("...");
    }
    text
}
