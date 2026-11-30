// Copyright (c) 2024-2026 Mikko Tanner. All rights reserved.

#[cfg(unix)]
mod atomicfile;
mod backoff;
mod capped;
#[cfg(feature = "filesystem")]
mod filesystem;
mod grouping;
mod hex;
pub mod host;
mod humanbytes;
mod humanize;
#[cfg(feature = "iptools")]
pub mod iptools;
mod lockfile;
#[cfg(feature = "sysinfo")]
mod minisysinfo;
#[cfg(unix)]
pub mod osname;
pub mod procfs;
#[cfg(feature = "sysinfo")]
mod procinfo;
mod rates;
mod readers;
mod scratch;
mod strtobytes;
#[cfg(feature = "tabulator")]
mod tabulator;
#[cfg(feature = "testtree")]
mod testtree;
mod text;
#[cfg(all(unix, feature = "users"))]
pub mod users;

#[cfg(unix)]
pub use atomicfile::{staged_pid, write_atomic, AtomicFile};
pub use backoff::Backoff;
pub use capped::Capped;
#[cfg(feature = "filesystem")]
pub use filesystem::check_readable_dir;
pub use grouping::{commas, group_digits};
pub use hex::{from_hex, from_hex_array, hex_digit, to_hex};
pub use humanbytes::HumanBytes;
pub use humanize::{Base, Digits, Humanize, Humanized};
pub use lockfile::{LockFile, Locked};
#[cfg(feature = "sysinfo")]
pub use minisysinfo::SysInfo;
#[cfg(feature = "sysinfo")]
pub use procinfo::ProcessInfo;
pub use rates::RateTracker;
pub use readers::{read_chunks, read_full, try_read_chunks, TapReader};
pub use scratch::ScratchDir;
use std::{
    fmt::{Debug, Display, Write},
    path::{Component, Path, PathBuf},
    thread::available_parallelism,
};
pub use strtobytes::{str_to_bytes, str_to_bytes_64};
#[cfg(feature = "tabulator")]
pub use tabulator::{
    simple_tabulate, strip_sgr, tabulate_aligned, tabulate_styled, tabulate_with_missing, visible_len, Align,
    TableStyle,
};
#[cfg(feature = "testtree")]
pub use testtree::{
    Counts, CreateOpts, EntryKind, FileSize, NameFn, Plan, PlannedEntry, Special, SpecialNameFn,
    TreeSpec,
};
pub use text::{ellipsize_end, ellipsize_start};

static PLACEHOLDER: &str = "{}";
static PH_BEG: char = '{';
static PH_END: char = '}';

/* ######################################################################### */

/// This trait makes available a method `.to_debug()` for converting a value
/// to its debug string. A type must implement the [Debug] trait to use this.
pub trait ToDebug {
    fn to_debug(&self) -> String;
}

/// This trait makes available a method `.to_display()` for converting a value
/// to its display string. A type must implement the [Display] trait to use this.
pub trait ToDisplay {
    fn to_display(&self) -> String;
}

impl<T: Debug> ToDebug for T {
    /// Convert a value to its debug string. Convenience method for `format!("{self:?}")`.
    #[inline]
    fn to_debug(&self) -> String {
        format!("{self:?}")
    }
}

impl<T: Display> ToDisplay for T {
    /// Convert a value to its display string. Convenience method for `format!("{self}")`.
    #[inline]
    fn to_display(&self) -> String {
        format!("{self}")
    }
}

/* ######################################################################### */

/// Template string injector. Replaces `{}` placeholders with provided args in order.
#[inline]
pub fn inject<I>(template: &str, args: I) -> String
where
    I: IntoIterator,
    I::Item: Display,
{
    let mut result = String::with_capacity(template.len());
    let mut args_iter = args.into_iter();
    let mut in_brace = false;

    for c in template.chars() {
        if in_brace {
            if c == PH_END {
                if let Some(arg) = args_iter.next() {
                    let _ = write!(result, "{}", arg);
                } else {
                    result.push_str(PLACEHOLDER);
                }
                in_brace = false;
            } else if c == PH_BEG {
                // "{{}": the first brace is literal, the second may still open a placeholder
                result.push(PH_BEG);
            } else {
                result.push(PH_BEG);
                result.push(c);
                in_brace = false;
            }
        } else if c == PH_BEG {
            in_brace = true;
        } else {
            result.push(c);
        }
    }

    // a lone '{' at the very end of the template is literal text
    if in_brace {
        result.push(PH_BEG);
    }

    // consume extra args if there are any (either by design or by accident)
    for arg in args_iter {
        let _ = write!(result, "{}", arg);
    }

    result
}

