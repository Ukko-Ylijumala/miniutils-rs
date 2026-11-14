// Copyright (c) 2023-2026 Mikko Tanner. All rights reserved.

use crate::humanize::{Digits, Humanize};

/// The most digits after the decimal point that [HumanBytes::to_human] takes.
const MAX_PRECISION: usize = 3;

/**
The `HumanBytes` struct is a utility for converting a floating-point number
to a human-readable string representation in either binary or metric units.

Logic converted from Python to Rust, original here:
<https://stackoverflow.com/questions/12523586/python-format-size-application-converting-b-to-kb-mb-gb-tb>

The `to_human` function can represent the number in metric units (kB, MB, GB, TB, PB, EB, ZB, YB)
or in binary units (KiB, MiB, GiB, TiB, PiB, EiB, ZiB, YiB). The number of digits after the decimal
point can be 0, 1, 2, or 3, depending on the `precision` argument.

Negative numbers are represented with a minus sign in front of the number.
*/
pub struct HumanBytes;

impl HumanBytes {
    /**
    Converts a floating-point number to a human-readable string in either binary or metric units.

    A [Humanize] layout with a fixed precision on every unit; for anything
    else (no decimals on plain bytes, other labels, a rate, a text read
    back) use [Humanize] itself.

    # Arguments
    * `num`: The number to be converted.
    * `metric`: If true, the function uses metric units; otherwise, it uses binary units.
    * `precision`: The number of digits after the decimal point. It must be in the range 0-3.

    # Returns
    * `Ok(String)`: A string that represents the number in the requested units with the requested precision.
    * `Err(&'static str)`: An error if `num` is not a normal number or if `precision` is not in the range 0-3.
    */
    pub fn to_human(num: f64, metric: bool, precision: usize) -> Result<String, &'static str> {
        if !(num.is_normal() || num == 0.0) {
            return Err("num must be a regular number");
        }
        if precision > MAX_PRECISION {
            return Err("precision must be in range 0-3");
        }

        let layout: Humanize = if metric { Humanize::BYTES_SI } else { Humanize::BYTES_IEC };
        let digits = Digits::Fixed(precision as u8);
        Ok(layout.digits(digits).unscaled(digits).format(num))
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[rustfmt::skip]
    const OK: [(f64, bool, usize, &str); 10] = [
        (0.0,           false, 0, "0 B"),
        (-0.0,          false, 1, "0.0 B"),
        (1023.0,        false, 0, "1023 B"),
        (1023.5,        false, 0, "1 KiB"),     // would round to "1024 B"
        (1023.96,       false, 1, "1.0 KiB"),   // would round to "1024.0 B"
        (1536.0,        false, 1, "1.5 KiB"),
        (1500.0,        true,  1, "1.5 kB"),
        (-2048.0,       false, 2, "-2.00 KiB"),
        (999.96,        true,  1, "1.0 kB"),
        (2475880078570760549798248448.0, false, 0, "2048 YiB"), // 2^91: past the last unit
    ];

    #[test]
    fn test_to_human() {
        for (num, metric, precision, expected) in OK {
            assert_eq!(HumanBytes::to_human(num, metric, precision).as_deref(), Ok(expected), "Failed: {num}");
        }
    }

    #[test]
    fn test_to_human_errors() {
        for num in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MIN_POSITIVE / 2.0] {
            assert!(HumanBytes::to_human(num, false, 1).is_err(), "Should fail: {num}");
        }
        assert!(HumanBytes::to_human(1.0, false, 4).is_err());
    }
}
