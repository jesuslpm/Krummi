//! The forms of values in documents (CU6 and the table of value forms of the single-table queries PRD): the one form
//! Krummi writes for each type, and the forms it reads; every other one fails with invalid value.

use std::borrow::Cow;

use krummi::ids::{Ulid, Uuid};
use std::cmp::Ordering;

use krummi::query::{ParamType, ScalarType};
use krummi::table::value::{
    ColumnType, DATE_MAX, DATE_MIN, DURATION_MAX, Decimal, TIMESTAMP_MAX, TIMESTAMP_MIN, Value,
    VectorElement, VectorType, f16_to_f64,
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
        // Any other JSON value, embedded as it is, in its normalized text (TJ10).
        (_, S::Json) => {
            let text = crate::json_text(node);
            krummi::query::check_value(ty, Value::Json(krummi::table::json::Json::new(text)))
                .ok()?
        }
        _ => return None,
    })
}

/// The value of a vector parameter of type `vector` that `node` holds (VQ2): the list of its elements, or for `i8` an
/// object with its `scale` and its `elements`; or null. `None` for a list of another length, or an element or a scale
/// in another form or out of its domain. `f32` and `f16` elements are any JSON number, rounded to the nearest value of
/// their type, and never `"NaN"`, `"Infinity"`, `"-Infinity"` or a number that rounds past their type's range; `-0` is
/// read as `+0` (E7). A `bit` element is `0` or `1`. The scale of an `i8` vector is a finite `f32` in the forms of CU6.
pub(crate) fn read_vector(vector: VectorType, node: &Node) -> Option<Value<'static>> {
    let dim = usize::from(vector.dimension);
    let list = |node: &Node| match &node.value {
        Json::Array(items) if items.len() == dim => Some(items.clone()),
        _ => None,
    };
    let number = |node: &Node| match &node.value {
        Json::Number(t) => Some(t.clone()),
        _ => None,
    };
    let mut bytes = Vec::with_capacity(vector.value_len());
    match vector.element {
        _ if node.value == Json::Null => return Some(Value::Null),
        VectorElement::F32 => {
            for item in list(node)? {
                let v: f32 = number(&item)?.parse().ok()?;
                bytes.extend_from_slice(&(finite_or_none(v)? + 0.0).to_le_bytes());
            }
        }
        VectorElement::F16 => {
            for item in list(node)? {
                let bits = f16_of_text(&number(&item)?)?;
                bytes.extend_from_slice(&bits.to_le_bytes());
            }
        }
        VectorElement::Bit => {
            bytes.resize(dim / 8, 0);
            for (i, item) in list(node)?.iter().enumerate() {
                match number(item)?.as_str() {
                    "0" => {}
                    "1" => bytes[i / 8] |= 1 << (i % 8),
                    _ => return None,
                }
            }
        }
        VectorElement::I8 => {
            let Json::Object(members) = &node.value else {
                return None;
            };
            let member = |name: &str| members.iter().find(|(n, _)| n == name).map(|(_, v)| v);
            if members.len() != 2 {
                return None;
            }
            for item in list(member("elements")?)? {
                let Some(Value::I8(v)) = read(ScalarType::I8, &item) else {
                    return None;
                };
                bytes.push(v as u8);
            }
            let Some(Value::F32(scale)) = read(ScalarType::F32, member("scale")?) else {
                return None;
            };
            bytes.extend_from_slice(&(scale.is_finite().then_some(scale)? + 0.0).to_le_bytes());
        }
    }
    Some(Value::Vector(Cow::Owned(bytes)))
}

/// The bits of the `f16` nearest to the decimal number `text`, ties to even, `+0` for `-0`; `None` when it rounds past
/// the largest finite `f16`. The number is rounded once: a `f64` that lands on a midpoint of two `f16` values, which
/// rounding the decimal to a `f64` may have made one, goes to the side of the decimal itself.
fn f16_of_text(text: &str) -> Option<u16> {
    let v: f64 = text.parse().ok()?;
    let magnitude = v.abs();
    let mut bits = f64_to_f16(magnitude);
    // The value of a magnitude's bits, with infinity as 65536, the power past the largest finite `f16`.
    let value = |bits: u16| match bits {
        0x7C00 => 65_536.0,
        bits => f16_to_f64(bits),
    };
    for neighbour in [bits.checked_sub(1), (bits < 0x7C00).then_some(bits + 1)] {
        let Some(neighbour) = neighbour else { continue };
        let midpoint = (value(bits) + value(neighbour)) / 2.0;
        if magnitude == midpoint {
            let (low, high) = (bits.min(neighbour), bits.max(neighbour));
            bits = match compare_decimal(text.trim_start_matches('-'), midpoint) {
                Ordering::Less => low,
                Ordering::Greater => high,
                Ordering::Equal => bits,
            };
            break;
        }
    }
    let sign = if v.is_sign_negative() && bits != 0 {
        0x8000
    } else {
        0
    };
    (bits < 0x7C00).then_some(sign | bits)
}

