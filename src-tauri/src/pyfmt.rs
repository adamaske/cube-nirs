//! CPython-exact formatting for the session outputs (ADR 0004,
//! `docs/research/output-byte-compat.md`). Never format an output float with
//! `{}`, `{:?}` or serde_json's default writer: use these functions.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{NaiveDateTime, Timelike};
use serde::Serialize;
use serde_json::ser::{Formatter, PrettyFormatter};

/// `repr(float)`: shortest round-trip digits (ryu), CPython layout.
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let mut buf = ryu::Buffer::new();
    let s = buf.format_finite(x);
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (mant, exp) = match s.find('e') {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().expect("ryu exponent")),
        None => (s, 0),
    };
    let (int_part, frac_part) = match mant.find('.') {
        Some(i) => (&mant[..i], &mant[i + 1..]),
        None => (mant, ""),
    };
    // value = 0.DIGITS x 10^decpt
    let all = format!("{int_part}{frac_part}");
    let mut decpt = int_part.len() as i32 + exp;
    let trimmed = all.trim_start_matches('0');
    decpt -= (all.len() - trimmed.len()) as i32;
    let digits = trimmed.trim_end_matches('0');
    let n = digits.len() as i32;
    let body = if decpt <= -4 || decpt > 16 {
        let e = decpt - 1;
        let sign = if e < 0 { '-' } else { '+' };
        let mantissa = if n == 1 {
            digits.to_string()
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        format!("{mantissa}e{sign}{:02}", e.abs())
    } else if decpt <= 0 {
        format!("0.{}{}", "0".repeat((-decpt) as usize), digits)
    } else if decpt < n {
        format!(
            "{}.{}",
            &digits[..decpt as usize],
            &digits[decpt as usize..]
        )
    } else {
        format!("{}{}.0", digits, "0".repeat((decpt - n) as usize))
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// `round(x, ndigits)`: correctly rounded, half-even on the exact value.
pub fn py_round(x: f64, ndigits: usize) -> f64 {
    format!("{:.*}", ndigits, x)
        .parse()
        .expect("a formatted float parses")
}

/// `sum(floats)` as CPython >= 3.12 computes it (Neumaier compensation).
pub fn py_sum(values: &[f64]) -> f64 {
    let mut result = 0.0_f64;
    let mut c = 0.0_f64;
    for &x in values {
        let t = result + x;
        if result.abs() >= x.abs() {
            c += (result - t) + x;
        } else {
            c += (x - t) + result;
        }
        result = t;
    }
    if c != 0.0 && c.is_finite() {
        result += c;
    }
    result
}

/// `datetime.isoformat()` for a naive datetime: six microsecond digits, or
/// none when the microsecond field is zero.
pub fn py_isoformat(t: NaiveDateTime) -> String {
    let us = t.nanosecond() / 1_000;
    let base = t.format("%Y-%m-%dT%H:%M:%S").to_string();
    if us == 0 {
        base
    } else {
        format!("{base}.{us:06}")
    }
}

/// `time.time()`: integer nanoseconds divided once, exact seconds special-cased.
pub fn py_time_time() -> f64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_nanos() as i64;
    ns_to_seconds(ns)
}

fn ns_to_seconds(ns: i64) -> f64 {
    if ns % 1_000_000_000 == 0 {
        (ns / 1_000_000_000) as f64
    } else {
        ns as f64 / 1e9
    }
}

/// `json.dump(obj, f, indent=2)` layout with CPython float repr and
/// `ensure_ascii` escaping.
pub struct PyFormatter {
    pretty: PrettyFormatter<'static>,
}

impl Default for PyFormatter {
    fn default() -> Self {
        PyFormatter {
            pretty: PrettyFormatter::with_indent(b"  "),
        }
    }
}

impl Formatter for PyFormatter {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(py_float_repr(value).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        for ch in fragment.chars() {
            if (' '..='~').contains(&ch) {
                writer.write_all(&[ch as u8])?;
            } else {
                let mut units = [0u16; 2];
                for unit in ch.encode_utf16(&mut units) {
                    write!(writer, "\\u{:04x}", unit)?;
                }
            }
        }
        Ok(())
    }

    fn begin_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_array(w)
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_array(w)
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.pretty.begin_array_value(w, first)
    }

    fn end_array_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_array_value(w)
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_object(w)
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_object(w)
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.pretty.begin_object_key(w, first)
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_object_value(w)
    }

    fn end_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_object_value(w)
    }
}

