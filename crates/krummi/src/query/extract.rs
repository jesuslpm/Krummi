//! The extractions of JSON columns as an execution reads them (TJ5–TJ7, TJ13 of the text and JSON conditions PRD).
//!
//! A bound statement numbers its distinct extractions, each an operand with a path or a read over a JSON column; an
//! execution reads extraction `i` at the position `width + i` of its rows, past the table's `width` columns, so that
//! the filters, sort keys, aggregates and projections read it as they read a column ([`Columns`](super::exec::Columns)).
//! Its value is computed from the JSON column's each time it is read: borrowed from the row without a copy when it is
//! JSON or a text without escapes (D11, AC-CS10), a copy otherwise.

use std::borrow::Cow;

use crate::table::json::{Json, JsonKind, JsonRead, JsonStep, JsonValue};
use crate::table::value::{ColumnType, Value};

use super::compare::ColumnKind;

/// An extraction: the value at `path` of the JSON column at `col` (a position of the rows), read as JSON or with
/// `read` (TJ6); or, for an element operand (TJ11), the value at `path` of the element of the innermost quantifier,
/// whatever `col` is; or, without `col`, a [`property`](Extraction::property) of a multi-entry index.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Extraction {
    pub col: Option<usize>,
    pub path: Box<[JsonStep]>,
    pub read: Option<JsonRead>,
    /// Whether it starts at the element of the innermost quantifier, not at the column at `col`.
    pub elem: bool,
}

impl Extraction {
    /// The property at `path`, read with `read`, of the elements of a multi-entry index that a plan's `index_scan` reads
    /// (TJ14): its value is no extraction of a JSON column, so it has no `col`, but the one its entry holds, which the
    /// rows of the scan hold at its position.
    pub(crate) fn property(path: &[JsonStep], read: JsonRead) -> Extraction {
        Extraction {
            col: None,
            path: path.into(),
            read: Some(read),
            elem: false,
        }
    }

    /// The kind of its values: its read's type and collation, or `json`.
    pub(crate) fn kind(&self) -> ColumnKind {
        kind_of(self.read)
    }

    /// Its value in a row whose JSON column has `value` (TJ6): null when the column is null, the path is not there, the
    /// value there is JSON's `null` or, with a read, of another class or not representable in its type; never an error.
    pub(crate) fn apply<'r>(&self, value: Value<'r>) -> Value<'r> {
        let Value::Json(json) = value else {
            return Value::Null;
        };
        // Through the document's navigation index when it was stored with one (TJ24): borrowed from the row, or
        // from an owned copy, whose value is then copied.
        if let Some(document) = json.borrowed_document() {
            return self.of(document);
        }
        match json.document() {
            Some(document) => self.of(document).into_owned(),
            None => Value::Null,
        }
    }

    /// Its value in the element `element` of a quantifier (TJ11), borrowed from it; null without one.
    pub(crate) fn of_element<'a>(&self, element: Option<JsonValue<'a>>) -> Value<'a> {
        element.map_or(Value::Null, |e| self.of(e))
    }

    fn of<'a>(&self, document: JsonValue<'a>) -> Value<'a> {
        let found = document.at_path(&self.path);
        match self.read {
            Some(read) => read.read(found),
            None => match found {
                Some(v) if v.kind() != JsonKind::Null => {
                    Value::Json(Json::normalized(Cow::Borrowed(v.text())))
                }
                _ => Value::Null,
            },
        }
    }
}

/// The kind of the values of an operand read with `read`, or as JSON without one.
pub(crate) fn kind_of(read: Option<JsonRead>) -> ColumnKind {
    match read {
        Some(read) => ColumnKind {
            ty: read.ty(),
            collation: read.collation(),
        },
        None => ColumnKind {
            ty: ColumnType::Json,
            collation: Default::default(),
        },
    }
}

/// Whether `path` is there in `value`, a JSON column's value, also with JSON's `null` there; false for a null column
/// (TJ7).
pub(crate) fn exists(value: Value<'_>, path: &[JsonStep]) -> bool {
    let Value::Json(json) = value else {
        return false;
    };
    json.document()
        .is_some_and(|document| document.at_path(path).is_some())
}

/// The number of the extraction of `col`, `path` and `read` in `list`, added when it is not there yet; with `elem`,
/// of the element operand of `path` and `read`, whatever `col` is.
pub(crate) fn number(
    list: &mut Vec<Extraction>,
    col: usize,
    path: &[JsonStep],
    read: Option<JsonRead>,
    elem: bool,
) -> usize {
    let col = Some(if elem { 0 } else { col });
    match list
        .iter()
        .position(|x| x.col == col && *x.path == *path && x.read == read && x.elem == elem)
    {
        Some(at) => at,
        None => {
            list.push(Extraction {
                col,
                path: path.into(),
                read,
                elem,
            });
            list.len() - 1
        }
    }
}
