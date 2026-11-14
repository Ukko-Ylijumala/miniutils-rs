// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Numbers for people, both ways: a value scaled to a unit prefix and printed
(`1536` as `1.5 KiB`), and such a text read back (`1.5 KiB` as `1536`).

[Humanize] is one layout: the base (1000 or 1024), the label of each step,
what stands between the number and its label, how many digits are shown.
It is built in a `const`, so an application names each of its layouts once:

```
use miniutils::{Digits, Humanize};

const RATE: Humanize = Humanize::BYTES_SI.suffix("/s");
const PPS: Humanize = Humanize::COUNT.labels(&["", "K", "M", "G"]).digits(Digits::Fixed(1));

assert_eq!(RATE.format(1500.0), "1.5 kB/s");
assert_eq!(PPS.format(8_400_000.0), "8.4M");
assert_eq!(PPS.parse("8.4M"), Ok(8_400_000.0));
```
*/

use std::fmt::{self, Display, Formatter, Write};

/// `B`, `KiB`, `MiB`, …: bytes in steps of 1024.
const IEC_BYTES: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];
/// `B`, `kB`, `MB`, …: bytes in steps of 1000.
const SI_BYTES: &[&str] = &["B", "kB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
/// `B`, `K`, `M`, …: bytes as `zfs` and `ls -h` write them.
const SHORT_BYTES: &[&str] = &["B", "K", "M", "G", "T", "P", "E", "Z", "Y"];
/// Nothing, `k`, `M`, …: things counted.
const SI_COUNT: &[&str] = &["", "k", "M", "G", "T", "P", "E", "Z", "Y"];

/// What is shown for a value that is not a number, unless [Humanize::invalid] says otherwise.
const INVALID: &str = "-";

static ERR_EMPTY: &str = "no number";
static ERR_NOT_FINITE: &str = "number must be finite";
static ERR_NEGATIVE: &str = "number must not be negative";
static ERR_TOO_LARGE_64: &str = "number too large to fit in a u64";

/* ######################################################################### */

/// The step from one label to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Base {
    /// 1000: SI prefixes, network rates, things counted.
    Decimal,
    /// 1024: memory and file sizes.
    Binary,
}

impl Base {
    /// The step as a number: 1000 or 1024.
    pub const fn step(self) -> f64 {
        match self {
            Base::Decimal => 1000.0,
            Base::Binary => 1024.0,
        }
    }

    /// The step as an integer, for arithmetic that has to stay exact.
    const fn step_int(self) -> u128 {
        match self {
            Base::Decimal => 1000,
            Base::Binary => 1024,
        }
    }
}

/// How many digits of a number are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Digits {
    /// This many after the decimal point: `Fixed(1)` is `1.5`, `12.0`, `850.0`.
    Fixed(u8),
    /**
    This many in all, the integer part counted as at least one and never
    cut: `Significant(3)` is `0.25`, `1.27`, `12.7`, `127`, `1270`. Where
    rounding would add a digit the decimals give way, so `9.996` is `10.0`
    and not `10.00`.
    */
    Significant(u8),
}

impl Digits {
    /// The digits after the decimal point that `x` (not negative) is shown with.
    fn decimals(self, x: f64) -> usize {
        match self {
            Digits::Fixed(n) => n as usize,
            Digits::Significant(n) => {
                let mut int: u8 = 1;
                let mut limit: f64 = 10.0;
                // a value that rounds up to `limit` has the digits of `limit`
                while int < n && x >= limit - half_step((n - int) as usize) {
                    int += 1;
                    limit *= 10.0;
                }
                n.saturating_sub(int) as usize
            }
        }
    }
}

/// Half of the last digit shown with `decimals` of them: from here up, a number rounds up.
fn half_step(decimals: usize) -> f64 {
    0.5 * 10f64.powi(-(decimals.min(i32::MAX as usize) as i32))
}

/* ######################################################################### */