/// How the non-negative decimal number `text`, in JSON's form, compares with the finite `f64` `value`, exactly: `value`
/// written with every digit it has.
fn compare_decimal(text: &str, value: f64) -> Ordering {
    // A number as its significant digits and the power of ten of the first: `d1 d2 ... × 10^(point - len)`.
    fn parts(text: &str) -> Option<(Vec<u8>, i64)> {
        let (mantissa, exponent) = match text.find(['e', 'E']) {
            Some(at) => (&text[..at], text[at + 1..].parse::<i64>().ok()?),
            None => (text, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits: Vec<u8> = whole.bytes().chain(fraction.bytes()).collect();
        let leading = digits.iter().take_while(|&&d| d == b'0').count();
        let digits = &digits[leading..];
        let end = digits.len() - digits.iter().rev().take_while(|&&d| d == b'0').count();
        let point = (whole.len() as i64 - leading as i64).checked_add(exponent)?;
        Some((digits[..end].to_vec(), point))
    }
    // A finite `f64` has at most 1074 fractional digits, and `{:.1074}` writes them all.
    let exact = format!("{value:.1074}");
    let (Some((a, pa)), Some((b, pb))) = (parts(text), parts(&exact)) else {
        return Ordering::Equal;
    };
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => pa.cmp(&pb).then_with(|| a.cmp(&b)),
    }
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

/// The text of `value` as Krummi writes it (the table of value forms); a vector, which has no form, is written as its
/// type's name in a string, which no reader accepts, and so is a JSON text that is not valid.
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
        // A JSON parameter's value in its normalized text, embedded as it is (TJ10).
        Value::Json(json) => match json.text() {
            Some(text) => text.to_owned(),
            None => {
                krummi::table::json::normalize(json.as_bytes()).unwrap_or_else(|_| string("json"))
            }
        },
    }
}

/// The text of `value`, the value of a parameter of type `ty`, as Krummi writes it in documents: a vector in the form of
/// VQ2 ([`vector_form`]); any other value as [`write`] writes it.
pub(crate) fn write_param(value: &Value<'_>, ty: ParamType) -> String {
    match (value, ty) {
        (Value::Vector(bytes), ParamType::Vector(vector)) => vector_form(bytes, &vector),
        _ => write(value),
    }
}

/// The text of `value`, of a column of type `ty`, as Krummi writes it in the rows of `result` and `comparison` (CU6
/// and PE17 of the plans and explain PRD, VQ14 of the vectors in queries PRD): every type as [`write`] writes it, a
/// vector in the form of VQ2 ([`vector_form`]) and a JSON document as itself, its bytes as stored, without escaping. A
/// null of the column and a stored JSON `null` are both `null`.
pub(crate) fn write_typed(value: &Value<'_>, ty: &ColumnType) -> String {
    match (value, ty) {
        (Value::Vector(bytes), ColumnType::Vector(vector)) => vector_form(bytes, vector),
        (Value::Json(document), _) => String::from_utf8_lossy(document.as_bytes()).into_owned(),
        _ => write(value),
    }
}

/// A vector of type `vector` in the form of VQ2, the one Krummi writes in every document: the list of its elements
/// or, for `i8`, an object with its `scale`, an `f32` in the form of CU6 (`+0` for `-0`), and its `elements` (VQ14,
/// which corrects PE17: `result/1.1` and `comparison/1.1` no longer lose the scale).
fn vector_form(bytes: &[u8], vector: &VectorType) -> String {
    match vector.element {
        VectorElement::I8 => {
            let dim = usize::from(vector.dimension);
            let scale = (bytes.get(dim..dim + 4))
                .map_or(0.0, |b| f32::from_le_bytes(b.try_into().expect("4 bytes")));
            format!(
                "{{\"scale\":{},\"elements\":{}}}",
                float_text(f64::from(scale), true),
                vector_text(bytes, vector)
            )
        }
        _ => vector_text(bytes, vector),
    }
}

/// The elements of a vector in order (PE17): `f32` in the form of `f32` of CU6, `f16` as the shortest number that
/// reads back as the same `f16`, `i8` as an integer (its scale is [`vector_form`]'s) and `bit` as 0 or 1.
/// Every element type writes the whole elements `bytes` holds, at most its dimension: a shorter buffer, which a stored
/// vector never is, gives fewer elements rather than a panic.
fn vector_text(bytes: &[u8], vector: &VectorType) -> String {
    let dim = usize::from(vector.dimension);
    let elements: Vec<String> = match vector.element {
        VectorElement::F32 => (bytes.as_chunks::<4>().0.iter().take(dim))
            .map(|c| float_text(f64::from(f32::from_le_bytes(*c)), true))
            .collect(),
        VectorElement::F16 => (bytes.as_chunks::<2>().0.iter().take(dim))
            .map(|c| f16_text(u16::from_le_bytes(*c)))
            .collect(),
        VectorElement::I8 => (bytes.iter().take(dim))
            .map(|b| (*b as i8).to_string())
            .collect(),
        VectorElement::Bit => (0..dim.min(bytes.len().saturating_mul(8)))
            .map(|i| ((bytes[i / 8] >> (i % 8)) & 1).to_string())
            .collect(),
    };
    format!("[{}]", elements.join(","))
}

