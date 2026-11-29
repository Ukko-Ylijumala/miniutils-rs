// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Whole numbers with their digits in groups of three: `1,234,567`.

```
use miniutils::{commas, group_digits};

assert_eq!(commas(1_234_567), "1,234,567");
assert_eq!(group_digits(-1_234_567, " "), "-1 234 567");
```
*/

/// How many digits make a group.
const GROUP: usize = 3;

/// `n` with a comma between each three digits: `1,234,567`.
pub fn commas(n: u64) -> String {
    group_digits(n, ",")
}

/**
`n` with `sep` between each three digits, counted from the right; a
negative number keeps its sign in front. `sep` is a comma, a space, a
narrow no-break space (`"\u{202f}"`), an apostrophe.
*/
pub fn group_digits(n: impl Into<i128>, sep: &str) -> String {
    let n: i128 = n.into();
    let digits: String = n.unsigned_abs().to_string();
    let groups: usize = (digits.len() - 1) / GROUP;
    let mut out = String::with_capacity(digits.len() + groups * sep.len() + 1);
    if n < 0 {
        out.push('-');
    }
    // the first group is what is left over, one to three digits
    let head: usize = digits.len() - groups * GROUP;
    out.push_str(&digits[..head]);
    for group in digits.as_bytes()[head..].chunks(GROUP) {
        out.push_str(sep);
        // ASCII digits
        out.extend(group.iter().map(|&b| b as char));
    }
    out
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_of_three() {
        for (n, wanted) in [
            (0u64, "0"),
            (7, "7"),
            (999, "999"),
            (1000, "1,000"),
            (12_345, "12,345"),
            (123_456, "123,456"),
            (1_234_567, "1,234,567"),
            (u64::MAX, "18,446,744,073,709,551,615"),
        ] {
            assert_eq!(commas(n), wanted);
        }
    }

    #[test]
    fn signs_and_separators() {
        assert_eq!(group_digits(-1, ","), "-1");
        assert_eq!(group_digits(-999, ","), "-999");
        assert_eq!(group_digits(-1000, ","), "-1,000");
        assert_eq!(group_digits(i64::MIN, ","), "-9,223,372,036,854,775,808");
        assert_eq!(group_digits(1_234_567u32, "\u{202f}"), "1\u{202f}234\u{202f}567");
        assert_eq!(group_digits(1_234_567i32, ""), "1234567");
        assert_eq!(group_digits(i128::MIN, "'").matches('\'').count(), 12);
    }
}
