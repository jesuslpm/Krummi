//! The form of a row that an execution's sort spills (CU17 of the single-table queries PRD): each value a tag byte and
//! its bytes, little-endian, text and bytes after their length; a vector whose stored bytes hold more, its stored norm
//! (NV6 of the vector kernels PRD), as those bytes and the vector's length. Only this execution reads it back, so it
//! has no version; the files' blocks are checked when they are read (`krummi_pager::SortReader`), and a payload that
//! does not decode fails as a damaged spill.

use std::borrow::Cow;

use super::exec::{StoredBytes, kept_bytes};
use crate::ids::{Ulid, Uuid};
use crate::table::json::Json;
use crate::table::value::{Decimal, Value};

/// Appends `values` to `out`, each vector with the stored bytes `stored` gives for its index when a copy keeps them
/// ([`kept_bytes`]): that vector followed by its stored norm.
pub(crate) fn encode_row<'s>(
    values: &[Value<'_>],
    stored: impl Fn(usize) -> Option<&'s [u8]>,
    out: &mut Vec<u8>,
) {
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for (at, value) in values.iter().enumerate() {
        if let Value::Vector(b) = value
            && let Some(stored) = kept_bytes(value, stored(at))
        {
            out.push(23);
            out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
            out.extend_from_slice(stored);
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            continue;
        }
        let mut put = |tag: u8, bytes: &[u8]| {
            out.push(tag);
            out.extend_from_slice(bytes);
        };
        let lengthed = |tag: u8, bytes: &[u8]| {
            let mut v = (bytes.len() as u32).to_le_bytes().to_vec();
            v.extend_from_slice(bytes);
            (tag, v)
        };
        let (tag, bytes): (u8, Vec<u8>) = match value {
            Value::Null => (0, Vec::new()),
            Value::Bool(b) => (1, vec![u8::from(*b)]),
            Value::I8(v) => (2, v.to_le_bytes().to_vec()),
            Value::I16(v) => (3, v.to_le_bytes().to_vec()),
            Value::I32(v) => (4, v.to_le_bytes().to_vec()),
            Value::I64(v) => (5, v.to_le_bytes().to_vec()),
            Value::U8(v) => (6, v.to_le_bytes().to_vec()),
            Value::U16(v) => (7, v.to_le_bytes().to_vec()),
            Value::U32(v) => (8, v.to_le_bytes().to_vec()),
            Value::U64(v) => (9, v.to_le_bytes().to_vec()),
            Value::F32(v) => (10, v.to_bits().to_le_bytes().to_vec()),
            Value::F64(v) => (11, v.to_bits().to_le_bytes().to_vec()),
            Value::Decimal(d) => {
                let mut v = d.mantissa.to_le_bytes().to_vec();
                v.push(d.scale);
                (12, v)
            }
            Value::String(s) => lengthed(13, s.as_bytes()),
            Value::Bytes(b) => lengthed(14, b),
            Value::Date(v) => (15, v.to_le_bytes().to_vec()),
            Value::Time(v) => (16, v.to_le_bytes().to_vec()),
            Value::Timestamp(v) => (17, v.to_le_bytes().to_vec()),
            Value::Duration(v) => (18, v.to_le_bytes().to_vec()),
            Value::Uuid(u) => (19, u.0.to_vec()),
            Value::Ulid(u) => (20, u.0.to_vec()),
            Value::Vector(b) => lengthed(21, b),
            Value::Json(j) => lengthed(22, j.as_bytes()),
        };
        put(tag, &bytes);
    }
}