/// An `f16` as the shortest decimal number that reads back as the same `f16`, in the form of a float of CU6. A vector
/// holds only finite elements, and `+0` for `-0`.
fn f16_text(bits: u16) -> String {
    let value = f16_to_f64(bits);
    if !value.is_finite() {
        return float_text(value, false);
    }
    // The shortest digits: a decimal of so many significant digits that rounds to the same `f16`; five always do.
    let shortest = (1..=5)
        .map(|digits| format!("{value:.*e}", digits - 1))
        .find(|text| text.parse::<f64>().is_ok_and(|v| f64_to_f16(v) == bits))
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or(value);
    // The shortest form of that decimal as a `f64` is those same digits, written as Krummi writes a float.
    float_text(shortest, false)
}

/// `v` rounded to the nearest `f16`, ties to even: its bits.
fn f64_to_f16(v: f64) -> u16 {
    let sign: u16 = if v.is_sign_negative() { 0x8000 } else { 0 };
    let a = v.abs();
    if a.is_nan() {
        return sign | 0x7E00;
    }
    // The largest finite f16 is 65504; from halfway to the next power, 65520, it rounds to infinity.
    if a >= 65_520.0 {
        return sign | 0x7C00;
    }
    // Below the smallest normal, 2^-14, the step is 2^-24; else it is 2^(e - 10) for the exponent e of `a`.
    let exponent = if a < 2f64.powi(-14) {
        -14
    } else {
        a.log2().floor() as i32
    };
    // `log2` may be off by one at a power of two.
    let exponent = if a >= 2f64.powi(-14) && a < 2f64.powi(exponent) {
        exponent - 1
    } else if a >= 2f64.powi(exponent + 1) {
        exponent + 1
    } else {
        exponent
    };
    let step = 2f64.powi(exponent - 10);
    let units = a / step;
    let mut whole = units.floor();
    let rest = units - whole;
    if rest > 0.5 || (rest == 0.5 && whole % 2.0 == 1.0) {
        whole += 1.0;
    }
    // `whole` counts steps of the binade: 1024 to 2047 for a normal, below 1024 for a subnormal; 2048 carries.
    let whole = whole as u32;
    let bits = if a < 2f64.powi(-14) {
        // A subnormal, or the smallest normal when it rounds up to 1024 steps.
        whole
    } else {
        let biased = (exponent + 15) as u32;
        // `whole` is 1024..=2048: 2048 is the next binade's 1024.
        (biased << 10) + (whole - 1024)
    };
    sign | bits as u16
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
    fn f16_elements_round_trip_with_their_shortest_text() {
        for bits in (0u16..0x7C00)
            .step_by(7)
            .chain([0x3C00, 0x3555, 0x7BFF, 0x0001, 0x03FF, 0x0400])
        {
            let text = f16_text(bits);
            let back: f64 = text.parse().unwrap();
            assert_eq!(f64_to_f16(back), bits, "{bits:#06x} {text}");
            assert_eq!(f64_to_f16(f16_to_f64(bits)), bits, "{bits:#06x}");
        }
        assert_eq!(f16_text(0x3C00), "1.0");
        assert_eq!(f16_text(0x3800), "0.5");
        // 0.1 is the f16 0x2E66, 0.0999755859375, whose shortest text is 0.1.
        assert_eq!(f16_text(0x2E66), "0.1");
        assert_eq!(f16_text(0x7BFF), "65500.0");
    }

    #[test]
    fn a_vector_shorter_than_its_dimension_gives_the_elements_it_holds() {
        let vector = |element| VectorType {
            element,
            dimension: 16,
            cosine: false,
        };
        let f32s: Vec<u8> = [1.5f32, -2.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(
            vector_text(&f32s[..7], &vector(VectorElement::F32)),
            "[1.5]"
        );
        assert_eq!(
            vector_text(&[0x00, 0x3C, 0x00], &vector(VectorElement::F16)),
            "[1.0]"
        );
        assert_eq!(vector_text(&[1, 255], &vector(VectorElement::I8)), "[1,-1]");
        assert_eq!(
            vector_text(&[0b0000_0101], &vector(VectorElement::Bit)),
            "[1,0,1,0,0,0,0,0]"
        );
        assert_eq!(vector_text(&[], &vector(VectorElement::Bit)), "[]");
        // A whole vector gives its dimension, also when the buffer holds more.
        let bits = VectorType {
            dimension: 3,
            ..vector(VectorElement::Bit)
        };
        assert_eq!(vector_text(&[0b0000_0110, 0xFF], &bits), "[0,1,1]");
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
