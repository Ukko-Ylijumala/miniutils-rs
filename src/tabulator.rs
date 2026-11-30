// Copyright (c) 2025-2026 Mikko Tanner. All rights reserved.
// Licensed under the MIT License or the Apache License, Version 2.0.
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::{borrow::Cow, fmt::Display, iter::repeat_n};
use unicode_width::UnicodeWidthStr;

const ESC: char = '\x1b';
/// separator between cells of a row
const COL_SEP: &str = " | ";
/// separator between columns of the line under the header row
const HDR_SEP: &str = "-+-";
/// what the line under the header row is drawn with
const HDR_RULE: char = '-';

/// Which side of its column a cell's text is on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Align {
    /// Text to the left, padding after it: names, words.
    #[default]
    Left,
    /// Text to the right, padding before it: numbers.
    Right,
}

/**
How a table is drawn: what stands between its columns, whether a line is
ruled under the header, which side of its column each cell is on, and
whether the spaces a line ends in are cut. [GRID](TableStyle::GRID) is
what [simple_tabulate] draws, [PLAIN](TableStyle::PLAIN) columns a
space apart with nothing ruled, as a report on a terminal has them.

```
use miniutils::{tabulate_styled, Align, TableStyle};

let rows = [["eth0", "1500", "12"], ["lo", "65536", "7"]];
let style = TableStyle::PLAIN.aligns(&[Align::Left]).rest(Align::Right);
let out = tabulate_styled(rows, Some(&["if", "mtu", "errs"]), &style);
assert_eq!(out, [
    "if     mtu errs",
    "eth0  1500   12",
    "lo   65536    7",
]);
```
*/
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TableStyle<'a> {
    col_sep: &'a str,
    rule: Option<(char, &'a str)>,
    aligns: &'a [Align],
    rest: Align,
    trim_end: bool,
}

impl TableStyle<'static> {
    /// Columns apart by ` | `, the header underlined with `-` and `-+-`, every cell to the left.
    pub const GRID: Self = Self {
        col_sep: COL_SEP,
        rule: Some((HDR_RULE, HDR_SEP)),
        aligns: &[],
        rest: Align::Left,
        trim_end: false,
    };

    /// Columns one space apart, no line under the header, every cell to the left, no spaces at a line's end.
    pub const PLAIN: Self = Self {
        col_sep: " ",
        rule: None,
        aligns: &[],
        rest: Align::Left,
        trim_end: true,
    };
}

impl<'a> TableStyle<'a> {
    /// What stands between two columns.
    pub const fn col_sep(mut self, sep: &'a str) -> Self {
        self.col_sep = sep;
        self
    }

    /**
    A line under the header: `fill` under each column, `junction` under
    the column separator (as wide as it, to keep the columns in line).
    */
    pub const fn rule(mut self, fill: char, junction: &'a str) -> Self {
        self.rule = Some((fill, junction));
        self
    }

    /// No line under the header.
    pub const fn no_rule(mut self) -> Self {
        self.rule = None;
        self
    }

    /// The side of each column, from the first; one past the end of `aligns` is on the [rest](Self::rest) side.
    pub const fn aligns(mut self, aligns: &'a [Align]) -> Self {
        self.aligns = aligns;
        self
    }

    /// The side of every column [aligns](Self::aligns) does not name.
    pub const fn rest(mut self, align: Align) -> Self {
        self.rest = align;
        self
    }

    /// Whether the spaces a line ends in are cut: they pad the last column when it is to the left.
    pub const fn trim_end(mut self, trim: bool) -> Self {
        self.trim_end = trim;
        self
    }

    /// The side column `col` is on.
    fn align_of(&self, col: usize) -> Align {
        self.aligns.get(col).copied().unwrap_or(self.rest)
    }
}

