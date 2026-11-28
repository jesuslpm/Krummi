//! The forms of values in documents (CU6 and the table of value forms of the single-table queries PRD): the one form
//! Krummi writes for each type, and the forms it reads; every other one fails with invalid value.

use std::borrow::Cow;

use krummi::ids::{Ulid, Uuid};
use krummi::query::ScalarType;
use krummi::table::value::{
    DATE_MAX, DATE_MIN, DURATION_MAX, Decimal, TIMESTAMP_MAX, TIMESTAMP_MIN, Value,
};

use crate::json::{Json, Node};

const MICROS_PER_DAY: i64 = 86_400_000_000;

/// The value of type `ty` that `node` holds, or `None` when it is in no accepted form or out of its type's domain.
pub(crate) fn read(ty: ScalarType, node: &Node) -> Option<Value<'static>> {
    use ScalarType as S;
    Some(match (&node.value, ty) {
        (Json::Null, _) => Value::Null,
        (Json::Bool(b), S::Bool) => Value::Bool(*b),
        (Json::Number(t), S::I8) => Value::I8(small(t)?.try_into().ok()?),
        (Json::Number(t), S::I16) => Value::I16(small(t)?.try_into().ok()?),
        (Json::Number(t), S::I32) => Value::I32(small(t)?.try_into().ok()?),
        (Json::Number(t), S::U8) => Value::U8(small(t)?.try_into().ok()?),
        (Json::Number(t), S::U16) => Value::U16(small(t)?.try_into().ok()?),
        (Json::Number(t), S::U32) => Value::U32(small(t)?.try_into().ok()?),
        (Json::String(t), S::I64) => Value::I64(big(t)?.try_into().ok()?),
        (Json::String(t), S::U64) => Value::U64(big(t)?.try_into().ok()?),
        (Json::Number(t), S::F32) => {
            let v: f32 = t.parse().ok()?;
            Value::F32(finite_or_none(v)? + 0.0)
        }
        (Json::Number(t), S::F64) => {
            let v: f64 = t.parse().ok()?;
            Value::F64(if v.is_infinite() {
                return None;
            } else {
                v + 0.0
            })
        }
        (Json::String(t), S::F32) => Value::F32(special(t)? as f32),
        (Json::String(t), S::F64) => Value::F64(special(t)?),
        (Json::String(t), S::Decimal { precision, scale }) => {
            Value::Decimal(decimal(t, precision, scale)?)
        }
        (Json::String(t), S::String) => Value::String(Cow::Owned(t.clone())),
        (Json::String(t), S::Bytes) => Value::Bytes(Cow::Owned(base64_decode(t)?)),
        (Json::String(t), S::Date) => Value::Date(date(t)?),
        (Json::String(t), S::Time) => Value::Time(time(t)?),
        (Json::String(t), S::Timestamp) => {
            let (d, rest) = t.split_once('T')?;
            let time = time(rest.strip_suffix('Z')?)?;
            let micros = i64::from(date(d)?) * MICROS_PER_DAY + time;
            (TIMESTAMP_MIN..=TIMESTAMP_MAX)
                .contains(&micros)
                .then_some(Value::Timestamp(micros))?
        }
        (Json::String(t), S::Duration) => {
            let v: i64 = big(t)?.try_into().ok()?;
            (-DURATION_MAX..=DURATION_MAX)
                .contains(&v)
                .then_some(Value::Duration(v))?
        }
        (Json::String(t), S::Uuid) => Value::Uuid(t.parse::<Uuid>().ok()?),
        (Json::String(t), S::Ulid) => Value::Ulid(t.parse::<Ulid>().ok()?),
        _ => return None,
    })
}

fn finite_or_none(v: f32) -> Option<f32> {
    (!v.is_infinite()).then_some(v)
}

/// An integer number: no fraction, no exponent, not `-0`.
fn small(text: &str) -> Option<i64> {
    if text == "-0" || text.contains(['.', 'e', 'E']) {
        return None;
    }
    text.parse().ok()
}

/// A decimal text of an integer: an optional `-`, no `+`, no leading zeros, not `-0`.
fn big(text: &str) -> Option<i128> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || text == "-0"
        || digits.len() > 20
    {
        return None;
    }
    text.parse().ok()
}

fn special(text: &str) -> Option<f64> {
    Some(match text {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => return None,
    })
}

/// A `decimal(p, s)` text: exactly `s` fractional digits, no point when `s` is 0, no exponent, sign or leading zeros,
/// no sign on zero, and at most `p` digits.
fn decimal(text: &str, precision: u8, scale: u8) -> Option<Decimal> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match body.split_once('.') {
        Some((w, f)) if scale > 0 => (w, f),
        None if scale == 0 => (body, ""),
        _ => return None,
    };
    if fraction.len() != usize::from(scale)
        || whole.is_empty()
        || (whole.len() > 1 && whole.starts_with('0'))
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.len() > usize::from(precision) {
        return None;
    }
    let magnitude: i128 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    if negative && magnitude == 0 {
        return None;
    }
    Some(Decimal {
        mantissa: if negative { -magnitude } else { magnitude },
        scale,
    })
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's `days_from_civil`).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The year, month and day of `days` since 1970-01-01 (H. Hinnant's `civil_from_days`).
pub(crate) fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

