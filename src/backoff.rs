// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
How long to wait before trying again: a delay that doubles with each
failure up to a ceiling, and starts small again once something worked
for long enough to count.

```
use std::time::Duration;
use miniutils::Backoff;

let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60))
    .stable_after(Duration::from_secs(30));
assert_eq!(backoff.next_delay(), Duration::from_secs(1));
assert_eq!(backoff.next_delay(), Duration::from_secs(2));
// a session that lived a minute: the next failure waits a second again
assert_eq!(backoff.next_after(Duration::from_secs(60)), Duration::from_secs(1));
```

With [jitter](Backoff::jitter) each delay is off by a random part of
itself, so a fleet that lost one server does not come back in step.
*/

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// How many bits of a `f64` are its fraction: a random number of that many bits is uniform in `[0, 1)`.
const F64_FRACTION_BITS: u32 = 53;

/// The delay before the next attempt; see the module docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backoff {
    min: Duration,
    max: Duration,
    stable: Option<Duration>,
    jitter: f64,
    current: Duration,
}

impl Backoff {
    /// Delays from `min`, doubling up to `max`; no jitter, and only [reset](Backoff::reset) starts over.
    pub const fn new(min: Duration, max: Duration) -> Self {
        Self { min, max, stable: None, jitter: 0.0, current: min }
    }

    /**
    A session that lived at least `lived` starts the delays over (see
    [next_after](Backoff::next_after) and
    [session_ended](Backoff::session_ended)). One that is accepted and
    dropped right away, over and over, backs off like one that never
    connects.
    */
    pub const fn stable_after(mut self, lived: Duration) -> Self {
        self.stable = Some(lived);
        self
    }

    /**
    Each delay is off by up to `fraction` of itself, either way: `0.25`
    gives 0.75 to 1.25 times the delay. Clamped to `0.0..=1.0`.
    */
    pub const fn jitter(mut self, fraction: f64) -> Self {
        self.jitter = fraction.clamp(0.0, 1.0);
        self
    }

    /// The delay the next wait starts from, before jitter: what a log line names.
    pub const fn current(&self) -> Duration {
        self.current
    }

    /// Start small again on the next failure.
    pub fn reset(&mut self) {
        self.current = self.min;
    }

    /// The delay to wait now; the one after it is twice as long, up to the ceiling.
    pub fn next_delay(&mut self) -> Duration {
        match self.jitter > 0.0 {
            true => self.next_delay_with(random_unit()),
            false => self.next_delay_with(0.5),
        }
    }

    /**
    [next_delay](Backoff::next_delay) with the randomness given: `unit`
    in `0.0..1.0`, where 0.5 is no jitter at all. For a caller with a
    random source of its own, and for tests.
    */
    pub fn next_delay_with(&mut self, unit: f64) -> Duration {
        let delay: Duration = self.current;
        self.current = self.current.saturating_mul(2).min(self.max);
        if self.jitter == 0.0 {
            return delay;
        }
        let factor: f64 = 1.0 + self.jitter * (2.0 * unit.clamp(0.0, 1.0) - 1.0);
        // a delay too long for the arithmetic is as long as a delay gets
        Duration::try_from_secs_f64(delay.as_secs_f64() * factor).unwrap_or(Duration::MAX)
    }

    /**
    A session ended after `lived`, or never got as far as being one
    ([None]): one that outlived [stable_after](Backoff::stable_after)
    starts the delays over.
    */
    pub fn session_ended(&mut self, lived: Option<Duration>) {
        if let (Some(lived), Some(stable)) = (lived, self.stable) {
            if lived >= stable {
                self.reset();
            }
        }
    }

    /// [session_ended](Backoff::session_ended) and [next_delay](Backoff::next_delay) in one: the wait after a session that lived `lived`.
    pub fn next_after(&mut self, lived: Duration) -> Duration {
        self.session_ended(Some(lived));
        self.next_delay()
    }
}

/// A random number in `[0, 1)`, from the keys std seeds its hash maps with.
fn random_unit() -> f64 {
    let bits: u64 = RandomState::new().build_hasher().finish();
    (bits >> (u64::BITS - F64_FRACTION_BITS)) as f64 / (1u64 << F64_FRACTION_BITS) as f64
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    #[test]
    fn doubles_caps_and_resets() {
        let mut b = Backoff::new(SEC, SEC * 5);
        assert_eq!(b.current(), SEC);
        assert_eq!(b.next_delay(), SEC);
        assert_eq!(b.next_delay(), SEC * 2);
        assert_eq!(b.next_delay(), SEC * 4);
        assert_eq!(b.next_delay(), SEC * 5);
        assert_eq!(b.next_delay(), SEC * 5);
        b.reset();
        assert_eq!(b.next_delay(), SEC);
        // a ceiling that cannot be doubled
        let mut huge = Backoff::new(Duration::MAX, Duration::MAX);
        assert_eq!(huge.next_delay(), Duration::MAX);
        assert_eq!(huge.current(), Duration::MAX);
        assert_eq!(huge.jitter(1.0).next_delay_with(1.0), Duration::MAX);
    }

    #[test]
    fn only_a_session_that_lasted_starts_over() {
        let mut b = Backoff::new(SEC, SEC * 60).stable_after(SEC * 10);
        assert_eq!(b.next_delay(), SEC);
        b.session_ended(None);
        assert_eq!(b.next_delay(), SEC * 2);
        b.session_ended(Some(SEC * 9));
        assert_eq!(b.next_delay(), SEC * 4);
        assert_eq!(b.next_after(SEC * 10), SEC);
        assert_eq!(b.next_after(SEC), SEC * 2);
        // without stable_after no session does
        let mut never = Backoff::new(SEC, SEC * 60);
        never.next_delay();
        assert_eq!(never.next_after(SEC * 3600), SEC * 2);
    }

    #[test]
    fn jitter_stays_within_its_fraction() {
        let mut b = Backoff::new(SEC * 4, SEC * 4).jitter(0.25);
        assert_eq!(b.next_delay_with(0.0), SEC * 3);
        assert_eq!(b.next_delay_with(0.5), SEC * 4);
        assert_eq!(b.next_delay_with(1.0), SEC * 5);
        // out of range is clamped, as is the fraction
        assert_eq!(b.next_delay_with(7.0), SEC * 5);
        assert_eq!(Backoff::new(SEC, SEC).jitter(9.0).next_delay_with(0.0), Duration::ZERO);
        let mut seen_other = false;
        for _ in 0..200 {
            let d: Duration = b.next_delay();
            assert!(d >= SEC * 3 && d <= SEC * 5, "{d:?}");
            seen_other |= d != SEC * 4;
        }
        assert!(seen_other, "200 delays with jitter, all exact");
        for _ in 0..1000 {
            let unit: f64 = random_unit();
            assert!((0.0..1.0).contains(&unit));
        }
    }
}
