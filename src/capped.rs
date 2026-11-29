// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
The last so many of something: a queue that drops its oldest item when
a new one would make it longer than its cap. A chart's history, the
recent lines of a log, the last samples a rate is made of.

```
use miniutils::Capped;

let mut last: Capped<u32> = Capped::new(3);
last.extend([1, 2, 3, 4, 5]);
assert_eq!(last.iter().copied().collect::<Vec<_>>(), [3, 4, 5]);
assert_eq!(last.push(6), Some(3));
assert_eq!(last.back(), Some(&6));
```

It reads as the [VecDeque] it holds (`len`, `iter`, `front`, `back`,
indexing, `range`); it is changed only through its own methods, so it
is never longer than its cap.
*/

use std::collections::vec_deque::{IntoIter, Iter};
use std::collections::VecDeque;
use std::ops::Deref;

/// A queue of at most `cap` items, oldest first; see the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capped<T> {
    items: VecDeque<T>,
    cap: usize,
}

impl<T> Capped<T> {
    /// Room for `cap` items, allocated as they come. With a cap of 0 nothing is ever kept.
    pub const fn new(cap: usize) -> Self {
        Self { items: VecDeque::new(), cap }
    }

    /// As [new](Capped::new), the room for all `cap` items allocated now.
    pub fn with_capacity(cap: usize) -> Self {
        Self { items: VecDeque::with_capacity(cap), cap }
    }

    /// The most items kept.
    pub const fn cap(&self) -> usize {
        self.cap
    }

    /// Whether the next [push](Capped::push) drops an item.
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.cap
    }

    /// Add `item` as the newest; the oldest is dropped and returned when that made one too many.
    pub fn push(&mut self, item: T) -> Option<T> {
        if self.cap == 0 {
            return Some(item);
        }
        let dropped: Option<T> = match self.is_full() {
            true => self.items.pop_front(),
            false => None,
        };
        self.items.push_back(item);
        dropped
    }

    /// Take the oldest item out.
    pub fn pop_front(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    /// Take the newest item out.
    pub fn pop_back(&mut self) -> Option<T> {
        self.items.pop_back()
    }

    /// The newest item, to change in place: a bucket still being filled.
    pub fn back_mut(&mut self) -> Option<&mut T> {
        self.items.back_mut()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Keep at most `cap` items from now on, the oldest dropped if there are more.
    pub fn set_cap(&mut self, cap: usize) {
        self.cap = cap;
        let over: usize = self.items.len().saturating_sub(cap);
        self.items.drain(..over);
    }

    /// The queue itself, oldest first.
    pub fn into_inner(self) -> VecDeque<T> {
        self.items
    }
}

impl<T> Deref for Capped<T> {
    type Target = VecDeque<T>;

    fn deref(&self) -> &VecDeque<T> {
        &self.items
    }
}

impl<T> Extend<T> for Capped<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for item in iter {
            self.push(item);
        }
    }
}

impl<T> IntoIterator for Capped<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    fn into_iter(self) -> IntoIter<T> {
        self.items.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Capped<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Iter<'a, T> {
        self.items.iter()
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_goes() {
        let mut c: Capped<u32> = Capped::new(3);
        assert!(c.is_empty() && !c.is_full());
        assert_eq!(c.push(1), None);
        assert_eq!(c.push(2), None);
        assert_eq!(c.push(3), None);
        assert!(c.is_full());
        assert_eq!(c.push(4), Some(1));
        assert_eq!(c.push(5), Some(2));
        assert_eq!((c.len(), c.cap()), (3, 3));
        assert_eq!((c.front(), c.back(), c[1]), (Some(&3), Some(&5), 4));
        assert_eq!((&c).into_iter().sum::<u32>(), 12);

        *c.back_mut().unwrap() += 10;
        assert_eq!(c.pop_back(), Some(15));
        assert_eq!(c.pop_front(), Some(3));
        assert_eq!(c.into_inner(), [4]);
    }

    #[test]
    fn caps_changed_and_none() {
        let mut c: Capped<u32> = Capped::with_capacity(5);
        c.extend(0..10);
        assert_eq!(c.iter().copied().collect::<Vec<_>>(), [5, 6, 7, 8, 9]);
        c.set_cap(2);
        assert_eq!(c.iter().copied().collect::<Vec<_>>(), [8, 9]);
        c.set_cap(4);
        c.extend([10, 11, 12]);
        assert_eq!(c.clone().into_iter().collect::<Vec<_>>(), [9, 10, 11, 12]);
        c.clear();
        assert!(c.is_empty());

        let mut none: Capped<u32> = Capped::new(0);
        assert_eq!(none.push(1), Some(1));
        assert!(none.is_empty() && none.is_full());
    }
}
