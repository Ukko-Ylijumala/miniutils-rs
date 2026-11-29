// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Text cut to fit, with an `…` where it was cut. Lengths are counted in
characters, which is what a plain terminal line or a log wants; a TUI
measuring wide characters has `minitui`'s versions of the same.

```
use miniutils::{ellipsize_end, ellipsize_start};

assert_eq!(ellipsize_end("a rather long name", 9), "a rather…");
assert_eq!(ellipsize_start("/srv/www/site/wp-content", 12), "…/wp-content");
```
*/

use std::borrow::Cow;

const ELLIPSIS: char = '…';

/**
`s` in at most `max` characters, cut at the end with a trailing `…`: a
name in a table cell. Borrowed when it already fits; empty when `max`
is 0.
*/
pub fn ellipsize_end(s: &str, max: usize) -> Cow<'_, str> {
    // one past the last character that may stay whole, when the text is longer than that
    let Some((cut, _)) = s.char_indices().nth(max) else {
        return Cow::Borrowed(s);
    };
    if max == 0 {
        return Cow::Borrowed("");
    }
    // the last of the `max` characters makes room for the ellipsis
    let keep: usize = s[..cut].char_indices().next_back().map_or(0, |(at, _)| at);
    let mut out = String::with_capacity(keep + ELLIPSIS.len_utf8());
    out.push_str(&s[..keep]);
    out.push(ELLIPSIS);
    Cow::Owned(out)
}

/**
`s` in at most `max` characters, cut at the start with a leading `…`,
so the most specific (rightmost) part stays: a path, a breadcrumb
trail. Borrowed when it already fits; empty when `max` is 0.
*/
pub fn ellipsize_start(s: &str, max: usize) -> Cow<'_, str> {
    // the start of the last `max` characters, when there are more than that before it
    let Some((tail, _)) = s.char_indices().rev().nth(max.saturating_sub(1)).filter(|(at, _)| *at > 0) else {
        return Cow::Borrowed(s);
    };
    if max == 0 {
        return Cow::Borrowed("");
    }
    // the first of those `max` characters makes room for the ellipsis
    let from: usize = tail + s[tail..].chars().next().map_or(0, char::len_utf8);
    let mut out = String::with_capacity(ELLIPSIS.len_utf8() + s.len() - from);
    out.push(ELLIPSIS);
    out.push_str(&s[from..]);
    Cow::Owned(out)
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_at_the_end() {
        for (s, max, wanted) in [
            ("hello", 5, "hello"),
            ("hello", 9, "hello"),
            ("hello", 4, "hel…"),
            ("hello", 2, "h…"),
            ("hello", 1, "…"),
            ("hello", 0, ""),
            ("", 0, ""),
            ("", 3, ""),
            ("päivää", 6, "päivää"),
            ("päivää", 4, "päi…"),
        ] {
            let got = ellipsize_end(s, max);
            assert_eq!(got, wanted, "{s:?} in {max}");
            assert!(got.chars().count() <= max);
        }
        assert!(matches!(ellipsize_end("fits", 4), Cow::Borrowed(_)));
    }

    #[test]
    fn cut_at_the_start() {
        for (s, max, wanted) in [
            ("hello", 5, "hello"),
            ("hello", 9, "hello"),
            ("hello", 4, "…llo"),
            ("hello", 2, "…o"),
            ("hello", 1, "…"),
            ("hello", 0, ""),
            ("", 0, ""),
            ("päivää", 6, "päivää"),
            ("päivää", 4, "…vää"),
        ] {
            let got = ellipsize_start(s, max);
            assert_eq!(got, wanted, "{s:?} in {max}");
            assert!(got.chars().count() <= max);
        }
        assert!(matches!(ellipsize_start("fits", 4), Cow::Borrowed(_)));
    }
}