/// The values `bytes` holds, all of them, with the stored bytes kept of their vectors by their index; or `None` when
/// they do not decode.
pub(crate) fn decode_row(mut bytes: &[u8]) -> Option<(Vec<Value<'static>>, StoredBytes)> {
    fn take<'b>(bytes: &mut &'b [u8], n: usize) -> Option<&'b [u8]> {
        if bytes.len() < n {
            return None;
        }
        let (head, rest) = bytes.split_at(n);
        *bytes = rest;
        Some(head)
    }
    fn array<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
        take(bytes, N)?.try_into().ok()
    }
    fn lengthed(bytes: &mut &[u8]) -> Option<Vec<u8>> {
        let n = u32::from_le_bytes(array(bytes)?) as usize;
        Some(take(bytes, n)?.to_vec())
    }
    let count = u32::from_le_bytes(array(&mut bytes)?) as usize;
    let mut values = Vec::with_capacity(count.min(bytes.len()));
    let mut kept = StoredBytes::new();
    for at in 0..count {
        let tag = *take(&mut bytes, 1)?.first()?;
        let b = &mut bytes;
        values.push(match tag {
            0 => Value::Null,
            1 => Value::Bool(array::<1>(b)?[0] != 0),
            2 => Value::I8(i8::from_le_bytes(array(b)?)),
            3 => Value::I16(i16::from_le_bytes(array(b)?)),
            4 => Value::I32(i32::from_le_bytes(array(b)?)),
            5 => Value::I64(i64::from_le_bytes(array(b)?)),
            6 => Value::U8(u8::from_le_bytes(array(b)?)),
            7 => Value::U16(u16::from_le_bytes(array(b)?)),
            8 => Value::U32(u32::from_le_bytes(array(b)?)),
            9 => Value::U64(u64::from_le_bytes(array(b)?)),
            10 => Value::F32(f32::from_bits(u32::from_le_bytes(array(b)?))),
            11 => Value::F64(f64::from_bits(u64::from_le_bytes(array(b)?))),
            12 => {
                let mantissa = i128::from_le_bytes(array(b)?);
                let scale = array::<1>(b)?[0];
                Value::Decimal(Decimal { mantissa, scale })
            }
            13 => Value::String(Cow::Owned(String::from_utf8(lengthed(b)?).ok()?)),
            14 => Value::Bytes(Cow::Owned(lengthed(b)?)),
            15 => Value::Date(i32::from_le_bytes(array(b)?)),
            16 => Value::Time(i64::from_le_bytes(array(b)?)),
            17 => Value::Timestamp(i64::from_le_bytes(array(b)?)),
            18 => Value::Duration(i64::from_le_bytes(array(b)?)),
            19 => Value::Uuid(Uuid(array(b)?)),
            20 => Value::Ulid(Ulid(array(b)?)),
            21 => Value::Vector(Cow::Owned(lengthed(b)?)),
            23 => {
                let stored = lengthed(b)?;
                let len = u32::from_le_bytes(array(b)?) as usize;
                let vector = stored.get(..len).filter(|_| len < stored.len())?.to_vec();
                kept.push((at, stored.into_boxed_slice()));
                Value::Vector(Cow::Owned(vector))
            }
            22 => {
                let text = String::from_utf8(lengthed(b)?).ok()?;
                Value::Json(Json::normalized(Cow::Owned(text)))
            }
            _ => return None,
        });
    }
    bytes.is_empty().then_some((values, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_value_round_trips_and_a_short_payload_does_not_decode() {
        let values = vec![
            Value::Null,
            Value::Bool(true),
            Value::I8(-1),
            Value::I16(-300),
            Value::I32(7),
            Value::I64(i64::MIN),
            Value::U8(255),
            Value::U16(65_535),
            Value::U32(9),
            Value::U64(u64::MAX),
            Value::F32(-0.5),
            Value::F64(f64::INFINITY),
            Value::Decimal(Decimal {
                mantissa: -12_345,
                scale: 2,
            }),
            Value::String(Cow::Borrowed("añ")),
            Value::Bytes(Cow::Borrowed(&[0, 1, 2])),
            Value::Date(-5),
            Value::Time(1),
            Value::Timestamp(-1),
            Value::Duration(3),
            Value::Uuid(Uuid([7; 16])),
            Value::Ulid(Ulid([8; 16])),
            Value::Vector(Cow::Borrowed(&[1, 2, 3, 4])),
            Value::Json(Json::normalized(Cow::Borrowed("{\"a\":1}"))),
        ];
        let mut bytes = Vec::new();
        encode_row(&values, |_| None, &mut bytes);
        assert_eq!(
            decode_row(&bytes).unwrap(),
            (values.clone(), StoredBytes::new())
        );
        assert_eq!(decode_row(&bytes[..bytes.len() - 1]), None);
        bytes.push(0);
        assert_eq!(decode_row(&bytes), None);
        // A vector keeps the stored bytes that follow it with more, and only those.
        let stored = [1, 2, 3, 4, 9, 9];
        let mut bytes = Vec::new();
        encode_row(&values, |at| (at == 21).then_some(&stored[..]), &mut bytes);
        let kept: StoredBytes = vec![(21, stored.to_vec().into_boxed_slice())];
        assert_eq!(decode_row(&bytes).unwrap(), (values.clone(), kept));
        assert_eq!(decode_row(&bytes[..bytes.len() - 1]), None);
        let mut bytes = Vec::new();
        encode_row(&values, |_| Some(&[1, 2, 3][..]), &mut bytes);
        assert_eq!(decode_row(&bytes).unwrap(), (values, StoredBytes::new()));
    }
}
