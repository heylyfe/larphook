//! A typed event bus.
//!
//! Guarantees:
//! - Delivery order is subscription ID order (registration order), never hash order.
//! - No lock is held while a callback runs, so a callback may subscribe or unsubscribe.
//! - A callback that panics or returns an error does not stop the other callbacks.
//! - A re-entrant dispatch is queued, never run inline, so ordering stays flat.
//! - The pending queue is bounded; overflow is reported, not ignored.

use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::validate_mod_id;
use serde_json::Value;

/// Framework-owned event names. Game events exist only where a host hook is
/// verified; the framework events below need no game access.
pub mod names {
    pub const FRAMEWORK_READY: &str = "framework.ready";
    pub const FRAMEWORK_SHUTDOWN: &str = "framework.shutdown";
    pub const LIFECYCLE_CHANGED: &str = "framework.lifecycle";
    pub const GAME_READY: &str = "game.ready";
    pub const WORLD_LOADED: &str = "world.loaded";
    pub const WORLD_UNLOADING: &str = "world.unloading";
    pub const FRAME_UPDATE: &str = "frame.update";
    pub const INPUT_PRESSED: &str = "input.pressed";
    pub const INPUT_RELEASED: &str = "input.released";
    pub const MOD_ENABLED: &str = "mod.enabled";
    pub const MOD_DISABLED: &str = "mod.disabled";
    pub const MOD_RELOADED: &str = "mod.reloaded";
    pub const MOD_ERROR: &str = "mod.error";
}

/// One event instance. Payloads are small JSON objects; game data never
/// crosses this boundary as a raw pointer.
#[derive(Debug, Clone)]
pub struct Event {
    pub name: Arc<str>,
    pub payload: Value,
}

impl Event {
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Self {
            name: name.into(),
            payload: Value::Object(Default::default()),
        }
    }

    pub fn with_payload(name: impl Into<Arc<str>>, payload: Value) -> Self {
        Self {
            name: name.into(),
            payload,
        }
    }
}

pub type EventCallback = Arc<dyn Fn(&Event) -> Result<(), String> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubscriptionHandle(u64);

impl SubscriptionHandle {
    pub fn raw(self) -> u64 {
        self.0
    }
}