/**
One way of writing numbers with a unit prefix, and of reading them back.

A value is divided by the [Base] until it is below one step, or the labels
run out, and is printed with the label of that step. A value that would
round up to a whole step is given the next label instead: `1023.96` bytes
are `1.0 KiB`, never `1024.0 B`. Past the last label the number just grows
(`2048 YiB`).

The presets ([BYTES_IEC](Self::BYTES_IEC), [BYTES_SI](Self::BYTES_SI),
[BYTES_SHORT](Self::BYTES_SHORT), [COUNT](Self::COUNT)) are starting points:
every method that changes one is `const` and returns the changed copy.

```
use miniutils::{Digits, Humanize};

assert_eq!(Humanize::BYTES_IEC.format(1536.0), "1.5 KiB");
assert_eq!(Humanize::BYTES_SI.format(999.0), "999 B");
assert_eq!(Humanize::BYTES_SHORT.format(1.27 * 1024f64.powi(4)), "1.27T");
assert_eq!(Humanize::COUNT.format(12_345.0), "12.3k");
assert_eq!(Humanize::COUNT.suffix("/s").format(0.25), "0.25/s");

assert_eq!(Humanize::BYTES_IEC.parse_u64("64k"), Ok(65536));
assert_eq!(Humanize::BYTES_SI.parse_u64("1.5 MB"), Ok(1_500_000));
assert_eq!(Humanize::COUNT.parse("50k"), Ok(50_000.0));
```
*/
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Humanize {
    base: Base,
    labels: &'static [&'static str],
    sep: &'static str,
    suffix: &'static str,
    digits: Digits,
    unscaled: Digits,
    trim: bool,
    invalid: &'static str,
}

impl Humanize {
    /// Bytes in steps of 1024 with their IEC names: `999 B`, `1.4 KiB`, `2.0 MiB`.
    pub const BYTES_IEC: Humanize = Humanize::new(Base::Binary, IEC_BYTES);

    /// Bytes in steps of 1000, as network rates and disk vendors count: `20 B`, `1.5 kB`, `2.0 MB`.
    pub const BYTES_SI: Humanize = Humanize::new(Base::Decimal, SI_BYTES);

    /// Bytes in steps of 1024, three digits and one letter, as `zfs` prints them: `512B`, `1.27T`.
    pub const BYTES_SHORT: Humanize = Humanize::new(Base::Binary, SHORT_BYTES)
        .sep("")
        .digits(Digits::Significant(3));

    /**
    Things counted, in steps of 1000: `7`, `0.25`, `947`, `1.5k`, `12.3k`,
    `211M`. Three digits, without trailing zeros.
    */
    pub const COUNT: Humanize = Humanize::new(Base::Decimal, SI_COUNT)
        .sep("")
        .digits(Digits::Significant(3))
        .unscaled(Digits::Significant(3))
        .trim(true);