/**
Remove ANSI SGR escape codes (`ESC [ <digits and ;> m`), f.ex. colors.
Borrows the input when there are none, which is the common case.
*/
pub fn strip_sgr(s: &str) -> Cow<'_, str> {
    if !s.contains(ESC) {
        return Cow::Borrowed(s);
    }
    let mut out: String = String::with_capacity(s.len());
    let mut rest: &str = s;
    while let Some(pos) = rest.find(ESC) {
        out.push_str(&rest[..pos]);
        let tail: &str = &rest[pos..];
        match sgr_len(tail) {
            0 => {
                // lone ESC, not an SGR sequence: keep it as text
                out.push(ESC);
                rest = &tail[ESC.len_utf8()..];
            }
            n => rest = &tail[n..],
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Byte length of the SGR sequence at the start of `s`, or 0 if there is none.
fn sgr_len(s: &str) -> usize {
    let b: &[u8] = s.as_bytes();
    if b.len() < 3 || b[0] != ESC as u8 || b[1] != b'[' {
        return 0;
    }
    let params: usize = b[2..].iter().take_while(|c| c.is_ascii_digit() || **c == b';').count();
    match b.get(2 + params) {
        Some(b'm') => 3 + params,
        _ => 0,
    }
}

/**
Return the visible width of a string in terminal columns, ignoring ANSI
escape codes. Wide characters (CJK, most emoji) count as 2 columns and
combining / zero-width characters as 0.
*/
#[inline]
pub fn visible_len(s: &str) -> usize {
    strip_sgr(s).width()
}

/// Byte capacity estimate for one output line (exact for ASCII-only content).
#[inline]
fn line_capacity(widths: &[usize], sep: &str) -> usize {
    widths.iter().sum::<usize>() + sep.len() * widths.len().saturating_sub(1)
}

/// Append one padded cell, preceded by the style's column separator unless it is the first column.
#[inline]
fn push_cell(line: &mut String, col: usize, item: &str, vis_len: usize, width: usize, style: &TableStyle) {
    if col > 0 {
        line.push_str(style.col_sep);
    }
    let padding = repeat_n(' ', width.saturating_sub(vis_len));
    match style.align_of(col) {
        Align::Left => {
            line.push_str(item);
            line.extend(padding);
        }
        Align::Right => {
            line.extend(padding);
            line.push_str(item);
        }
    }
}

/**
Format a single row with padding. `row_lens` holds the visible length of
each item, `missing` the fill value for absent columns and its visible length.
*/
fn format_row(
    row: &[String],
    row_lens: &[usize],
    widths: &[usize],
    missing: Option<(&str, usize)>,
    style: &TableStyle,
) -> String {
    let mut line: String = String::with_capacity(line_capacity(widths, style.col_sep));

    for (col, (item, &vis_len)) in row.iter().zip(row_lens).enumerate() {
        push_cell(&mut line, col, item, vis_len, widths[col], style);
    }

    // Pad with `missing` value(s) if the row has too few items: one per absent column
    if let Some((missing, missing_len)) = missing {
        for (col, &width) in widths.iter().enumerate().skip(row.len()) {
            push_cell(&mut line, col, missing, missing_len, width, style);
        }
    }
    if style.trim_end {
        line.truncate(line.trim_end_matches(' ').len());
    }
    line
}

/// Core tabulation function
fn tabulate(
    data: &[Vec<String>],
    hdr: bool,
    out: &mut Vec<String>,
    missing: Option<&str>,
    style: &TableStyle,
) {
    // Visible length of every item, computed once and reused for the padding
    let lens: Vec<Vec<usize>> = data
        .iter()
        .map(|row: &Vec<String>| row.iter().map(|item: &String| visible_len(item)).collect())
        .collect();

    // Find the maximum width needed for each column (based on visible lengths)
    let columns: usize = lens.iter().map(Vec::len).max().unwrap_or(1);
    let mut widths: Vec<usize> = vec![0; columns];
    for row_lens in &lens {
        for (width, &len) in widths.iter_mut().zip(row_lens) {
            *width = (*width).max(len);
        }
    }

    let missing: Option<(&str, usize)> = missing.map(|m: &str| (m, visible_len(m)));
    out.reserve(data.len() + usize::from(hdr));

    // Format each row with appropriate padding
    let start_index: usize = if hdr {
        // Format headers with a separator line
        out.push(format_row(&data[0], &lens[0], &widths, missing, style));
        if let Some((fill, junction)) = style.rule {
            let mut separator: String = String::with_capacity(line_capacity(&widths, junction));
            for (col, &width) in widths.iter().enumerate() {
                if col > 0 {
                    separator.push_str(junction);
                }
                separator.extend(repeat_n(fill, width));
            }
            out.push(separator);
        }
        1
    } else {
        0
    };

    for (row, row_lens) in data.iter().zip(&lens).skip(start_index) {
        out.push(format_row(row, row_lens, &widths, missing, style));
    }
}

/**
Format a collection of rows as a table for printing.

## Arguments
* `data` - Iterator of rows (each row is an iterator of items)
* `headers` - Optional slice of column headers

## Returns
  * Vec of Strings containing the formatted table
*/
pub fn simple_tabulate<I, R, T>(data: I, headers: Option<&[&str]>) -> Vec<String>
where
    I: IntoIterator<Item = R>,
    R: IntoIterator<Item = T>,
    T: Display,
{
    tabulate_aligned(data, headers, &[])
}

/**
As [simple_tabulate], each column on the side `aligns` names for it:
numbers read best to the right. A column past the end of `aligns` is to
the left; a header is on its column's side.

```
use miniutils::{tabulate_aligned, Align};

let rows = [["eth0", "1500", "12"], ["lo", "65536", "7"]];
let out = tabulate_aligned(rows, Some(&["if", "mtu", "errs"]), &[Align::Left, Align::Right, Align::Right]);
assert_eq!(out, [
    "if   |   mtu | errs",
    "-----+-------+-----",
    "eth0 |  1500 |   12",
    "lo   | 65536 |    7",
]);
```
*/
pub fn tabulate_aligned<I, R, T>(data: I, headers: Option<&[&str]>, aligns: &[Align]) -> Vec<String>
where
    I: IntoIterator<Item = R>,
    R: IntoIterator<Item = T>,
    T: Display,
{
    tabulate_styled(data, headers, &TableStyle::GRID.aligns(aligns))
}

/**
As [simple_tabulate], drawn the way `style` says: see [TableStyle].
*/
pub fn tabulate_styled<I, R, T>(data: I, headers: Option<&[&str]>, style: &TableStyle) -> Vec<String>
where
    I: IntoIterator<Item = R>,
    R: IntoIterator<Item = T>,
    T: Display,
{
    let mut data_rows: Vec<Vec<String>> = Vec::new();
    let mut formatted: Vec<String> = Vec::new();

    // Add headers if provided
    if let Some(hdrs) = headers {
        data_rows.push(hdrs.iter().map(|h: &&str| h.to_string()).collect());
    }

    // Stringify all data row items
    for row in data {
        let stringified_items: Vec<String> = row.into_iter().map(|item| item.to_string()).collect();
        data_rows.push(stringified_items);
    }

    if data_rows.is_empty() {
        return formatted;
    }

    tabulate(&data_rows, headers.is_some(), &mut formatted, None, style);
    formatted
}

/**
Format a collection of rows as a table for printing. Handles `Option<T>` values,
replacing None with the provided `missing` string.

## Arguments
* `data` - Iterator of rows (each row is an iterator of items)
* `headers` - Optional slice of column headers
* `missing` - String to replace None values with

## Returns
  * Vec of Strings containing the formatted table
*/
pub fn tabulate_with_missing<I, R, T>(
    data: I,
    headers: Option<&[&str]>,
    missing: &str,
) -> Vec<String>
where
    I: IntoIterator<Item = R>,
    R: IntoIterator<Item = Option<T>>,
    T: Display,
{
    let mut data_rows: Vec<Vec<String>> = Vec::new();
    let mut formatted: Vec<String> = Vec::new();

    // Add headers if provided
    if let Some(hdrs) = headers {
        data_rows.push(hdrs.iter().map(|h: &&str| h.to_string()).collect());
    }

    // Handle Option<T> values and stringify all data row items
    for row in data {
        let stringified_items: Vec<String> = row
            .into_iter()
            .map(|item| match item {
                Some(val) => val.to_string(),
                None => missing.to_string(),
            })
            .collect();
        data_rows.push(stringified_items);
    }

    if data_rows.is_empty() {
        return formatted;
    }

    tabulate(&data_rows, headers.is_some(), &mut formatted, Some(missing), &TableStyle::GRID);
    formatted
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    const HDRS_2: [&str; 2] = ["a", "b"];
    const HDRS_3: [&str; 3] = ["a", "b", "c"];
    const RED: &str = "\x1b[31mred\x1b[0m";
    // (input, visible width): same results as the old `\x1b\[[0-9;]*m` regex strip for ASCII
    #[rustfmt::skip]
    const WIDTHS: [(&str, usize); 9] = [
        ("",                            0),
        ("abc",                         3),
        (RED,                           3),
        ("\x1b[1;4;38;5;208mX\x1b[m",    1),
        ("\x1b",                        1),    // lone ESC is kept as text
        ("\x1b[31",                     4),    // unterminated: not an SGR sequence
        ("\x1b[31\x1b[0m",              4),    // ...but the following one still is
        ("名前",                        4),    // wide (CJK)
        ("e\u{301}",                    1),    // e + combining acute accent
    ];

    #[test]
    fn test_simple_tabulate() {
        let out: Vec<String> = simple_tabulate(vec![vec![1, 22], vec![333, 4]], Some(&HDRS_2));
        assert_eq!(out, ["a   | b ", "----+---", "1   | 22", "333 | 4 "]);
    }

    #[test]
    fn test_ansi_codes_are_invisible() {
        let out: Vec<String> = simple_tabulate(vec![vec![RED, "x"], vec!["ab", "y"]], None);
        assert_eq!(out, [format!("{RED} | x"), "ab  | y".to_string()]);
    }

    #[test]
    fn test_visible_len() {
        for (input, expected) in WIDTHS {
            assert_eq!(visible_len(input), expected, "Failed: {input:?}");
        }
    }

    #[test]
    fn test_wide_chars_align() {
        let out: Vec<String> = simple_tabulate(vec![vec!["名前", "x"], vec!["ab", "y"]], None);
        assert_eq!(out, ["名前 | x", "ab   | y"]);
    }

    #[test]
    fn test_tabulate_styled() {
        let rows = vec![vec!["ab", "1", "x"], vec![RED, "22222", "名前"], vec!["c", "3", ""]];
        // the first column named, the others on the side of the rest
        let plain = TableStyle::PLAIN.aligns(&[Align::Left]).rest(Align::Right);
        let out: Vec<String> = tabulate_styled(rows.clone(), Some(&HDRS_3), &plain);
        assert_eq!(out, ["a       b    c", "ab      1    x", &format!("{RED} 22222 名前"), "c       3"]);
        // everything to the left: the last column's padding is cut
        let out: Vec<String> = tabulate_styled(rows.clone(), None, &TableStyle::PLAIN.col_sep("  "));
        assert_eq!(out, ["ab   1      x", &format!("{RED}  22222  名前"), "c    3"]);
        // a rule of the caller's, and the grid is what simple_tabulate draws
        let ruled = TableStyle::PLAIN.rule('=', " ").trim_end(false);
        let out: Vec<String> = tabulate_styled(vec![vec![1, 22]], Some(&HDRS_2), &ruled);
        assert_eq!(out, ["a b ", "= ==", "1 22"]);
        assert_eq!(
            tabulate_styled(rows.clone(), Some(&HDRS_3), &TableStyle::GRID),
            simple_tabulate(rows, Some(&HDRS_3))
        );
        assert_eq!(TableStyle::GRID.no_rule().rule('-', "-+-"), TableStyle::GRID);
    }

    #[test]
    fn test_tabulate_aligned() {
        let rows = vec![vec![RED, "1", "x"], vec!["ab", "22222", "名前"]];
        let aligns = [Align::Right, Align::Right];
        let out: Vec<String> = tabulate_aligned(rows, Some(&HDRS_3), &aligns);
        // the third column has no alignment given: left
        assert_eq!(
            out,
            [
                "  a |     b | c   ".to_string(),
                "----+-------+-----".to_string(),
                format!("{RED} |     1 | x   "),
                " ab | 22222 | 名前".to_string(),
            ]
        );
        assert_eq!(strip_sgr(RED), "red");
    }

    #[test]
    fn test_tabulate_with_missing() {
        // row short by 2 columns used to panic (index out of bounds)
        let rows: Vec<Vec<Option<i32>>> = vec![vec![Some(1), None, Some(3)], vec![Some(4)]];
        let out: Vec<String> = tabulate_with_missing(rows, Some(&HDRS_3), "-");
        assert_eq!(out, ["a | b | c", "--+---+--", "1 | - | 3", "4 | - | -"]);
    }
}