fn fixed_digits(text: &str) -> Option<i64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// A `date` text, `YYYY-MM-DD` for the years 0001 to 9999.
fn date(text: &str) -> Option<i32> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (
        fixed_digits(&text[0..4])?,
        fixed_digits(&text[5..7])?,
        fixed_digits(&text[8..10])?,
    );
    if !(1..=12).contains(&m) || d < 1 || d > month_days(y, m) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    (i64::from(DATE_MIN)..=i64::from(DATE_MAX))
        .contains(&days)
        .then_some(days as i32)
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A `time` text, `HH:MM:SS.ffffff`, in microseconds since midnight.
fn time(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 15 || b[2] != b':' || b[5] != b':' || b[8] != b'.' {
        return None;
    }
    let (h, m, s, f) = (
        fixed_digits(&text[0..2])?,
        fixed_digits(&text[3..5])?,
        fixed_digits(&text[6..8])?,
        fixed_digits(&text[9..15])?,
    );
    (h < 24 && m < 60 && s < 60).then(|| ((h * 60 + m) * 60 + s) * 1_000_000 + f)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 of RFC 4648 §4, padded, with its pad bits zero.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let b = text.as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let digit = |c: u8| BASE64.iter().position(|&d| d == c).map(|p| p as u32);
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for (i, chunk) in b.chunks(4).enumerate() {
        let last = i == b.len() / 4 - 1;
        let pads = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pads > 2 || (pads > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pads] {
            n = (n << 6) | digit(c)?;
        }
        n <<= 6 * pads as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        let keep = 3 - pads;
        // The bits after the last byte must be zero.
        if pads > 0 && n & ((1 << (8 * pads as u32)) - 1) != 0 {
            return None;
        }
        out.extend_from_slice(&bytes[..keep]);
    }
    Some(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A JSON string as Krummi writes it: escapes only where JSON needs them.
pub(crate) fn string(text: &str) -> String {
    serde_json::to_string(text).expect("a string is written")
}

fn date_text(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn time_text(micros: i64) -> String {
    let (s, f) = (micros / 1_000_000, micros % 1_000_000);
    format!("{:02}:{:02}:{:02}.{f:06}", s / 3600, s / 60 % 60, s % 60)
}

/// A float as Krummi writes it: `-0` as `+0` (Krummi never writes `-0`, N4), NaN and the infinities as their texts.
fn float_text(v: f64, single: bool) -> String {
    let v = v + 0.0;
    if v.is_nan() {
        string("NaN")
    } else if v.is_infinite() {
        string(if v > 0.0 { "Infinity" } else { "-Infinity" })
    } else if single {
        serde_json::to_string(&(v as f32)).expect("a float is written")
    } else {
        serde_json::to_string(&v).expect("a float is written")
    }
}

/// The text of `value` as Krummi writes it (the table of value forms); a value of a type that has no form in 17.1
/// (vectors, JSON) is written as its type's name in a string, which no reader accepts.
pub(crate) fn write(value: &Value<'_>) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::I8(v) => v.to_string(),
        Value::I16(v) => v.to_string(),
        Value::I32(v) => v.to_string(),
        Value::U8(v) => v.to_string(),
        Value::U16(v) => v.to_string(),
        Value::U32(v) => v.to_string(),
        Value::I64(v) => string(&v.to_string()),
        Value::U64(v) => string(&v.to_string()),
        Value::F32(v) => float_text(f64::from(*v), true),
        Value::F64(v) => float_text(*v, false),
        Value::Decimal(d) => string(&decimal_text(*d)),
        Value::String(s) => string(s),
        Value::Bytes(b) => string(&base64_encode(b)),
        Value::Date(d) => string(&date_text(i64::from(*d))),
        Value::Time(t) => string(&time_text(*t)),
        Value::Timestamp(t) => {
            let days = t.div_euclid(MICROS_PER_DAY);
            string(&format!(
                "{}T{}Z",
                date_text(days),
                time_text(t.rem_euclid(MICROS_PER_DAY))
            ))
        }
        Value::Duration(v) => string(&v.to_string()),
        Value::Uuid(u) => string(&u.to_string()),
        Value::Ulid(u) => string(&u.to_string()),
        Value::Vector(_) => string("vector"),
        Value::Json(_) => string("json"),
    }
}

fn decimal_text(d: Decimal) -> String {
    let negative = d.mantissa < 0;
    let digits = d.mantissa.unsigned_abs().to_string();
    let scale = usize::from(d.scale);
    let body = if scale == 0 {
        digits
    } else if digits.len() > scale {
        format!(
            "{}.{}",
            &digits[..digits.len() - scale],
            &digits[digits.len() - scale..]
        )
    } else {
        format!("0.{}{digits}", "0".repeat(scale - digits.len()))
    };
    if negative { format!("-{body}") } else { body }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_and_is_strict() {
        for bytes in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0, 255, 7],
        ] {
            let text = base64_encode(bytes);
            assert_eq!(base64_decode(&text).as_deref(), Some(bytes));
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        for bad in ["Zm9", "Zm9v YmFy", "Zm9-", "Zh==", "Zm9vYg", "Zg=a", "Z==="] {
            assert_eq!(base64_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn civil_days_round_trip() {
        for days in [DATE_MIN, -1, 0, 1, 19_000, DATE_MAX] {
            let (y, m, d) = civil_from_days(days.into());
            assert_eq!(days_from_civil(y, m, d), i64::from(days));
        }
        assert_eq!(date_text(i64::from(DATE_MIN)), "0001-01-01");
        assert_eq!(date_text(i64::from(DATE_MAX)), "9999-12-31");
    }
}
