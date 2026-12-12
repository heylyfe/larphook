//! The worker loop that runs mutated seeds until a deadline.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::{Report, Seed, hex, mutate};

/// Run `target` on mutated seeds until the deadline.
///
/// The work happens on a worker thread, so the caller can see a hang as well
/// as a panic. A panic is reported with the seed name and the first bytes of
/// the input; that input should become a new seed.
pub fn run(
    seeds: &[Seed],
    seconds: f64,
    start: u64,
    target: fn(&[u8]) -> Result<(), String>,
) -> Report {
    quiet_panics();
    let seconds = seconds.max(0.05);
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    let seeds: Vec<(String, Vec<u8>)> = seeds
        .iter()
        .map(|seed| (seed.name.to_owned(), seed.bytes.clone()))
        .collect();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut state = start | 1;
        let mut iterations = 0usize;
        while Instant::now() < deadline {
            let (name, input) = mutate(&seeds, &mut state);
            iterations += 1;
            if panic::catch_unwind(AssertUnwindSafe(|| target(&input))).is_err() {
                let _ = sender.send(Err((
                    format!("{} panicked on {}", name, hex(&input)),
                    iterations,
                )));
                return;
            }
        }
        let _ = sender.send(Ok(iterations));
    });
    match receiver.recv_timeout(Duration::from_secs_f64(seconds + 5.0)) {
        Ok(Ok(iterations)) => Report {
            iterations,
            finding: None,
        },
        Ok(Err((finding, iterations))) => Report {
            iterations,
            finding: Some(finding),
        },
        Err(_) => Report {
            iterations: 0,
            finding: Some(format!(
                "no input finished within {} seconds: possible hang",
                seconds + 5.0
            )),
        },
    }
}

/// A panic is a finding, not a crash report: keep the output of a fuzz run to
/// the report itself.
fn quiet_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        panic::set_hook(Box::new(|_| {}));
    });
}