struct Subscriber {
    handle: SubscriptionHandle,
    owner: String,
    event: String,
    callback: EventCallback,
    calls: u64,
    errors: u64,
    total_nanos: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriberStats {
    pub owner: String,
    pub event: String,
    pub calls: u64,
    pub errors: u64,
    pub total_nanos: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub delivered: usize,
    pub failed: usize,
    pub queued_reentrant: usize,
    pub elapsed: Duration,
}

struct Inner {
    subscribers: BTreeMap<u64, Subscriber>,
    next_handle: u64,
    dispatching: bool,
    pending: VecDeque<Event>,
    capacity: usize,
    dropped: u64,
}

/// The event bus. Cheap to share through `Arc`.
pub struct EventBus {
    inner: Mutex<Inner>,
    /// Mirrors `inner.dispatching` so a callback can test it without the lock.
    dispatching: AtomicBool,
}

impl EventBus {
    pub fn new(queue_capacity: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                subscribers: BTreeMap::new(),
                next_handle: 1,
                dispatching: false,
                pending: VecDeque::new(),
                capacity: queue_capacity.clamp(1, 4096),
                dropped: 0,
            }),
            dispatching: AtomicBool::new(false),
        }
    }

    /// Register a callback. `owner` must be a valid mod ID or `framework`.
    pub fn subscribe(
        &self,
        event: &str,
        owner: &str,
        callback: EventCallback,
    ) -> LarpResult<SubscriptionHandle> {
        if event.len() > 64 || event.is_empty() {
            return Err(LarpError::invalid("event name must be 1..=64 characters"));
        }
        if owner != "framework" {
            validate_mod_id(owner)?;
        }
        let mut inner = self.inner.lock().expect("event lock");
        let handle = SubscriptionHandle(inner.next_handle);
        inner.next_handle += 1;
        inner.subscribers.insert(
            handle.0,
            Subscriber {
                handle,
                owner: owner.to_owned(),
                event: event.to_owned(),
                callback,
                calls: 0,
                errors: 0,
                total_nanos: 0,
            },
        );
        Ok(handle)
    }

    pub fn unsubscribe(&self, handle: SubscriptionHandle) -> bool {
        self.inner
            .lock()
            .expect("event lock")
            .subscribers
            .remove(&handle.0)
            .is_some()
    }

    /// Remove every subscription of a mod. Called when a mod unloads.
    pub fn unsubscribe_owner(&self, owner: &str) -> usize {
        let mut inner = self.inner.lock().expect("event lock");
        let before = inner.subscribers.len();
        inner.subscribers.retain(|_, sub| sub.owner != owner);
        before - inner.subscribers.len()
    }

    pub fn subscriber_count(&self, event: Option<&str>) -> usize {
        let inner = self.inner.lock().expect("event lock");
        match event {
            Some(name) => inner
                .subscribers
                .values()
                .filter(|s| s.event == name)
                .count(),
            None => inner.subscribers.len(),
        }
    }

    pub fn stats(&self) -> Vec<SubscriberStats> {
        self.inner
            .lock()
            .expect("event lock")
            .subscribers
            .values()
            .map(|sub| SubscriberStats {
                owner: sub.owner.clone(),
                event: sub.event.clone(),
                calls: sub.calls,
                errors: sub.errors,
                total_nanos: sub.total_nanos,
            })
            .collect()
    }

    pub fn queue_len(&self) -> usize {
        self.inner.lock().expect("event lock").pending.len()
    }

    pub fn dropped(&self) -> u64 {
        self.inner.lock().expect("event lock").dropped
    }

    /// Deliver an event now. A re-entrant call from inside a callback is
    /// queued and drained by the outer dispatch.
    pub fn dispatch(&self, event: Event) -> LarpResult<DispatchReport> {
        if self.dispatching.load(Ordering::Acquire) {
            return self.queue_reentrant(event);
        }
        let started = Instant::now();
        let mut inner = self.inner.lock().expect("event lock");
        if inner.dispatching {
            drop(inner);
            return self.queue_reentrant(event);
        }
        inner.dispatching = true;
        self.dispatching.store(true, Ordering::Release);
        drop(inner);

        let mut report = self.deliver(&event);
        let mut queued = 0usize;

        loop {
            let next = {
                let mut inner = self.inner.lock().expect("event lock");
                inner.pending.pop_front()
            };
            let Some(next) = next else { break };
            queued += 1;
            let more = self.deliver(&next);
            report.delivered += more.delivered;
            report.failed += more.failed;
            if queued > 4096 {
                break;
            }
        }

        let mut inner = self.inner.lock().expect("event lock");
        inner.dispatching = false;
        self.dispatching.store(false, Ordering::Release);
        report.queued_reentrant = queued;
        report.elapsed = started.elapsed();
        Ok(report)
    }

    fn deliver(&self, event: &Event) -> DispatchReport {
        let targets: Vec<(u64, EventCallback)> = {
            let inner = self.inner.lock().expect("event lock");
            inner
                .subscribers
                .values()
                .filter(|sub| sub.event == event.name.as_ref())
                .map(|sub| (sub.handle.0, Arc::clone(&sub.callback)))
                .collect()
        };
        let mut report = DispatchReport::default();
        for (handle, callback) in targets {
            let started = Instant::now();
            let outcome = catch_unwind(AssertUnwindSafe(|| callback(event)));
            let elapsed = started.elapsed();
            let failed = !matches!(outcome, Ok(Ok(())));
            let mut inner = self.inner.lock().expect("event lock");
            if let Some(sub) = inner.subscribers.get_mut(&handle) {
                sub.calls += 1;
                sub.errors += u64::from(failed);
                sub.total_nanos = sub.total_nanos.saturating_add(elapsed.as_nanos() as u64);
            }
            if failed {
                report.failed += 1;
            } else {
                report.delivered += 1;
            }
        }
        report
    }

    fn queue_reentrant(&self, event: Event) -> LarpResult<DispatchReport> {
        let mut inner = self.inner.lock().expect("event lock");
        if inner.pending.len() >= inner.capacity {
            inner.dropped += 1;
            return Err(LarpError::new(
                ErrorCode::QueueFull,
                format!("event queue is full ({} events)", inner.capacity),
            ));
        }
        inner.pending.push_back(event);
        Ok(DispatchReport {
            queued_reentrant: 1,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    fn bus() -> EventBus {
        EventBus::new(4)
    }

    #[test]
    fn delivery_follows_subscription_order() {
        let bus = bus();
        let order = Arc::new(Mutex::new(Vec::new()));
        for index in 0..5 {
            let order = Arc::clone(&order);
            bus.subscribe(
                names::FRAMEWORK_READY,
                "example.mod",
                Arc::new(move |_| {
                    order.lock().unwrap().push(index);
                    Ok(())
                }),
            )
            .unwrap();
        }
        let report = bus.dispatch(Event::new(names::FRAMEWORK_READY)).unwrap();
        assert_eq!(report.delivered, 5);
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_panicking_callback_does_not_stop_the_others() {
        let bus = bus();
        let reached = Arc::new(AtomicUsize::new(0));
        bus.subscribe(names::MOD_ERROR, "example.a", Arc::new(|_| panic!("boom")))
            .unwrap();
        let counter = Arc::clone(&reached);
        bus.subscribe(
            names::MOD_ERROR,
            "example.b",
            Arc::new(move |_| {
                counter.fetch_add(1, AtomicOrdering::SeqCst);
                Ok(())
            }),
        )
        .unwrap();
        bus.subscribe(
            names::MOD_ERROR,
            "example.c",
            Arc::new(|_| Err("bad".to_owned())),
        )
        .unwrap();
        let report = bus.dispatch(Event::new(names::MOD_ERROR)).unwrap();
        assert_eq!(report.failed, 2);
        assert_eq!(report.delivered, 1);
        assert_eq!(reached.load(AtomicOrdering::SeqCst), 1);
        assert_eq!(bus.stats().iter().map(|s| s.errors).sum::<u64>(), 2);
    }

    #[test]
    fn unsubscribe_during_dispatch_affects_the_next_dispatch() {
        let bus = Arc::new(bus());
        let second_calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&second_calls);
        let second = bus
            .subscribe(
                names::FRAME_UPDATE,
                "example.b",
                Arc::new(move |_| {
                    counter.fetch_add(1, AtomicOrdering::SeqCst);
                    Ok(())
                }),
            )
            .unwrap();
        let bus_from_callback = Arc::clone(&bus);
        bus.subscribe(
            names::FRAME_UPDATE,
            "example.a",
            Arc::new(move |_| {
                // Removing a subscriber mid-dispatch is safe: the snapshot
                // for this dispatch still calls it once.
                bus_from_callback.unsubscribe(second);
                Ok(())
            }),
        )
        .unwrap();
        bus.dispatch(Event::new(names::FRAME_UPDATE)).unwrap();
        assert_eq!(second_calls.load(AtomicOrdering::SeqCst), 1);
        assert_eq!(bus.subscriber_count(Some(names::FRAME_UPDATE)), 1);
        bus.dispatch(Event::new(names::FRAME_UPDATE)).unwrap();
        assert_eq!(second_calls.load(AtomicOrdering::SeqCst), 1);
    }

    #[test]
    fn owner_cleanup_removes_every_subscription() {
        let bus = bus();
        bus.subscribe(names::FRAME_UPDATE, "example.a", Arc::new(|_| Ok(())))
            .unwrap();
        bus.subscribe(names::GAME_READY, "example.a", Arc::new(|_| Ok(())))
            .unwrap();
        bus.subscribe(names::FRAME_UPDATE, "example.b", Arc::new(|_| Ok(())))
            .unwrap();
        assert_eq!(bus.unsubscribe_owner("example.a"), 2);
        assert_eq!(bus.subscriber_count(None), 1);
    }

    #[test]
    fn reentrant_dispatch_is_queued_once_and_ordered() {
        let bus = Arc::new(bus());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let inner_bus = Arc::clone(&bus);
        let inner_seen = Arc::clone(&seen);
        let queued_seen = Arc::clone(&seen);
        bus.subscribe(
            names::FRAME_UPDATE,
            "example.a",
            Arc::new(move |_| {
                inner_seen.lock().unwrap().push("outer");
                inner_bus
                    .dispatch(Event::new(names::GAME_READY))
                    .expect("queue has room");
                Ok(())
            }),
        )
        .unwrap();
        bus.subscribe(
            names::GAME_READY,
            "example.a",
            Arc::new(move |_| {
                queued_seen.lock().unwrap().push("inner");
                Ok(())
            }),
        )
        .unwrap();
        let report = bus.dispatch(Event::new(names::FRAME_UPDATE)).unwrap();
        assert_eq!(report.queued_reentrant, 1);
        assert_eq!(report.delivered, 2);
        assert_eq!(*seen.lock().unwrap(), vec!["outer", "inner"]);
        assert_eq!(bus.queue_len(), 0);
    }

    #[test]
    fn a_full_queue_is_reported_not_ignored() {
        let bus = Arc::new(EventBus::new(1));
        let inner_bus = Arc::clone(&bus);
        bus.subscribe(
            names::FRAME_UPDATE,
            "example.a",
            Arc::new(move |_| {
                assert!(inner_bus.dispatch(Event::new(names::GAME_READY)).is_ok());
                let error = inner_bus
                    .dispatch(Event::new(names::GAME_READY))
                    .unwrap_err();
                assert_eq!(error.code, ErrorCode::QueueFull);
                Ok(())
            }),
        )
        .unwrap();
        bus.dispatch(Event::new(names::FRAME_UPDATE)).unwrap();
        assert_eq!(bus.dropped(), 1);
    }

    #[test]
    fn invalid_owner_is_refused() {
        let bus = bus();
        let error = bus
            .subscribe(names::FRAME_UPDATE, "../evil", Arc::new(|_| Ok(())))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn stats_record_calls_and_time() {
        let bus = bus();
        bus.subscribe(names::FRAME_UPDATE, "example.a", Arc::new(|_| Ok(())))
            .unwrap();
        bus.dispatch(Event::new(names::FRAME_UPDATE)).unwrap();
        let stats = bus.stats();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].calls, 1);
        assert_eq!(stats[0].errors, 0);
    }
}