/**
Template string injector macro. Replaces `{}` placeholders with provided args
in order. Each arg must implement [Display].

### Pros:
- generic template strings can be used
- any number of arguments
- simpler than the alternatives
### Cons:
- runtime function call instead of compile-time formatting (`#[inline]`, but still)
- `dyn` dispatch for Display trait objects
- YOU are responsible for ensuring the number of `{}` matches arguments
  (nothing would blow up, but the output would likely be incorrect)
- limited functionality compared to [format!] macro
- no arg formatting possible in the placeholder string (f.ex. `{:.2}`,
  but the args obviously can be pre-formatted)

Rationale: using template strings in Rust is mighty complicated and you can't
actually even use templated (generic) strings with `format!` directly.
This macro provides a simple way to do that, at the cost of having to use
a function call during runtime instead of compile-time formatting, and the
loss of compile-time checks and optimizations.

### Example
```
use miniutils::templater;

let tpl: &str = "{} + {} = {}";
assert_eq!(templater!(tpl, 1, 2, 3), "1 + 2 = 3");
```
*/
#[macro_export]
macro_rules! templater {
    ($template:expr) => {
        $template.to_string()
    };
    ($template:expr, $($arg:expr),+ $(,)?) => {
        $crate::inject($template, &[$(&$arg as &dyn ::core::fmt::Display),+])
    };
}

/* ######################################################################### */

/// Get the number of available CPUs, but at least 1.
pub fn num_cpus() -> usize {
    match available_parallelism() {
        Ok(available) => available.get(),
        Err(_) => 1,
    }
}

/* ######################################################################### */

/**
Whether a character definitely can be considered "suspicious"
in the context of a filesystem path.

This function flags the following:
- Null character, newline and carriage return
- Backslash used as an escape character
- Control characters (`\x01`..=`\x1F`, `\x7F` and the C1 controls `\u{80}`..=`\u{9F}`)
*/
#[inline]
pub fn is_suspicious_char(c: char) -> bool {
    matches!(c, '\0' | '\n' | '\r' | '\\' | '\x01'..='\x1F' | '\x7F' | '\u{80}'..='\u{9F}')
}

/**
More strict version of `is_suspicious_char()`.

This function flags everything [is_suspicious_char] does, and in addition
the following characters:
```ignore
    '*' | '?' |     // Wildcards
    '"' | '\'' |    // Quote characters
    '<' | '>' |     // Command output redirection
    '|' |           // Command piping
    ';' |           // Command separator in some shells
    '&' |           // Background job operator in some shells
    '!' |           // History expansion in some shells
    '$' |           // Environment variable expansion
    '`' |           // Command substitution in some shells
    '(' | ')' |     // Special characters in some shells
    '[' | ']' |
    '{' | '}' |
*/
#[rustfmt::skip]
#[inline]
pub fn is_suspicious_strict(c: char) -> bool {
    is_suspicious_char(c) || matches!(
        c,
        '*' | '?' | '"' | '\'' |
        '<' | '>' | '|' |
        ';' | '&' | '!' | '$' | '`' |
        '(' | ')' | '[' | ']' | '{' | '}'
    )
}