    /**
    A layout from its base and the label of each step, the first one being
    the label of a value that was not divided at all (it may be empty).

    As it comes: a space between number and label, one decimal on a scaled
    value and none on an unscaled one (`999 B`, `1.5 KiB`), trailing zeros
    kept, `-` for a value that is not a number.
    */
    pub const fn new(base: Base, labels: &'static [&'static str]) -> Self {
        Self {
            base,
            labels,
            sep: " ",
            suffix: "",
            digits: Digits::Fixed(1),
            unscaled: Digits::Fixed(0),
            trim: false,
            invalid: INVALID,
        }
    }

    /// The step from one label to the next.
    #[must_use]
    pub const fn base(mut self, base: Base) -> Self {
        self.base = base;
        self
    }

    /// The label of each step, the first one for a value that was not divided.
    #[must_use]
    pub const fn labels(mut self, labels: &'static [&'static str]) -> Self {
        self.labels = labels;
        self
    }

    /// What stands between the number and its label: a space, or nothing.
    /// Left out where neither a label nor a suffix follows.
    #[must_use]
    pub const fn sep(mut self, sep: &'static str) -> Self {
        self.sep = sep;
        self
    }

    /// What follows every label, e.g. `/s` for a rate.
    #[must_use]
    pub const fn suffix(mut self, suffix: &'static str) -> Self {
        self.suffix = suffix;
        self
    }

    /// The digits of a value that was divided at least once (`1.5 KiB`).
    #[must_use]
    pub const fn digits(mut self, digits: Digits) -> Self {
        self.digits = digits;
        self
    }

    /**
    The digits of a value below the first step, which is printed as it is
    (`999 B`). Whole things (bytes, packets) want `Fixed(0)`; a rate or an
    average, which may be `0.25`, wants what [digits](Self::digits) has.
    */
    #[must_use]
    pub const fn unscaled(mut self, digits: Digits) -> Self {
        self.unscaled = digits;
        self
    }

    /// Whether trailing zeros after the decimal point are left out: `2` for `2.0`, `1.5` for `1.50`.
    #[must_use]
    pub const fn trim(mut self, trim: bool) -> Self {
        self.trim = trim;
        self
    }

    /// What is shown for NaN and the infinities.
    #[must_use]
    pub const fn invalid(mut self, invalid: &'static str) -> Self {
        self.invalid = invalid;
        self
    }

    /* ===== number to text ===== */

    /// `v` as text. An integer is given as `n as f64`.
    pub fn format(&self, v: f64) -> String {
        let mut out = String::new();
        // writing into a String cannot fail
        let _ = self.write(v, &mut out);
        out
    }

    /**
    `v` as something to print, for `format!("{}", …)` and `write!` without
    a `String` in between. A width and an alignment are honoured, so a
    column of them lines up:

    ```
    use miniutils::Humanize;
    assert_eq!(format!("{:>8}", Humanize::COUNT.display(8_400_000.0)), "    8.4M");
    ```
    */
    pub fn display(&self, v: f64) -> Humanized {
        Humanized { how: *self, value: v }
    }

    /// The digits `x` (not negative) is shown with at step `idx`.
    fn decimals_at(&self, idx: usize, x: f64) -> usize {
        match idx {
            0 => self.unscaled.decimals(x),
            _ => self.digits.decimals(x),
        }
    }

    fn write(&self, v: f64, out: &mut impl Write) -> fmt::Result {
        if !v.is_finite() {
            return out.write_str(self.invalid);
        }
        let step: f64 = self.base.step();
        let last: usize = self.labels.len().saturating_sub(1);
        let mut x: f64 = v.abs();
        let mut idx: usize = 0;

        /*
        The label is the first one under which the number, as it will be
        rounded, stays below a whole step: with one decimal anything from
        1023.95 up would print as "1024.0", which is "1.0" of the next
        label. Each division also shrinks whatever error the earlier ones
        left, so the looped divisions cost nothing that shows.
        */
        let decimals: usize = loop {
            let decimals = self.decimals_at(idx, x);
            if idx >= last || x < step - half_step(decimals) {
                break decimals;
            }
            x /= step;
            idx += 1;
        };

        let mut num: String = format!("{x:.decimals$}");
        if self.trim && num.contains('.') {
            num.truncate(num.trim_end_matches('0').trim_end_matches('.').len());
        }
        // the sign of what is printed: "-0" and "-0.0" say nothing
        if v < 0.0 && num.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            out.write_char('-')?;
        }
        out.write_str(&num)?;

        let label: &str = self.labels.get(idx).copied().unwrap_or("");
        if !(label.is_empty() && self.suffix.is_empty()) {
            out.write_str(self.sep)?;
        }
        out.write_str(label)?;
        out.write_str(self.suffix)
    }

    /* ===== text to number ===== */

    /**
    The number a text stands for: what [format](Self::format) wrote, or what
    someone typed. `1.5 KiB` under [BYTES_IEC](Self::BYTES_IEC) is `1536.0`.

    The number may have a sign, a fraction and an exponent (`1e3k`). The
    label may be written loosely:
    - in any case (`kib`, `KIB`), with or without spaces around it
    - without the unit, or as its first letter alone: `1.5 Ki`, `1.5k`
    - with the unit when the prefix has more to it: `1.5 kB` is read as
      `KiB` under `BYTES_IEC`, the layout's own base deciding what a `k` is
    - with or without the [suffix](Self::suffix): `1.5 kB/s`, `1.5 kB`

    No label means the value was not scaled. A letter that could be an
    exponent or a label is a label: `5E` is five exa, `5e3` five thousand.

    # Errors
    * no number, or one that does not parse
    * a label this layout does not have
    * a number that is not finite, or does not fit an `f64` once scaled

    ```
    use miniutils::Humanize;
    assert_eq!(Humanize::BYTES_IEC.parse("1.5 KiB"), Ok(1536.0));
    assert_eq!(Humanize::BYTES_SI.parse("1.5kb"), Ok(1500.0));
    assert_eq!(Humanize::COUNT.suffix("/s").parse("2.5 M/s"), Ok(2_500_000.0));
    assert!(Humanize::COUNT.parse("5 parsecs").is_err());
    ```
    */
    pub fn parse(&self, text: &str) -> Result<f64, String> {
        let (num, idx) = self.split(text)?;
        let value: f64 = num.parse::<f64>().map_err(|_| format!("invalid number: '{num}'"))?;
        let scaled: f64 = value * self.base.step().powi(idx as i32);
        if !scaled.is_finite() {
            return Err(ERR_NOT_FINITE.to_string());
        }
        Ok(scaled)
    }

    /**
    [parse](Self::parse) for a size or a count that has to be a whole,
    non-negative number: an option's value, a limit in a config file.

    An integer with a label stays exact (`16E` under `BYTES_SHORT` would be
    2^64, and is refused rather than rounded); a fraction is cut off
    (`1.1k` is `1126` under a binary base).

    # Errors
    As [parse](Self::parse), and for a negative number or one past `u64::MAX`.

    ```
    use miniutils::Humanize;
    assert_eq!(Humanize::BYTES_IEC.parse_u64("64k"), Ok(65536));
    assert_eq!(Humanize::COUNT.parse_u64("2.5M"), Ok(2_500_000));
    assert!(Humanize::COUNT.parse_u64("-1").is_err());
    ```
    */
    pub fn parse_u64(&self, text: &str) -> Result<u64, String> {
        let (num, idx) = self.split(text)?;

        // integers stay exact, only fractions and exponents go through f64
        if let Ok(int) = num.parse::<u64>() {
            return u32::try_from(idx)
                .ok()
                .and_then(|exp| self.base.step_int().checked_pow(exp))
                .and_then(|mul| mul.checked_mul(u128::from(int)))
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(|| ERR_TOO_LARGE_64.to_string());
        }

        let value: f64 = num.parse::<f64>().map_err(|_| format!("invalid number: '{num}'"))?;
        if !value.is_finite() {
            return Err(ERR_NOT_FINITE.to_string());
        }
        if value < 0.0 {
            return Err(ERR_NEGATIVE.to_string());
        }
        let scaled: f64 = value * self.base.step().powi(idx as i32);
        // u64::MAX rounds up to 2^64 as f64, the first value that no longer fits
        if scaled >= u64::MAX as f64 {
            return Err(ERR_TOO_LARGE_64.to_string());
        }
        Ok(scaled as u64)
    }

    /// A text as its number part and the step its label names.
    fn split<'t>(&self, text: &'t str) -> Result<(&'t str, usize), String> {
        let text: &str = text.trim();
        let text: &str = strip_suffix_ignore_case(text, self.suffix).unwrap_or(text).trim_end();

        // the number ends at its last digit or point, so "5E" is 5 with the
        // label E, and "1e3k" is 1e3 with the label k
        let num_len: usize = text
            .rfind(|c: char| c.is_ascii_digit() || c == '.')
            .map_or(0, |at| at + 1);
        let (num, label) = text.split_at(num_len);
        let (num, label) = (num.trim_end(), label.trim_start());
        if num.is_empty() {
            return Err(ERR_EMPTY.to_string());
        }
        match self.step_of(label) {
            Some(idx) => Ok((num, idx)),
            None => Err(format!("unknown unit: '{label}'")),
        }
    }

    /// The step a label names, written as loosely as [parse](Self::parse) allows.
    fn step_of(&self, label: &str) -> Option<usize> {
        if label.is_empty() {
            return Some(0);
        }
        if let Some(idx) = self.labels.iter().position(|l| l.eq_ignore_ascii_case(label)) {
            return Some(idx);
        }

        /*
        Not a label as it is written here. What is left once the unit (the
        first label, the one all the others end with) is taken off both
        sides is the prefix: "k" of "kB" is the "Ki" of "KiB", by its first
        letter. An unscaled value has no prefix, so the first label never
        matches this way.
        */
        let unit: &str = self.labels.first().copied().unwrap_or("");
        let prefix: &str = strip_unit(label, unit);
        self.labels.iter().skip(1).position(|l| {
            let own: &str = strip_unit(l, unit);
            own.eq_ignore_ascii_case(prefix)
                || own.chars().next().is_some_and(|first| {
                    let mut given = prefix.chars();
                    given.next().is_some_and(|c| c.eq_ignore_ascii_case(&first))
                        && given.next().is_none()
                })
        })
        .map(|idx| idx + 1)
    }
}

