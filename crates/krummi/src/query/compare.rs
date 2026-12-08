//! Comparisons of the values of a column with the values of parameters (CU5 and CU8 of the single-table queries PRD):
//! in the order of N5 of the tables PRD, between the types of a family by their exact values.

use std::cmp::Ordering;

use crate::table::collation::fold;
use crate::table::json::compare_meaning;
use crate::table::value::{ColumnType, Decimal, UuidOrder, Value};
use crate::table::{Collation, SchemaColumn};

use super::model::ScalarType;

/// What a comparison needs of a column: its type and its collation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ColumnKind {
    pub ty: ColumnType,
    pub collation: Collation,
}

impl ColumnKind {
    pub(crate) fn of(column: &SchemaColumn) -> ColumnKind {
        ColumnKind {
            ty: column.ty,
            collation: column.collation.unwrap_or_default(),
        }
    }
}

/// Whether a parameter of type `param` matches a column of type `column` (CU5): its own type and, between numbers, any
/// type of its family; a `string` any collation and a `uuid` any order; a `json` a JSON column or extraction (TJ8).
/// Vectors match nothing.
pub(crate) fn matches(param: ScalarType, column: &ColumnType) -> bool {
    use ScalarType as S;
    match column {
        ColumnType::I8
        | ColumnType::I16
        | ColumnType::I32
        | ColumnType::I64
        | ColumnType::U8
        | ColumnType::U16
        | ColumnType::U32
        | ColumnType::U64 => matches!(
            param,
            S::I8 | S::I16 | S::I32 | S::I64 | S::U8 | S::U16 | S::U32 | S::U64
        ),
        ColumnType::F32 | ColumnType::F64 => matches!(param, S::F32 | S::F64),
        ColumnType::Decimal { .. } => matches!(param, S::Decimal { .. }),
        ColumnType::Bool => param == S::Bool,
        ColumnType::String => param == S::String,
        ColumnType::Bytes => param == S::Bytes,
        ColumnType::Date => param == S::Date,
        ColumnType::Time => param == S::Time,
        ColumnType::Timestamp => param == S::Timestamp,
        ColumnType::Duration => param == S::Duration,
        ColumnType::Uuid(_) => param == S::Uuid,
        ColumnType::Ulid => param == S::Ulid,
        ColumnType::Json => param == S::Json,
        ColumnType::Vector(_) => false,
    }
}

/// The integer of an integer value.
pub(crate) fn integer(value: &Value<'_>) -> Option<i128> {
    Some(match value {
        Value::I8(v) => (*v).into(),
        Value::I16(v) => (*v).into(),
        Value::I32(v) => (*v).into(),
        Value::I64(v) => (*v).into(),
        Value::U8(v) => (*v).into(),
        Value::U16(v) => (*v).into(),
        Value::U32(v) => (*v).into(),
        Value::U64(v) => (*v).into(),
        _ => return None,
    })
}

/// A float value as an `f64`, exactly.
pub(crate) fn float(value: &Value<'_>) -> Option<f64> {
    match value {
        Value::F32(v) => Some(f64::from(*v)),
        Value::F64(v) => Some(*v),
        _ => None,
    }
}

/// A number that orders `f64`s as N5 does: `-0` as `+0`, every NaN equal and above `+∞`.
pub(crate) fn float_rank(v: f64) -> u64 {
    if v.is_nan() {
        return u64::MAX;
    }
    let bits = (v + 0.0).to_bits();
    if bits >> 63 == 1 {
        !bits
    } else {
        bits ^ (1 << 63)
    }
}

/// Compares two decimals by their exact values.
pub(crate) fn compare_decimal(a: Decimal, b: Decimal) -> Ordering {
    let (a_scaled, b_scaled) = match a.scale.cmp(&b.scale) {
        Ordering::Equal => return a.mantissa.cmp(&b.mantissa),
        Ordering::Less => (rescale(a.mantissa, b.scale - a.scale), Some(b.mantissa)),
        Ordering::Greater => (Some(a.mantissa), rescale(b.mantissa, a.scale - b.scale)),
    };
    match (a_scaled, b_scaled) {
        (Some(x), Some(y)) => x.cmp(&y),
        // Scaling overflowed: that value's magnitude is beyond every mantissa, so its sign decides.
        (None, _) => a.mantissa.cmp(&0),
        (_, None) => 0.cmp(&b.mantissa),
    }
}

fn rescale(mantissa: i128, by: u8) -> Option<i128> {
    10i128
        .checked_pow(u32::from(by))
        .and_then(|factor| mantissa.checked_mul(factor))
}

/// The SQL Server order of a `uuid`'s bytes (document 3).
const SQL_SERVER: [usize; 16] = [10, 11, 12, 13, 14, 15, 8, 9, 7, 6, 5, 4, 3, 2, 1, 0];

/// Compares `a`, a value of a column of `kind`, with `b`, a value of that column or of a parameter that matches it, in
/// the order of N5 (CU8); `None` when either is null or they are not comparable.
pub(crate) fn compare(kind: &ColumnKind, a: &Value<'_>, b: &Value<'_>) -> Option<Ordering> {
    Some(match (a, b) {
        (Value::Null, _) | (_, Value::Null) => return None,
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::F32(_) | Value::F64(_), Value::F32(_) | Value::F64(_)) => {
            float_rank(float(a)?).cmp(&float_rank(float(b)?))
        }
        (Value::Decimal(x), Value::Decimal(y)) => compare_decimal(*x, *y),
        (Value::String(x), Value::String(y)) => match kind.collation {
            Collation::Binary => x.as_bytes().cmp(y.as_bytes()),
            collation => fold(collation, x)
                .as_bytes()
                .cmp(fold(collation, y).as_bytes()),
        },
        (Value::Bytes(x), Value::Bytes(y)) => x.as_ref().cmp(y.as_ref()),
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        (Value::Time(x), Value::Time(y))
        | (Value::Timestamp(x), Value::Timestamp(y))
        | (Value::Duration(x), Value::Duration(y)) => x.cmp(y),
        (Value::Uuid(x), Value::Uuid(y)) => match kind.ty {
            ColumnType::Uuid(UuidOrder::SqlServer) => {
                SQL_SERVER.map(|i| x.0[i]).cmp(&SQL_SERVER.map(|i| y.0[i]))
            }
            _ => x.0.cmp(&y.0),
        },
        (Value::Ulid(x), Value::Ulid(y)) => x.0.cmp(&y.0),
        // JSON values by their meaning (TJ9), in the order of their canonical forms.
        (Value::Json(x), Value::Json(y)) => match (x.document(), y.document()) {
            (Some(x), Some(y)) => compare_meaning(x, y),
            _ => x.as_bytes().cmp(y.as_bytes()),
        },
        _ => integer(a)?.cmp(&integer(b)?),
    })
}
