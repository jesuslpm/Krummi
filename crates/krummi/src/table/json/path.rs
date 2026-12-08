//! Paths into a JSON value and typed reads of the value they reach (TJ5 and TJ6 of the text and JSON conditions PRD):
//! the steps of a path, a property name or an array position, and the descriptors of a read as a Krummi type.

use std::borrow::Cow;

use super::nav::JsonValue;
use crate::table::collation::Collation;
use crate::table::value::{ColumnType, Value};

/// The most steps of a path (TJ5, TJ11, TJ16).
pub const MAX_PATH_STEPS: usize = 128;

/// A step of a path (TJ5): the name of a property, compared after decoding its escapes and without Unicode
/// normalization (JS2), or a position in an array, from 0. A step that looks for a property in something that is not an
/// object, a position in something that is not an array, a property that does not exist or a position past the end
/// finds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum JsonStep {
    Name(String),
    Position(u32),
}

impl JsonStep {
    /// The step as a path writes it in a document and in a message: a name as a JSON string, a position as a number.
    pub(crate) fn text(&self) -> String {
        match self {
            JsonStep::Name(name) => format!("{name:?}"),
            JsonStep::Position(position) => position.to_string(),
        }
    }
}

impl From<&str> for JsonStep {
    /// The step of the property `name`.
    fn from(name: &str) -> JsonStep {
        JsonStep::Name(name.to_owned())
    }
}

impl From<String> for JsonStep {
    fn from(name: String) -> JsonStep {
        JsonStep::Name(name)
    }
}

impl From<u32> for JsonStep {
    /// The step of the array position `position`.
    fn from(position: u32) -> JsonStep {
        JsonStep::Position(position)
    }
}

/// The text of `path` as a list, for a message: `["a", 0]`.
pub(crate) fn path_text(path: &[JsonStep]) -> String {
    let steps: Vec<String> = path.iter().map(JsonStep::text).collect();
    format!("[{}]", steps.join(", "))
}

impl<'a> JsonValue<'a> {
    /// The value at `path` from this one, or `None` when a step finds nothing (TJ5).
    pub fn at_path(&self, path: &[JsonStep]) -> Option<JsonValue<'a>> {
        path.iter().try_fold(*self, |value, step| match step {
            JsonStep::Name(name) => value.get(name),
            JsonStep::Position(position) => value.element(usize::try_from(*position).ok()?),
        })
    }
}

/// A typed read of a JSON value (TJ6, JS7): the Krummi type it reads the value as, with the collation of a text. Every
/// read is of a type that is ordered, so it can be a key column of an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JsonRead {
    String(Collation),
    Bool,
    I64,
    U64,
    F64,
    Decimal { precision: u8, scale: u8 },
    Date,
    Timestamp,
}

impl JsonRead {
    /// The Krummi type of its values.
    pub fn ty(&self) -> ColumnType {
        match *self {
            JsonRead::String(_) => ColumnType::String,
            JsonRead::Bool => ColumnType::Bool,
            JsonRead::I64 => ColumnType::I64,
            JsonRead::U64 => ColumnType::U64,
            JsonRead::F64 => ColumnType::F64,
            JsonRead::Decimal { precision, scale } => ColumnType::Decimal { precision, scale },
            JsonRead::Date => ColumnType::Date,
            JsonRead::Timestamp => ColumnType::Timestamp,
        }
    }

    /// The collation of a text, `binary` for every other type.
    pub fn collation(&self) -> Collation {
        match *self {
            JsonRead::String(collation) => collation,
            _ => Collation::Binary,
        }
    }

    /// The read of `type` with `collation` (for a text), `None` for a type that is not of TJ6.
    pub(crate) fn of(ty: ColumnType, collation: Collation) -> Option<JsonRead> {
        Some(match ty {
            ColumnType::String => JsonRead::String(collation),
            ColumnType::Bool => JsonRead::Bool,
            ColumnType::I64 => JsonRead::I64,
            ColumnType::U64 => JsonRead::U64,
            ColumnType::F64 => JsonRead::F64,
            ColumnType::Decimal { precision, scale } => JsonRead::Decimal { precision, scale },
            ColumnType::Date => JsonRead::Date,
            ColumnType::Timestamp => JsonRead::Timestamp,
            _ => return None,
        })
    }

