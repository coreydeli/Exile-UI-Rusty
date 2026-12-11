//! Timers: the replacement for AHK `SetTimer` (ADR-0010).
//!
//! A [`Timers`] is a min-heap of deadlines polled by the core loop on every 50 ms tick. Firing
//! produces `Event::Timer(TimerId)` for the owning feature. Timers never block and never run code
//! themselves.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::time::{Duration, Instant};

use crate::event::{FeatureId, TimerId};

/// Whether a timer fires once or periodically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// Fire once, then forget the timer (`SetTimer, fn, -ms`).
    Once,
    /// Fire every interval (`SetTimer, fn, ms`).
    Every(Duration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Slot {
    at: Instant,
    generation: u64,
    id: TimerId,
}

/// A set of pending timers.
#[derive(Debug, Default)]
pub struct Timers {
    heap: BinaryHeap<Reverse<Slot>>,
    /// Live timers and the generation of their current heap entry (older entries are stale).
    live: HashMap<TimerId, (Repeat, u64)>,
    generation: u64,
}

impl Timers {
    /// An empty timer set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedules `id` to fire every `interval`, first after one interval. Replaces an existing
    /// timer with the same id. Port of `SetTimer, label, <ms>`.
    pub fn every(&mut self, id: TimerId, interval: Duration) {
        self.schedule_at(id, Instant::now() + interval, Repeat::Every(interval));
    }

    /// Schedules `id` to fire once after `delay`. Replaces an existing timer with the same id.
    /// Port of `SetTimer, label, -<ms>`.
    pub fn once(&mut self, id: TimerId, delay: Duration) {
        self.schedule_at(id, Instant::now() + delay, Repeat::Once);
    }

    /// Like [`Timers::every`] with milliseconds (the AHK unit).
    pub fn every_ms(&mut self, id: TimerId, ms: u64) {
        self.every(id, Duration::from_millis(ms));
    }

    /// Like [`Timers::once`] with milliseconds (the AHK unit).
    pub fn once_ms(&mut self, id: TimerId, ms: u64) {
        self.once(id, Duration::from_millis(ms));
    }

    /// Schedules with an explicit first deadline (used by tests and by the core loop's clock).
    pub fn schedule_at(&mut self, id: TimerId, at: Instant, repeat: Repeat) {
        self.generation += 1;
        self.live.insert(id, (repeat, self.generation));
        self.heap.push(Reverse(Slot {
            at,
            generation: self.generation,
            id,
        }));
    }

    /// Stops a timer (`SetTimer, label, Off`). Returns `true` if it existed.
    pub fn cancel(&mut self, id: TimerId) -> bool {
        self.live.remove(&id).is_some()
    }

    /// Stops every timer owned by `owner`. Returns how many were stopped.
    pub fn cancel_all_of(&mut self, owner: FeatureId) -> usize {
        let before = self.live.len();
        self.live.retain(|id, _| id.owner != owner);
        before - self.live.len()
    }

    /// `true` if the timer is scheduled.
    pub fn is_active(&self, id: TimerId) -> bool {
        self.live.contains_key(&id)
    }

    /// Number of scheduled timers.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    /// `true` if no timer is scheduled.
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// The earliest pending deadline, if any.
    pub fn next_deadline(&mut self) -> Option<Instant> {
        self.drop_stale();
        self.heap.peek().map(|Reverse(s)| s.at)
    }

    /// Returns the ids of every timer due at `now`, in deadline order. Periodic timers are
    /// rescheduled for the next interval after `now` (missed intervals collapse into one firing);
    /// one-shot timers are removed.
    pub fn poll(&mut self, now: Instant) -> Vec<TimerId> {
        let mut fired = Vec::new();
        loop {
            self.drop_stale();
            let Some(Reverse(top)) = self.heap.peek().copied() else {
                break;
            };
            if top.at > now {
                break;
            }
            self.heap.pop();
            let Some(&(repeat, _)) = self.live.get(&top.id) else {
                continue;
            };
            fired.push(top.id);
            match repeat {
                Repeat::Once => {
                    self.live.remove(&top.id);
                }
                Repeat::Every(interval) => {
                    let mut next = top.at + interval;
                    while next <= now {
                        next += interval.max(Duration::from_millis(1));
                    }
                    self.schedule_at(top.id, next, repeat);
                }
            }
        }
        fired
    }

    fn drop_stale(&mut self) {
        while let Some(Reverse(top)) = self.heap.peek() {
            match self.live.get(&top.id) {
                Some(&(_, generation)) if generation == top.generation => break,
                _ => {
                    self.heap.pop();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: FeatureId = FeatureId("test");
    fn id(n: u32) -> TimerId {
        TimerId::new(F, n)
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn once_fires_exactly_once() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        t.schedule_at(id(1), t0 + ms(100), Repeat::Once);
        assert!(t.poll(t0 + ms(99)).is_empty());
        assert_eq!(t.poll(t0 + ms(100)), vec![id(1)]);
        assert!(t.poll(t0 + ms(1000)).is_empty());
        assert!(t.is_empty());
    }

    #[test]
    fn fires_in_deadline_order() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        t.schedule_at(id(3), t0 + ms(30), Repeat::Once);
        t.schedule_at(id(1), t0 + ms(10), Repeat::Once);
        t.schedule_at(id(2), t0 + ms(20), Repeat::Once);
        assert_eq!(t.next_deadline(), Some(t0 + ms(10)));
        assert_eq!(t.poll(t0 + ms(25)), vec![id(1), id(2)]);
        assert_eq!(t.poll(t0 + ms(30)), vec![id(3)]);
    }

    #[test]
    fn periodic_timer_repeats_and_collapses_missed_intervals() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        t.schedule_at(id(1), t0 + ms(100), Repeat::Every(ms(100)));
        assert_eq!(t.poll(t0 + ms(100)), vec![id(1)]);
        assert!(t.poll(t0 + ms(150)).is_empty());
        assert_eq!(t.poll(t0 + ms(200)), vec![id(1)]);
        // a long stall fires once, not once per missed interval
        assert_eq!(t.poll(t0 + ms(1000)), vec![id(1)]);
        assert!(t.poll(t0 + ms(1050)).is_empty());
        assert_eq!(t.next_deadline(), Some(t0 + ms(1100)));
        assert!(t.is_active(id(1)));
    }

    #[test]
    fn cancel_removes_timer() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        t.schedule_at(id(1), t0 + ms(10), Repeat::Every(ms(10)));
        assert!(t.cancel(id(1)));
        assert!(!t.cancel(id(1)));
        assert!(t.poll(t0 + ms(100)).is_empty());
        assert_eq!(t.next_deadline(), None);
    }

    #[test]
    fn rescheduling_replaces_the_old_timer() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        t.schedule_at(id(1), t0 + ms(10), Repeat::Once);
        t.schedule_at(id(1), t0 + ms(500), Repeat::Once);
        assert_eq!(t.len(), 1);
        assert!(t.poll(t0 + ms(100)).is_empty(), "old deadline must not fire");
        assert_eq!(t.poll(t0 + ms(500)), vec![id(1)]);
    }

    #[test]
    fn owners_keep_ids_apart() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        let a = TimerId::new(FeatureId("a"), 1);
        let b = TimerId::new(FeatureId("b"), 1);
        t.schedule_at(a, t0, Repeat::Once);
        t.schedule_at(b, t0, Repeat::Once);
        let mut fired = t.poll(t0);
        fired.sort();
        assert_eq!(fired, vec![a, b]);
    }

    #[test]
    fn cancel_all_of_only_touches_one_owner() {
        let mut t = Timers::new();
        let t0 = Instant::now();
        let a = FeatureId("a");
        let b = FeatureId("b");
        t.schedule_at(TimerId::new(a, 1), t0, Repeat::Once);
        t.schedule_at(TimerId::new(a, 2), t0, Repeat::Every(ms(5)));
        t.schedule_at(TimerId::new(b, 1), t0, Repeat::Once);
        assert_eq!(t.cancel_all_of(a), 2);
        assert_eq!(t.poll(t0 + ms(1)), vec![TimerId::new(b, 1)]);
    }

    #[test]
    fn relative_helpers_schedule_in_the_future() {
        let mut t = Timers::new();
        t.every_ms(id(1), 50);
        t.once_ms(id(2), 60_000);
        assert!(t.poll(Instant::now()).is_empty());
        assert_eq!(t.len(), 2);
        let far = Instant::now() + Duration::from_secs(120);
        let mut fired = t.poll(far);
        fired.sort();
        assert_eq!(fired, vec![id(1), id(2)]);
    }
}