/// `s` without `suffix` at its end, whatever the case of either; `None` if it does not end so.
fn strip_suffix_ignore_case<'s>(s: &'s str, suffix: &str) -> Option<&'s str> {
    let at: usize = s.len().checked_sub(suffix.len())?;
    // `get`: a suffix length that lands inside a character is no match
    s.get(at..)
        .filter(|tail| tail.eq_ignore_ascii_case(suffix))
        .map(|_| &s[..at])
}

/// A label without the unit at its end, when something is left of it; the label as it is otherwise.
fn strip_unit<'s>(label: &'s str, unit: &str) -> &'s str {
    match strip_suffix_ignore_case(label, unit) {
        Some(prefix) if !unit.is_empty() && !prefix.is_empty() => prefix,
        _ => label,
    }
}

/* ######################################################################### */

/// A number in a [Humanize] layout, printed by [Display]. From [Humanize::display].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Humanized {
    how: Humanize,
    value: f64,
}

impl Display for Humanized {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if f.width().is_none() {
            return self.how.write(self.value, f);
        }
        f.pad(&self.how.format(self.value))
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    const KI: f64 = 1024.0;
    const RATE: Humanize = Humanize::BYTES_SI.suffix("/s");
    const PPS: Humanize = Humanize::new(Base::Decimal, &["pps", "Kpps", "Mpps", "Gpps"])
        .digits(Digits::Fixed(2))
        .unscaled(Digits::Fixed(2));