    /// `value` read as this type (JS7), or [`Value::Null`] when it is absent, JSON's `null`, of another class or not
    /// representable in the type; never an error. A `decimal` whose precision or scale is outside its limits reads
    /// null: a definition with one is not valid.
    pub fn read<'a>(&self, value: Option<JsonValue<'a>>) -> Value<'a> {
        let Some(value) = value else {
            return Value::Null;
        };
        let read = match *self {
            JsonRead::String(_) => value.as_text().map(Value::String),
            JsonRead::Bool => value.as_bool().map(Value::Bool),
            JsonRead::I64 => value.as_i64().map(Value::I64),
            JsonRead::U64 => value.as_u64().map(Value::U64),
            JsonRead::F64 => value.as_f64().map(Value::F64),
            JsonRead::Decimal { precision, scale } => (value.as_decimal(precision, scale).ok())
                .flatten()
                .map(Value::Decimal),
            JsonRead::Date => value.as_date().map(Value::Date),
            JsonRead::Timestamp => value.as_timestamp().map(Value::Timestamp),
        };
        read.unwrap_or(Value::Null)
    }

    /// The read's descriptor as Krummi writes it in a document (TJ6, TJ12): `type`, then `collation`, `precision` and
    /// `scale`, the ones it has, without spaces, such as `{"type":"string","collation":"ci"}`.
    pub fn descriptor(&self) -> String {
        match *self {
            JsonRead::String(collation) => {
                format!(r#"{{"type":"string","collation":"{collation}"}}"#)
            }
            JsonRead::Decimal { precision, scale } => {
                format!(r#"{{"type":"decimal","precision":{precision},"scale":{scale}}}"#)
            }
            other => format!(r#"{{"type":"{}"}}"#, other.ty()),
        }
    }

    /// The read as a message writes it: its type, with the collation of a text.
    pub(crate) fn text(&self) -> Cow<'static, str> {
        match *self {
            JsonRead::String(collation) => format!("string {collation}").into(),
            other => other.ty().to_string().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_finds_names_in_objects_and_positions_in_arrays() {
        let doc = JsonValue::new(r#"{"a":[10,{"b":"x"}],"0":1}"#);
        let name = |n: &str| JsonStep::Name(n.to_owned());
        let at = |path: &[JsonStep]| doc.at_path(path).map(|v| v.text());
        assert_eq!(at(&[]), Some(doc.text()));
        assert_eq!(at(&[name("a"), JsonStep::Position(0)]), Some("10"));
        assert_eq!(
            at(&[name("a"), JsonStep::Position(1), name("b")]),
            Some(r#""x""#)
        );
        assert_eq!(
            at(&[name("a"), JsonStep::Position(2)]),
            None,
            "past the end"
        );
        assert_eq!(at(&[name("a"), name("0")]), None, "a name in an array");
        assert_eq!(
            at(&[JsonStep::Position(0)]),
            None,
            "a position in an object"
        );
        assert_eq!(at(&[name("0")]), Some("1"));
        assert_eq!(
            at(&[name("z"), name("b")]),
            None,
            "later steps find nothing too"
        );
    }

    #[test]
    fn a_read_gives_null_for_another_class() {
        let read = |r: JsonRead, text: &str| r.read(Some(JsonValue::new(text))).into_owned();
        assert_eq!(read(JsonRead::I64, "1e2"), Value::I64(100));
        assert_eq!(read(JsonRead::I64, r#""1""#), Value::Null);
        assert_eq!(
            read(JsonRead::String(Collation::Ci), r#""Ana""#),
            Value::String("Ana".into())
        );
        assert_eq!(
            read(JsonRead::String(Collation::Binary), "null"),
            Value::Null
        );
        assert_eq!(read(JsonRead::F64, "-0"), Value::F64(0.0));
        assert_eq!(JsonRead::Bool.read(None), Value::Null);
    }
}