#[rustfmt::skip]
/**
Normalize a string path by removing suspicious characters and resolving
relative path components (e.g. `.` and `..`).

In contrast to the standard library's [std::path::Path::canonicalize], this
function does not require the path to exist on the filesystem, but it cannot
resolve symlinks either.

"Suspicous characters" in non-strict context are considered to be:
- Null character, newline and carriage return
- Backslash used as an escape character
- Control characters (`\x01`..=`\x1F`, `\x7F` and the C1 controls `\u{80}`..=`\u{9F}`)

... and in strict context, in addition to the above:
- Wildcards: `*` and `?`
- Quote characters: `"` and `'`
- Command output redirection: `<` and `>`
- Command piping: `|`
- Command separator in some shells: `;`
- Background job operator in some shells: `&`
- History expansion in some shells: `!`
- Environment variable expansion: `$`
- Command substitution in some shells: `` ` ``
- Special characters in some shells: `(`, `)`, `[`, `]`, `{`, `}`

NOTE: non-unicode sequences will be replaced with the replacement
character [`U+FFFD REPLACEMENT CHARACTER`][U+FFFD].

[U+FFFD]: core::char::REPLACEMENT_CHARACTER
*/
pub fn normalize_path<P>(path: P, strict: bool) -> PathBuf
where P: AsRef<Path>,
{
    let path: &Path = path.as_ref();
    let mut parts: Vec<Component> = Vec::new();
    let mut is_absolute: bool = false;

    // Sanitize the string by removing certain suspicious characters,
    // which for sure don't belong in a filesystem path.
    let sanitized: String = path
        .to_string_lossy()
        .chars()
        .filter(|&c| !{
            match strict {
                true => is_suspicious_strict(c),
                false => is_suspicious_char(c)}
            })
        .collect();

    for c in Path::new(&sanitized).components() {
        match c {
            Component::CurDir => {}
            Component::Prefix(_) => {
                // this is a Windows thingy, so we skip it
                //parts.push(Component::Prefix(prefix));
            }

            Component::RootDir => {
                if !parts.is_empty() {
                    parts.clear();
                }
                parts.push(c);
                is_absolute = true;
            }

            Component::Normal(s) => {
                if s.as_encoded_bytes().iter().all(|&b| b == b'.') {
                    // skip components that consist only of dots
                    continue;
                }
                parts.push(c);
            }

            Component::ParentDir => {
                if !is_absolute || !parts.is_empty() {
                    match parts.last() {
                        Some(Component::Normal(_)) => { parts.pop(); }
                        Some(Component::ParentDir | Component::CurDir) => { parts.pop(); }
                        //None => { parts.push(c); }
                        _ => {}
                    }
                }
            }
        }
    }
    PathBuf::from_iter(parts)
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[rustfmt::skip]
    #[test]
    fn test_normalize_path() {
        let tests: Vec<&str> = vec![
            // basics
            "/a/b/../c/./d",            "/a/c/d",
            "a/../../b/c/d",            "b/c/d",
            "/a/b/../../../../c",       "/c",
            "a/../.././/c",             "c",
            "../a/b/c",                 "a/b/c",
            "./a/./b/./c",              "a/b/c",
            "./a/./b/./...../c",        "a/b/c",
            "",                         "",
            "./",                       "",
            "/",                        "/",
            "/.",                       "/",
            "/./",                      "/",
            "/./.",                     "/",
            "/..",                      "/",
            "../..",                    "",
            "./foo",                    "foo",

            // Suspicious character tests
            "/a/b\0/c",                 "/a/b/c",
            "/a/b\n/c",                 "/a/b/c",
            "/a/b\r/c",                 "/a/b/c",
            "/a/b\u{85}/c\u{9b}",        "/a/b/c",   // C1 controls (NEL, CSI)
            "/a/b\\/c",                 "/a/b/c",
            "a/b/../../.\\/\\//c",      "c",

            // Combined tests
            "/a/b\0/../\\Xc/./d\r\n",   "/a/Xc/d",
            "a/b\x1a/\\Xc/\x1F\\./d..", "a/b/Xc/d..",
        ];

        for i in (0..tests.len()).step_by(2) {
            let input: &str = tests[i];
            let expected: &str = tests[i + 1];
            assert_eq!(normalize_path(input, false), PathBuf::from(expected), "Failed: '{input}'");
        }
    }

    #[rustfmt::skip]
    #[test]
    fn test_normalize_path_strict() {
        let tests: Vec<&str> = vec![
            // base set must be removed in strict mode too
            "/a/b\0/c",                 "/a/b/c",
            "/a/b\\/c\n",               "/a/b/c",
            // strict-only characters
            "/a/$(rm -rf)/b",           "/a/rm -rf/b",
            "a/`x`/../b;ls",            "a/bls",
            "/a/*/?/[1]/{2}",           "/a/1/2",
        ];

        for i in (0..tests.len()).step_by(2) {
            let input: &str = tests[i];
            let expected: &str = tests[i + 1];
            assert_eq!(normalize_path(input, true), PathBuf::from(expected), "Failed: '{input}'");
        }
    }

    #[test]
    fn test_inject() {
        assert_eq!(inject("a {} b {}", [1, 2]), "a 1 b 2");
        assert_eq!(inject("{} {}", [1]), "1 {}");
        assert_eq!(inject("a {} b", [1, 2, 3]), "a 1 b23");
        assert_eq!(inject("{x}", [1]), "{x}1");
        // trailing '{' must survive
        assert_eq!(inject("abc{", Vec::<i32>::new()), "abc{");
        // the second brace of "{{}" still opens a placeholder
        assert_eq!(inject("{{}}", [42]), "{42}");
    }
}
