// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Rates of cumulative counters between successive reads.

A view that re-reads its counters now and then (packets, bytes, I/O
operations) wants them per second. [RateTracker] keeps the previous read
of each counter set under a key and gives the rates since: none on the
first read, the last ones again when two reads come too close together
to divide by, none after a gap too long to mean anything or when a
counter went backwards (it was reset, or the key names something new).

```
use std::time::{Duration, Instant};
use miniutils::RateTracker;

let mut rates: RateTracker<String> = RateTracker::new();
let t0 = Instant::now();
assert_eq!(rates.per_second("eth0", t0, &[1000, 10]), None);
let t1 = t0 + Duration::from_secs(2);
assert_eq!(rates.per_second("eth0", t1, &[5000, 14]), Some(vec![2000.0, 2.0]));
```
*/

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

/// Reads closer together than this repeat the last rates.
const MIN_GAP: Duration = Duration::from_millis(500);
/// A previous read older than this is too stale to make a rate from.
const MAX_GAP: Duration = Duration::from_secs(30);
/// Keys not read for this long are forgotten.
const FORGET_AFTER: Duration = Duration::from_secs(600);
/// How often the forgotten keys are swept out.
const PRUNE_EVERY: Duration = Duration::from_secs(10);

/// One counter set as last read, and the rates computed at that read.
#[derive(Debug, Clone)]
struct Sample {
    at: Instant,
    values: Vec<u64>,
    rates: Option<Vec<f64>>,
}

/**
The previous read of each counter set, by key; see the module docs.
The time of a read is given, not taken, so one `Instant::now()` serves
a whole refresh and tests need no clock.
*/
#[derive(Debug, Clone)]
pub struct RateTracker<K> {
    min_gap: Duration,
    max_gap: Duration,
    forget_after: Duration,
    samples: HashMap<K, Sample>,
    last_prune: Option<Instant>,
}

impl<K> Default for RateTracker<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> RateTracker<K> {
    /// Rates over gaps of half a second to 30 seconds; a key not read for ten minutes is forgotten.
    pub fn new() -> Self {
        Self {
            min_gap: MIN_GAP,
            max_gap: MAX_GAP,
            forget_after: FORGET_AFTER,
            samples: HashMap::new(),
            last_prune: None,
        }
    }

    /**
    Reads closer together than `gap` repeat the last rates and leave the
    previous read in place, so a burst of reads (a keypress redrawing a
    view) never divides by a sliver of time.
    */
    pub fn min_gap(mut self, gap: Duration) -> Self {
        self.min_gap = gap;
        self
    }

    /// A previous read older than `gap` gives no rate: the next one starts over.
    pub fn max_gap(mut self, gap: Duration) -> Self {
        self.max_gap = gap;
        self
    }

    /// A key not read for `age` is dropped, so keys that come and go do not pile up.
    pub fn forget_after(mut self, age: Duration) -> Self {
        self.forget_after = age;
        self
    }

    /// How many keys are remembered.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Forget every key.
    pub fn clear(&mut self) {
        self.samples.clear();
        self.last_prune = None;
    }
}

impl<K: Eq + Hash> RateTracker<K> {
    /**
    Per-second rates of the cumulative counters `values`, read at `now`,
    since the last read under `key`. [None] on the first read, after a
    gap past the longest allowed, when a counter went backwards or when
    the number of counters changed.
    */
    pub fn per_second<Q>(&mut self, key: &Q, now: Instant, values: &[u64]) -> Option<Vec<f64>>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ToOwned<Owned = K> + ?Sized,
    {
        // now and then, not on every call: a view of n keys calls this n times a refresh
        if self.last_prune.is_none_or(|at| now.saturating_duration_since(at) >= PRUNE_EVERY) {
            let forget_after: Duration = self.forget_after;
            self.samples.retain(|_, s| now.saturating_duration_since(s.at) < forget_after);
            self.last_prune = Some(now);
        }
        let Some(prev) = self.samples.get_mut(key) else {
            self.samples.insert(key.to_owned(), Sample { at: now, values: values.to_vec(), rates: None });
            return None;
        };
        let gap: Duration = now.saturating_duration_since(prev.at);
        if gap < self.min_gap {
            return prev.rates.clone();
        }
        let comparable: bool = gap <= self.max_gap
            && prev.values.len() == values.len()
            && prev.values.iter().zip(values).all(|(p, v)| v >= p);
        let rates: Option<Vec<f64>> = comparable.then(|| {
            let secs: f64 = gap.as_secs_f64();
            prev.values.iter().zip(values).map(|(p, v)| (v - p) as f64 / secs).collect()
        });
        *prev = Sample { at: now, values: values.to_vec(), rates: rates.clone() };
        rates
    }

    /// [per_second](RateTracker::per_second) for one counter.
    pub fn per_second_one<Q>(&mut self, key: &Q, now: Instant, value: u64) -> Option<f64>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ToOwned<Owned = K> + ?Sized,
    {
        self.per_second(key, now, &[value]).and_then(|rates| rates.first().copied())
    }

    /// Forget `key`: its next read is a first one.
    pub fn forget<Q>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.samples.remove(key);
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_come_from_the_previous_read() {
        let mut m: RateTracker<String> = RateTracker::new();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // the first read has nothing to compare with
        assert_eq!(m.per_second("k", at(0), &[100, 10]), None);
        // two seconds on: 400 and 4 more
        assert_eq!(m.per_second("k", at(2000), &[500, 14]), Some(vec![200.0, 2.0]));
        // a read right after repeats those rates instead of dividing by 0.1 s
        assert_eq!(m.per_second("k", at(2100), &[999, 99]), Some(vec![200.0, 2.0]));
        // a counter that went backwards was reset: start over
        assert_eq!(m.per_second("k", at(3000), &[5, 20]), None);
        assert_eq!(m.per_second("k", at(4000), &[15, 20]), Some(vec![10.0, 0.0]));
        // too long a gap is no rate either; keys are independent
        assert_eq!(m.per_second("k", at(40_000), &[25, 20]), None);
        assert_eq!(m.per_second("other", at(40_000), &[1]), None);
        // another number of counters is another thing under the key
        assert_eq!(m.per_second("k", at(41_000), &[26]), None);
        assert_eq!(m.per_second_one("k", at(42_000), 30), Some(4.0));
    }

    #[test]
    fn gaps_are_the_callers_and_old_keys_go() {
        let mut m: RateTracker<u32> = RateTracker::new()
            .min_gap(Duration::ZERO)
            .max_gap(Duration::from_secs(1))
            .forget_after(Duration::from_secs(60));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert_eq!(m.per_second_one(&1, at(0), 0), None);
        assert_eq!(m.per_second_one(&1, at(100), 5), Some(50.0));
        assert_eq!(m.per_second_one(&1, at(1200), 9), None);
        assert_eq!(m.per_second_one(&2, at(1200), 0), None);
        assert_eq!(m.len(), 2);
        // key 1 is read again, key 2 never: only it is forgotten
        assert_eq!(m.per_second_one(&1, at(50_000), 9), None);
        assert_eq!(m.per_second_one(&1, at(70_000), 9), None);
        assert_eq!(m.len(), 1);
        m.forget(&1);
        assert!(m.is_empty());
    }
}
