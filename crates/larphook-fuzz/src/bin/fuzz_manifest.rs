//! Fuzz the `mod.toml` parser for a few seconds.
//!
//! Usage: `cargo run -p larphook-fuzz --bin fuzz_manifest -- [seconds] [seed]`

fn main() {
    let mut args = std::env::args().skip(1);
    let seconds = args
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(3.0);
    let seed = args
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1);
    let report = larphook_fuzz::run_manifest(seconds, seed);
    println!(
        "manifest parser: {} inputs in {seconds}s, seed {seed}",
        report.iterations
    );
    match report.finding {
        None => println!("no panic and no hang"),
        Some(finding) => {
            println!("finding: {finding}");
            std::process::exit(1);
        }
    }
}
