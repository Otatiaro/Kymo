//! Times and durations as text: digits grouped by three, so that a time to
//! the nanosecond reads at a glance, and the unit chosen for a duration.

/// `value` with `decimals` decimals, the digits of its integer part and of
/// its decimals grouped by three, from the point, with a space.
pub(crate) fn grouped(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value + 0.0);
    let (sign, text) = match text.strip_prefix('-') {
        Some(text) => ("-", text),
        None => ("", text.as_str()),
    };
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let mut out = String::from(sign);
    for (n, digit) in whole.chars().enumerate() {
        if n > 0 && (whole.len() - n) % 3 == 0 {
            out.push(' ');
        }
        out.push(digit);
    }
    if !fraction.is_empty() {
        out.push('.');
        for (n, digit) in fraction.chars().enumerate() {
            if n > 0 && n % 3 == 0 {
                out.push(' ');
            }
            out.push(digit);
        }
    }
    out
}

/// A time, `cycles` from the origin: in seconds to the nanosecond when the
/// frequency `hz` is known, else in cycles.
pub(super) fn time(cycles: f64, hz: Option<f64>) -> String {
    match hz {
        Some(hz) => format!("{} s", grouped(cycles / hz, 9)),
        None => format!("{} cycles", grouped(cycles.round(), 0)),
    }
}

/// A duration of `cycles`, in the unit that keeps it under a thousand, to
/// three decimals; in cycles when the frequency `hz` is not known.
pub(super) fn short(cycles: i64, hz: Option<f64>) -> String {
    let Some(hz) = hz else {
        return format!("{} cycles", grouped(cycles as f64, 0));
    };
    let seconds = cycles as f64 / hz;
    // 999.9996 µs reads 1.000 ms, not 1000.000 µs.
    let (unit, suffix) = unit(seconds.abs());
    format!("{} {suffix}", grouped(seconds / unit, 3))
}

/// The unit of a duration of `seconds`, and its symbol: the largest that
/// keeps it at least one once rounded to three decimals.
fn unit(seconds: f64) -> (f64, &'static str) {
    // 999.9995 of the unit below rounds to 1000.000 of it: half a
    // thousandth of that unit short of one of this one.
    let at_least = |unit: f64| seconds / unit >= 1.0 - 5e-7;
    match seconds {
        _ if at_least(1.0) => (1.0, "s"),
        _ if at_least(1e-3) => (1e-3, "ms"),
        _ if at_least(1e-6) => (1e-6, "µs"),
        _ => (1e-9, "ns"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_grouped_by_three_from_the_point() {
        assert_eq!(grouped(14.968143709, 9), "14.968 143 709");
        assert_eq!(grouped(0.5, 1), "0.5");
        assert_eq!(grouped(1234567.0, 0), "1 234 567");
        assert_eq!(grouped(-1234.5678, 4), "-1 234.567 8");
        assert_eq!(grouped(-0.0, 2), "0.00");
        assert_eq!(grouped(999.0, 0), "999");
    }

    #[test]
    fn a_time_is_in_seconds_or_in_cycles() {
        assert_eq!(time(250e6 * 1.5, Some(250e6)), "1.500 000 000 s");
        assert_eq!(time(12_345.0, None), "12 345 cycles");
    }

    #[test]
    fn a_duration_takes_the_unit_that_keeps_it_under_a_thousand() {
        let hz = Some(1e9);
        assert_eq!(short(586_956, hz), "586.956 µs");
        assert_eq!(short(12, hz), "12.000 ns");
        assert_eq!(short(2_500_000_000, hz), "2.500 s");
        assert_eq!(short(4096, None), "4 096 cycles");
    }

    /// A duration that rounds up to a thousand of its unit takes the next
    /// one; a negative one its magnitude's; past a thousand seconds, the
    /// digits are grouped.
    #[test]
    fn a_duration_rounded_up_takes_the_next_unit() {
        let hz = Some(1e10);
        assert_eq!(short(9_999_996, hz), "1.000 ms");
        assert_eq!(short(9_999_940, hz), "999.994 µs");
        assert_eq!(short(-5_000, Some(1e9)), "-5.000 µs");
        assert_eq!(short(1_234_000_000_000, Some(1e9)), "1 234.000 s");
    }
}
