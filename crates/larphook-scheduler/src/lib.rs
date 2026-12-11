//! A non-blocking timer scheduler and the deferred game-command queue.
//!
//! Time is supplied by the caller (`now_ms`) so tests are deterministic and
//! the runtime can later switch between real time and a verified game clock.
//! No sleep is ever made here, and no timer blocks the thread that pumps it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::validate_mod_id;

pub type ModId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimerHandle(u64);

impl TimerHandle {
    pub fn raw(self) -> u64 {
        self.0
    }
}

struct Job {
    handle: TimerHandle,
    owner: ModId,
    due_ms: u64,
    interval_ms: Option<u64>,
    callback: Box<dyn FnMut() -> Result<(), String>>,
    runs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerLimits {
    pub maximum_jobs: usize,
    pub maximum_jobs_per_tick: usize,
}

impl Default for SchedulerLimits {
    fn default() -> Self {
        Self {
            maximum_jobs: 4096,
            maximum_jobs_per_tick: 256,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickReport {
    pub ran: usize,
    pub errors: usize,
    pub deferred: usize,
    pub cancelled_during_tick: usize,
    pub elapsed: Duration,
}

/// Timer errors carry the owner so the runtime can quarantine a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerError {
    pub owner: ModId,
    pub message: String,
}

/// Owned by one thread. It is deliberately not `Send`: Lua callbacks are not
/// thread-safe and must run on the script thread only.
pub struct Scheduler {
    jobs: BTreeMap<TimerHandle, Job>,
    due: BTreeMap<(u64, u64), TimerHandle>,
    next_handle: u64,
    limits: SchedulerLimits,
    last_errors: Vec<TimerError>,
}

impl Scheduler {
    pub fn new(limits: SchedulerLimits) -> Self {
        Self {
            jobs: BTreeMap::new(),
            due: BTreeMap::new(),
            next_handle: 1,
            limits,
            last_errors: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    pub fn take_errors(&mut self) -> Vec<TimerError> {
        std::mem::take(&mut self.last_errors)
    }

    fn insert(
        &mut self,
        owner: &str,
        delay_ms: u64,
        interval_ms: Option<u64>,
        callback: impl FnMut() -> Result<(), String> + 'static,
    ) -> LarpResult<TimerHandle> {
        if owner != "framework" {
            validate_mod_id(owner)?;
        }
        if self.jobs.len() >= self.limits.maximum_jobs {
            return Err(LarpError::new(
                ErrorCode::QueueFull,
                format!("timer limit reached ({} jobs)", self.limits.maximum_jobs),
            ));
        }
        let handle = TimerHandle(self.next_handle);
        self.next_handle += 1;
        let due_ms = delay_ms;
        self.due.insert((due_ms, handle.0), handle);
        self.jobs.insert(
            handle,
            Job {
                handle,
                owner: owner.to_owned(),
                due_ms,
                interval_ms,
                callback: Box::new(callback),
                runs: 0,
            },
        );
        Ok(handle)
    }

    /// Run once after `delay_ms` from 0. The caller advances time in `tick`.
    pub fn schedule_after(
        &mut self,
        owner: &str,
        delay_ms: u64,
        callback: impl FnMut() -> Result<(), String> + 'static,
    ) -> LarpResult<TimerHandle> {
        self.insert(owner, delay_ms, None, callback)
    }

    /// Run every `interval_ms`. Intervals missed while the game was busy are
    /// coalesced: the callback runs once, not once per missed interval.
    pub fn schedule_every(
        &mut self,
        owner: &str,
        interval_ms: u64,
        callback: impl FnMut() -> Result<(), String> + 'static,
    ) -> LarpResult<TimerHandle> {
        if interval_ms == 0 {
            return Err(LarpError::invalid("timer interval must be at least 1 ms"));
        }
        self.insert(owner, interval_ms, Some(interval_ms), callback)
    }

    pub fn cancel(&mut self, handle: TimerHandle) -> bool {
        let Some(job) = self.jobs.remove(&handle) else {
            return false;
        };
        self.due.remove(&(job.due_ms, handle.0));
        true
    }

    pub fn cancel_owner(&mut self, owner: &str) -> usize {
        let handles: Vec<TimerHandle> = self
            .jobs
            .values()
            .filter(|job| job.owner == owner)
            .map(|job| job.handle)
            .collect();
        for handle in &handles {
            self.cancel(*handle);
        }
        handles.len()
    }

    /// Run every timer due at `now_ms`, stopping when the budget or the
    /// per-tick cap is reached. Unrun timers stay due and run on the next tick.
    pub fn tick(&mut self, now_ms: u64, budget: Duration) -> TickReport {
        let started = Instant::now();
        let mut report = TickReport::default();
        let mut ran_handles: Vec<TimerHandle> = Vec::new();
        let deadline = started + budget;

        while report.ran < self.limits.maximum_jobs_per_tick {
            if Instant::now() >= deadline {
                report.deferred = self.due.keys().filter(|(due, _)| *due <= now_ms).count();
                break;
            }
            let Some((&(due, _), &handle)) = self.due.iter().next() else {
                break;
            };
            if due > now_ms {
                break;
            }
            if !self.jobs.contains_key(&handle) {
                self.due.remove(&(due, handle.0));
                continue;
            }
            self.due.remove(&(due, handle.0));
            {
                let job = self.jobs.get_mut(&handle).expect("checked");
                job.runs += 1;
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (job.callback)()));
                match outcome {
                    Ok(Ok(())) => {}
                    Ok(Err(message)) => {
                        report.errors += 1;
                        self.last_errors.push(TimerError {
                            owner: job.owner.clone(),
                            message,
                        });
                    }
                    Err(_) => {
                        report.errors += 1;
                        self.last_errors.push(TimerError {
                            owner: job.owner.clone(),
                            message: "timer callback panicked".to_owned(),
                        });
                    }
                }
            }
            report.ran += 1;

            // Missed intervals are coalesced: after a stall the timer runs
            // once and the next run is one full interval from now, never a
            // burst of catch-up callbacks.
            let reschedule = self.jobs.get(&handle).and_then(|job| {
                job.interval_ms.map(|interval| {
                    let on_time = due.saturating_add(interval);
                    let next_due = if on_time <= now_ms {
                        now_ms.saturating_add(interval)
                    } else {
                        on_time
                    };
                    (next_due, interval)
                })
            });
            match reschedule {
                Some((next_due, _)) => {
                    if let Some(job) = self.jobs.get_mut(&handle) {
                        job.due_ms = next_due;
                    }
                    self.due.insert((next_due, handle.0), handle);
                }
                None => {
                    self.jobs.remove(&handle);
                    ran_handles.push(handle);
                }
            }
        }
        let _ = ran_handles;

        if report.ran >= self.limits.maximum_jobs_per_tick {
            report.deferred = report
                .deferred
                .max(self.due.keys().filter(|(due, _)| *due <= now_ms).count());
        }
        report.elapsed = started.elapsed();
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn scheduler() -> Scheduler {
        Scheduler::new(SchedulerLimits {
            maximum_jobs: 8,
            maximum_jobs_per_tick: 16,
        })
    }

    #[test]
    fn after_runs_once_at_its_due_time() {
        let mut scheduler = scheduler();
        let counter = Rc::new(RefCell::new(0));
        let copy = Rc::clone(&counter);
        scheduler
            .schedule_after("example.a", 100, move || {
                *copy.borrow_mut() += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(scheduler.tick(99, Duration::from_millis(50)).ran, 0);
        assert_eq!(scheduler.tick(100, Duration::from_millis(50)).ran, 1);
        assert_eq!(scheduler.tick(200, Duration::from_millis(50)).ran, 0);
        assert_eq!(*counter.borrow(), 1);
        assert!(scheduler.is_empty());
    }

    #[test]
    fn every_repeats_and_missed_intervals_are_coalesced() {
        let mut scheduler = scheduler();
        let counter = Rc::new(RefCell::new(0));
        let copy = Rc::clone(&counter);
        scheduler
            .schedule_every("example.a", 100, move || {
                *copy.borrow_mut() += 1;
                Ok(())
            })
            .unwrap();
        scheduler.tick(100, Duration::from_millis(50));
        // 500 ms of game time passed with no tick: run once, not five times.
        scheduler.tick(500, Duration::from_millis(50));
        assert_eq!(*counter.borrow(), 2);
    }

    #[test]
    fn cancellation_removes_the_timer_and_frees_the_slot() {
        let mut scheduler = scheduler();
        let handle = scheduler
            .schedule_after("example.a", 10, || Ok(()))
            .unwrap();
        assert!(scheduler.cancel(handle));
        assert!(!scheduler.cancel(handle));
        assert_eq!(scheduler.tick(10, Duration::from_millis(50)).ran, 0);
    }

    #[test]
    fn owner_cleanup_removes_all_its_timers() {
        let mut scheduler = scheduler();
        scheduler
            .schedule_after("example.a", 10, || Ok(()))
            .unwrap();
        scheduler
            .schedule_every("example.a", 10, || Ok(()))
            .unwrap();
        scheduler
            .schedule_after("example.b", 10, || Ok(()))
            .unwrap();
        assert_eq!(scheduler.cancel_owner("example.a"), 2);
        assert_eq!(scheduler.len(), 1);
    }

    #[test]
    fn timer_limit_is_enforced() {
        let mut scheduler = Scheduler::new(SchedulerLimits {
            maximum_jobs: 2,
            maximum_jobs_per_tick: 4,
        });
        scheduler.schedule_after("example.a", 1, || Ok(())).unwrap();
        scheduler.schedule_after("example.a", 1, || Ok(())).unwrap();
        let error = scheduler
            .schedule_after("example.a", 1, || Ok(()))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::QueueFull);
    }

    #[test]
    fn errors_are_collected_with_the_owner() {
        let mut scheduler = scheduler();
        scheduler
            .schedule_after("example.a", 1, || Err("bad timer".to_owned()))
            .unwrap();
        let report = scheduler.tick(1, Duration::from_millis(50));
        assert_eq!(report.errors, 1);
        let errors = scheduler.take_errors();
        assert_eq!(errors[0].owner, "example.a");
        assert_eq!(errors[0].message, "bad timer");
    }

    #[test]
    fn a_panicking_timer_is_isolated() {
        let mut scheduler = scheduler();
        scheduler
            .schedule_after("example.a", 1, || panic!("boom"))
            .unwrap();
        let report = scheduler.tick(1, Duration::from_millis(50));
        assert_eq!(report.errors, 1);
        assert!(scheduler.is_empty());
    }

    #[test]
    fn a_zero_budget_defers_work() {
        let mut scheduler = scheduler();
        let counter = Rc::new(RefCell::new(0));
        let copy = Rc::clone(&counter);
        scheduler
            .schedule_after("example.a", 1, move || {
                *copy.borrow_mut() += 1;
                Ok(())
            })
            .unwrap();
        let report = scheduler.tick(1, Duration::ZERO);
        assert_eq!(report.ran, 0);
        assert!(report.deferred >= 1);
        assert_eq!(scheduler.tick(1, Duration::from_millis(50)).ran, 1);
    }

    #[test]
    fn timers_of_different_owners_keep_order() {
        let mut scheduler = scheduler();
        let order = Rc::new(RefCell::new(Vec::new()));
        for (owner, delay) in [("example.a", 30), ("example.b", 10), ("example.c", 20)] {
            let order = Rc::clone(&order);
            scheduler
                .schedule_after(owner, delay, move || {
                    order.borrow_mut().push(delay);
                    Ok(())
                })
                .unwrap();
        }
        scheduler.tick(100, Duration::from_millis(50));
        assert_eq!(*order.borrow(), vec![10, 20, 30]);
    }
}
