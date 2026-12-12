//! Time backend. A mod reads `Larp.Time.now()`, and the loader asks the host
//! what that is. A real build reports elapsed time; the command-line mock
//! reports the fake clock its frame loop moves. No game hook is needed, so
//! this backend works today.

use std::time::Instant;

/// The clock a mod reads with `Larp.Time.now()`.
pub trait ClockHost: Send + Sync {
    /// Milliseconds since the host started. The value never goes backwards.
    fn now_ms(&self) -> u64;
}

/// Milliseconds since the process started, taken from the system clock.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockHost for SystemClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_never_goes_backwards() {
        let clock = SystemClock::new();
        let first = clock.now_ms();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let second = clock.now_ms();
        assert!(second >= first, "{second} < {first}");
        assert!(second < 60_000, "a fresh clock read {second} ms");
    }
}