    #[rustfmt::skip]
    #[test]
    fn bytes_iec() {
        let h = Humanize::BYTES_IEC;
        for (v, expected) in [
            (0.0,               "0 B"),
            (999.0,             "999 B"),
            (1023.0,            "1023 B"),
            (1023.5,            "1.0 KiB"),     // would round to "1024 B"
            (1024.0,            "1.0 KiB"),
            (1434.0,            "1.4 KiB"),
            (KI * 1023.96,      "1.0 MiB"),     // would round to "1024.0 KiB"
            (KI * KI * 2.0,     "2.0 MiB"),
            (-2048.0,           "-2.0 KiB"),
            (KI.powi(9),        "1024.0 YiB"),  // past the last label
        ] {
            assert_eq!(h.format(v), expected, "Failed: {v}");
        }
    }

    #[rustfmt::skip]
    #[test]
    fn bytes_si_and_rates() {
        for (v, expected) in [
            (20.0,          "20 B"),
            (999.4,         "999 B"),
            (999.5,         "1.0 kB"),
            (1500.0,        "1.5 kB"),
            (999_960.0,     "1.0 MB"),
            (1.5e6,         "1.5 MB"),
        ] {
            assert_eq!(Humanize::BYTES_SI.format(v), expected, "Failed: {v}");
        }
        assert_eq!(RATE.format(850.0), "850 B/s");
        assert_eq!(RATE.format(1500.0), "1.5 kB/s");
        assert_eq!(RATE.digits(Digits::Significant(3)).format(2.34e6), "2.34 MB/s");
    }

    #[rustfmt::skip]
    #[test]
    fn bytes_short() {
        let h = Humanize::BYTES_SHORT;
        for (v, expected) in [
            (0.0,                       "0B"),
            (512.0,                     "512B"),
            (1024.0,                    "1.00K"),
            (KI * 9.994,                "9.99K"),
            (KI * 9.996,                "10.0K"),   // not "10.00K"
            (KI * 99.96,                "100K"),    // not "100.0K"
            (KI * 1023.4,               "1023K"),
            (KI * 1023.6,               "1.00M"),   // not "1024K"
            (KI.powi(4) * 1.27,         "1.27T"),
        ] {
            assert_eq!(h.format(v), expected, "Failed: {v}");
        }
    }

    #[rustfmt::skip]
    #[test]
    fn count() {
        let h = Humanize::COUNT;
        for (v, expected) in [
            (0.0,           "0"),
            (7.0,           "7"),
            (0.25,          "0.25"),
            (0.05,          "0.05"),
            (2.5,           "2.5"),
            (45.44,         "45.4"),
            (947.0,         "947"),
            (999.4,         "999"),
            (999.6,         "1k"),
            (1500.0,        "1.5k"),
            (12_345.0,      "12.3k"),
            (999_999.0,     "1M"),          // not "1000k"
            (211.1e9,       "211G"),
            (-1200.0,       "-1.2k"),
        ] {
            assert_eq!(h.format(v), expected, "Failed: {v}");
        }
        assert_eq!(h.suffix("/s").format(0.25), "0.25/s");
        assert_eq!(h.suffix("/s").format(1200.0), "1.2k/s");
    }