/// Serialize exactly as `json.dump(value, f, indent=2)` would. No trailing newline.
pub fn to_py_json<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, PyFormatter::default());
    value
        .serialize(&mut ser)
        .expect("serializing into memory cannot fail");
    out
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    #[allow(clippy::excessive_precision)] // the literals are the point
    fn float_repr_matches_cpython() {
        // (value, repr(value)) from CPython 3.14.7
        let cases: [(f64, &str); 17] = [
            (20.0, "20.0"),
            (0.2, "0.2"),
            (1788380253.4904058, "1788380253.4904058"),
            (1e16, "1e+16"),
            (1e-05, "1e-05"),
            (1e22, "1e+22"),
            (5e-324, "5e-324"),
            (-0.0, "-0.0"),
            (1788380253.00390625, "1788380253.0039062"),
            (0.0001, "0.0001"),
            (2.84, "2.84"),
            (123456789012345678.0, "1.2345678901234568e+17"),
            (1e-06, "1e-06"),
            (1e100, "1e+100"),
            (0.0, "0.0"),
            (1234567890123456.0, "1234567890123456.0"),
            (12345678901234567.0, "1.2345678901234568e+16"),
        ];
        for (value, expected) in cases {
            assert_eq!(py_float_repr(value), expected, "repr({value:e})");
        }
    }

    #[test]
    fn round_matches_cpython() {
        let cases: [(f64, usize, f64); 7] = [
            (2.675, 2, 2.67),
            (0.125, 2, 0.12),
            (0.25, 1, 0.2),
            (12.345, 1, 12.3),
            (1.0005, 3, 1.0),
            (0.35, 1, 0.3),
            (2.5, 0, 2.0),
        ];
        for (x, n, expected) in cases {
            assert_eq!(py_round(x, n), expected, "round({x}, {n})");
        }
    }

    #[test]
    fn sum_uses_compensated_summation() {
        // CPython 3.12+: sum([0.1] * 10) == 1.0; a naive fold gives 0.9999999999999999
        assert_eq!(py_sum(&[0.1; 10]), 1.0);
        assert_eq!(py_sum(&[2.84, 3.1, 7.77]), 13.709999999999999);
        assert_eq!(py_sum(&[]), 0.0);
    }

    #[test]
    fn isoformat_has_six_microsecond_digits_or_none() {
        let d = NaiveDate::from_ymd_opt(2026, 9, 2).unwrap();
        assert_eq!(
            py_isoformat(d.and_hms_opt(22, 17, 33).unwrap()),
            "2026-09-02T22:17:33"
        );
        assert_eq!(
            py_isoformat(d.and_hms_micro_opt(22, 17, 33, 490_000).unwrap()),
            "2026-09-02T22:17:33.490000"
        );
        assert_eq!(
            py_isoformat(d.and_hms_micro_opt(22, 17, 33, 490_173).unwrap()),
            "2026-09-02T22:17:33.490173"
        );
    }

    #[test]
    fn time_time_divides_nanoseconds_once() {
        assert_eq!(ns_to_seconds(1_788_380_253_000_000_000), 1_788_380_253.0);
        let ns = 1_788_380_253_490_405_800_i64;
        assert_eq!(ns_to_seconds(ns), ns as f64 / 1e9);
        assert!(py_time_time() > 1_700_000_000.0);
    }

    #[test]
    fn json_escapes_like_ensure_ascii() {
        // json.dumps("héllo ✓ 😀 \t\x7f\x1f\"\\") from CPython 3.14.7
        let got = to_py_json("h\u{e9}llo \u{2713} \u{1f600} \t\u{7f}\u{1f}\"\\");
        assert_eq!(
            String::from_utf8(got).unwrap(),
            r#""h\u00e9llo \u2713 \ud83d\ude00 \t\u007f\u001f\"\\""#
        );
    }

    #[test]
    fn json_layout_matches_indent_2() {
        #[derive(Serialize)]
        struct Probe {
            a: f64,
            e: Vec<u8>,
            o: std::collections::BTreeMap<String, u8>,
            s: &'static str,
            n: Option<f64>,
        }
        let got = to_py_json(&Probe {
            a: 20.0,
            e: vec![],
            o: Default::default(),
            s: "x",
            n: None,
        });
        assert_eq!(
            String::from_utf8(got).unwrap(),
            "{\n  \"a\": 20.0,\n  \"e\": [],\n  \"o\": {},\n  \"s\": \"x\",\n  \"n\": null\n}"
        );
    }
}