    #[test]
    fn own_layouts() {
        assert_eq!(PPS.format(0.0), "0.00 pps");
        assert_eq!(PPS.format(1250.0), "1.25 Kpps");
        assert_eq!(PPS.format(999_996.0), "1.00 Mpps");
        assert_eq!(PPS.format(5e12), "5000.00 Gpps");

        // collector-status' compact figure: two digits, a capital nowhere
        let compact = Humanize::COUNT.digits(Digits::Significant(2)).unscaled(Digits::Significant(2));
        for (v, expected) in [(950.0, "950"), (9.5, "9.5"), (12_000.0, "12k"), (3.4e6, "3.4M")] {
            assert_eq!(compact.format(v), expected, "Failed: {v}");
        }

        // no labels at all: a number and nothing else
        assert_eq!(Humanize::new(Base::Decimal, &[]).format(123_456.0), "123456");
        assert_eq!(Humanize::BYTES_IEC.sep("").base(Base::Decimal).format(1500.0), "1.5KiB");
    }

    #[test]
    fn zeros_signs_and_not_numbers() {
        let h = Humanize::BYTES_IEC;
        assert_eq!(h.format(-0.0), "0 B");
        assert_eq!(h.format(-0.4), "0 B");
        assert_eq!(h.format(-0.6), "-1 B");
        assert_eq!(Humanize::COUNT.format(-0.001), "0");
        assert_eq!(Humanize::COUNT.trim(false).format(-0.001), "0.00");
        assert_eq!(Humanize::COUNT.trim(false).format(1500.0), "1.50k");

        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(h.format(v), "-");
            assert_eq!(h.invalid("n/a").format(v), "n/a");
        }
        // a subnormal is a number: zero, as far as anyone can see
        assert_eq!(h.format(f64::MIN_POSITIVE / 2.0), "0 B");
    }

    #[test]
    fn digits() {
        assert_eq!(Digits::Fixed(2).decimals(123.0), 2);
        for (x, expected) in [(0.0, 2), (0.25, 2), (9.994, 2), (9.996, 1), (99.94, 1), (99.96, 0), (1234.0, 0)] {
            assert_eq!(Digits::Significant(3).decimals(x), expected, "Failed: {x}");
        }
        assert_eq!(Digits::Significant(0).decimals(5.0), 0);
        assert_eq!(Digits::Significant(1).decimals(5.0), 0);
        assert_eq!(Humanize::COUNT.digits(Digits::Fixed(255)).format(1.0), "1");
    }

    #[test]
    fn display_pads() {
        let h = Humanize::COUNT;
        assert_eq!(format!("{}", h.display(8.4e6)), "8.4M");
        assert_eq!(format!("{:>7}|", h.display(8.4e6)), "   8.4M|");
        assert_eq!(format!("{:<7}|", h.display(8.4e6)), "8.4M   |");
        assert_eq!(format!("{:^10}|", Humanize::BYTES_IEC.display(1536.0)), " 1.5 KiB  |");
        assert_eq!(h.display(950.0).to_string(), h.format(950.0));
    }

    #[rustfmt::skip]
    #[test]
    fn parse_ok() {
        for (h, text, expected) in [
            (Humanize::BYTES_IEC,   "0",            0.0),
            (Humanize::BYTES_IEC,   "5",            5.0),
            (Humanize::BYTES_IEC,   "5 B",          5.0),
            (Humanize::BYTES_IEC,   "1.5 KiB",      1536.0),
            (Humanize::BYTES_IEC,   "1.5kib",       1536.0),
            (Humanize::BYTES_IEC,   "1.5 Ki",       1536.0),
            (Humanize::BYTES_IEC,   "1.5k",         1536.0),
            (Humanize::BYTES_IEC,   "1.5 kB",       1536.0),    // this layout's k is 1024
            (Humanize::BYTES_IEC,   "  2 MIB  ",    2.0 * KI * KI),
            (Humanize::BYTES_IEC,   ".5k",          512.0),
            (Humanize::BYTES_IEC,   "1e3k",         1_024_000.0),
            (Humanize::BYTES_IEC,   "-2 KiB",       -2048.0),
            (Humanize::BYTES_SI,    "1.5 kB",       1500.0),
            (Humanize::BYTES_SI,    "1.5 KB",       1500.0),
            (Humanize::BYTES_SI,    "2m",           2e6),
            (Humanize::BYTES_SHORT, "1.27T",        1.27 * KI * KI * KI * KI),
            (Humanize::BYTES_SHORT, "512B",         512.0),
            (Humanize::BYTES_SHORT, "8 GB",         8.0 * KI * KI * KI),
            (Humanize::COUNT,       "50k",          50_000.0),
            (Humanize::COUNT,       "50K",          50_000.0),
            (Humanize::COUNT,       "12.5",         12.5),
            (Humanize::COUNT,       "5E",           5e18),      // exa, not an exponent
            (Humanize::COUNT,       "5e3",          5000.0),
            (Humanize::COUNT,       "+3 M",         3e6),
            (RATE,                  "1.5 kB/s",     1500.0),
            (RATE,                  "1.5 kB",       1500.0),
            (RATE,                  "1.5 KB/S",     1500.0),
            (RATE,                  "20 /s",        20.0),
            (PPS,                   "1.25 Kpps",    1250.0),
            (PPS,                   "1.25k",        1250.0),
            (PPS,                   "880 pps",      880.0),
            (PPS,                   "3M",           3e6),
        ] {
            assert_eq!(h.parse(text), Ok(expected), "Failed: '{text}'");
        }
    }

    #[test]
    fn parse_err() {
        let h = Humanize::BYTES_IEC;
        for text in ["", "  ", "k", "KiB", "abc", "5 foo", "5 k b", "5kk", "1.2.3k", "--5", "5 Xi", "5 iB"] {
            assert!(h.parse(text).is_err(), "Should fail: '{text}' -> {:?}", h.parse(text));
        }
        assert_eq!(h.parse("5 foo"), Err("unknown unit: 'foo'".to_string()));
        assert_eq!(h.parse("1.2.3k"), Err("invalid number: '1.2.3'".to_string()));
        assert_eq!(h.parse("k"), Err(ERR_EMPTY.to_string()));
        assert_eq!(Humanize::COUNT.parse("1e308M"), Err(ERR_NOT_FINITE.to_string()));
        // a count has no unit to leave out, and no "b"
        assert!(Humanize::COUNT.parse("5kb").is_err());
        // the suffix is not a label of its own
        assert!(Humanize::COUNT.parse("5/s").is_err());
        // not ASCII: no label, and no panic on the way to saying so
        assert!(RATE.parse("5 µ").is_err());
        assert!(Humanize::COUNT.suffix("ab").parse("5 µ").is_err());
    }

    #[test]
    fn parse_u64() {
        let h = Humanize::BYTES_IEC;
        assert_eq!(h.parse_u64("64k"), Ok(65536));
        assert_eq!(h.parse_u64("1.1k"), Ok(1126)); // 1126.4, cut off
        assert_eq!(h.parse_u64("1e3"), Ok(1000));
        assert_eq!(h.parse_u64("15 EiB"), Ok(15 << 60));
        assert_eq!(h.parse_u64("16 EiB"), Err(ERR_TOO_LARGE_64.to_string()));
        assert_eq!(h.parse_u64("1 YiB"), Err(ERR_TOO_LARGE_64.to_string()));
        assert_eq!(h.parse_u64("1e30"), Err(ERR_TOO_LARGE_64.to_string()));
        assert_eq!(h.parse_u64("-5k"), Err(ERR_NEGATIVE.to_string()));
        assert_eq!(h.parse_u64("5 foo"), Err("unknown unit: 'foo'".to_string()));
        // exact, no f64 rounding: 2^64 - 1 and 2^53 + 1
        assert_eq!(h.parse_u64("18446744073709551615"), Ok(u64::MAX));
        assert_eq!(h.parse_u64("18446744073709551616"), Err(ERR_TOO_LARGE_64.to_string()));
        assert_eq!(Humanize::COUNT.parse_u64("9007199254740993k"), Ok(9_007_199_254_740_993_000));
        assert_eq!(Humanize::COUNT.parse_u64("2.5M"), Ok(2_500_000));
    }

    #[test]
    fn what_is_written_reads_back() {
        let layouts = [Humanize::BYTES_IEC, Humanize::BYTES_SI, Humanize::BYTES_SHORT, Humanize::COUNT, RATE, PPS];
        for h in layouts {
            for v in [0.0, 1.0, 512.0, 1536.0, 1e6, 1.27e12, 3.5e15, 7.25e22] {
                let text = h.format(v);
                let back = h.parse(&text).unwrap_or_else(|e| panic!("'{text}': {e}"));
                // as close as the digits shown allow
                assert!((back - v).abs() <= v * 0.06, "{v} -> '{text}' -> {back}");
            }
        }
    }
}
