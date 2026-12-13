//! The extractions of JSON columns as an execution reads them (TJ5–TJ7, TJ13 of the text and JSON conditions PRD).
//!
//! A bound statement numbers its distinct extractions, each an operand with a path or a read over a JSON column; an
//! execution reads extraction `i` at the position `width + i` of its rows, past the table's `width` columns, so that
//! the filters, sort keys, aggregates and projections read it as they read a column ([`Columns`](super::exec::Columns)).
//! Its value is computed from the JSON column's each time it is read: borrowed from the row without a copy when it is
//! JSON or a text without escapes (D11, AC-CS10), a copy otherwise.
//!
//! A distance operand (VQ3 of the vectors in queries PRD) is an extraction too, over its vector column: its value, a
//! `f64` computed with the deterministic kernels of the exact search from the column's vector and the execution's query
//! vector, which the execution prepares once ([`Queries`]).

use std::borrow::Cow;
use std::sync::{Arc, Mutex, OnceLock};

use crate::Result;
use crate::table::VectorMetric;
use crate::table::distance::Exact;
use crate::table::json::{Json, JsonKind, JsonRead, JsonStep, JsonValue};
use crate::table::value::{ColumnType, Value, VectorType};

use super::compare::ColumnKind;
use super::exec::{Arg, Control};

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
    /// For a distance operand, its distance from the vector column at `col`; its `path` is empty and it has no read.
    pub distance: Option<DistanceOf>,
    /// For the vector column that a `nearest` gives (VQ5, VQ8 of the vectors in queries PRD), of this type: the value of
    /// the column at `col` as an owned copy, never borrowed from the store's pages; its `path` is empty and it has no
    /// read.
    pub copy: Option<ColumnType>,
}

/// The distance of an extraction (VQ3, VQ4 of the vectors in queries PRD): with `metric` from the column's vector, of
/// type `vector`, to the query vector at the parameter `param`. With `key`, the value a sort key orders by: the key the
/// kernels compare (the square of the Euclidean distance with `l2`), not the distance, so that two rows whose distances
/// only round to the same `f64` do not tie (VI8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DistanceOf {
    pub metric: VectorMetric,
    pub param: usize,
    pub vector: VectorType,
    pub key: bool,
}

impl DistanceOf {
    /// Its value for the row whose vector column is `value`, to the query vector `query`: null when either is null;
    /// else the `f64` of the kernels, `-0` as `+0` (VQ3).
    fn of(&self, query: Option<&Exact<'_>>, value: Value<'_>) -> Value<'static> {
        match (query, value) {
            (Some(query), Value::Vector(bytes)) => {
                let key = query.key(&bytes);
                let value = if self.key {
                    key
                } else {
                    self.metric.distance(key)
                };
                Value::F64(value + 0.0)
            }
            _ => Value::Null,
        }
    }
}

/// The query vectors of an execution's distances, by the number of their extraction, each prepared once for all the
/// rows (RR14): `None` for an extraction that is no distance, or whose query vector is null. Empty for an execution
/// without distances, which allocates nothing. A query prepares them when it opens ([`new`](Queries::new)); a plan
/// copies them then ([`copied`](Queries::copied)) and prepares them before the first row whose distances are read
/// ([`prepare`](Queries::prepare)), so that a branch that gives no row, as a `nearest` of `k` 0, prepares none (VQ5).
#[derive(Debug, Clone, Default)]
pub(crate) struct Queries(Option<Vectors>);

#[derive(Debug, Clone)]
enum Vectors {
    /// Prepared.
    Ready(Arc<[Option<Exact<'static>>]>),
    /// Copied, to prepare.
    Deferred(Arc<Prepared>),
}

/// The copies of an execution's query vectors with their distances, by the number of their extraction.
type Copies = Vec<Option<(DistanceOf, Vec<u8>)>>;

#[derive(Debug)]
struct Prepared {
    /// The copies of the query vectors, until they are prepared.
    copies: Mutex<Copies>,
    vectors: OnceLock<Box<[Option<Exact<'static>>]>>,
}

impl Prepared {
    /// The query vectors from `copies`, which it leaves empty.
    fn build(copies: &mut Copies) -> Vec<Option<Exact<'static>>> {
        (copies.drain(..))
            .map(|c| c.map(|(d, copy)| Exact::owned(d.vector, d.metric, copy)))
            .collect()
    }

    /// The prepared query vectors. A read before [`Queries::prepare`] is a broken invariant: it prepares them without
    /// counting them, so that its distances are still right.
    #[cold]
    fn unprepared(&self) -> &[Option<Exact<'static>>] {
        self.vectors.get_or_init(|| {
            debug_assert!(
                false,
                "a distance read before its query vector was prepared"
            );
            Prepared::build(&mut self.copies.lock().unwrap_or_else(|e| e.into_inner())).into()
        })
    }
}

impl Queries {
    /// The copies of the query vectors of the distances among `extractions`, from the values `args` of an execution,
    /// to [`prepare`](Queries::prepare). The admission of the values gave each a normalized vector of its parameter's
    /// type, or a null; a cosine distance's is never zero.
    pub(crate) fn copied(extractions: &[Extraction], args: &[Arg]) -> Result<Queries> {
        Ok(Queries(copies(extractions, args)?.map(|copies| {
            Vectors::Deferred(Arc::new(Prepared {
                copies: Mutex::new(copies),
                vectors: OnceLock::new(),
            }))
        })))
    }

    /// The query vectors [`copied`](Queries::copied) and prepared at once: what each holds past its copy counts in
    /// `control`'s memory before it is prepared, for the node at `nearest`, the `nearest` that orders by it (VQ17), or
    /// for the scan without one.
    pub(crate) fn new(
        extractions: &[Extraction],
        args: &[Arg],
        control: &mut Control,
        nearest: Option<&str>,
    ) -> Result<Queries> {
        let Some(mut copies) = copies(extractions, args)? else {
            return Ok(Queries(None));
        };
        reserve(&copies, control, nearest)?;
        Ok(Queries(Some(Vectors::Ready(
            Prepared::build(&mut copies).into(),
        ))))
    }

    /// Whether its query vectors wait for [`prepare`](Queries::prepare).
    pub(crate) fn pending(&self) -> bool {
        matches!(&self.0, Some(Vectors::Deferred(p)) if p.vectors.get().is_none())
    }

    /// Prepares its query vectors, once. What each holds past its copy counts in `control`'s memory before they are
    /// prepared, for the node at `nearest`, the `nearest` that orders by it (VQ17), or for the scan without one.
    pub(crate) fn prepare(&self, control: &mut Control, nearest: Option<&str>) -> Result<()> {
        let Some(Vectors::Deferred(prepared)) = &self.0 else {
            return Ok(());
        };
        if prepared.vectors.get().is_some() {
            return Ok(());
        }
        let mut copies = prepared.copies.lock().unwrap_or_else(|e| e.into_inner());
        reserve(&copies, control, nearest)?;
        let vectors = Prepared::build(&mut copies);
        let _ = prepared.vectors.set(vectors.into());
        Ok(())
    }

    /// The value of the distance `x`, the extraction at `number`, for the row whose vector column is `value`.
    pub(crate) fn distance(
        &self,
        number: usize,
        x: &DistanceOf,
        value: Value<'_>,
    ) -> Value<'static> {
        let vectors = match &self.0 {
            None => return x.of(None, value),
            Some(Vectors::Ready(vectors)) => vectors,
            Some(Vectors::Deferred(p)) => match p.vectors.get() {
                Some(vectors) => vectors,
                None => p.unprepared(),
            },
        };
        x.of(vectors.get(number).and_then(Option::as_ref), value)
    }
}

/// The copies of the query vectors of the distances among `extractions`, from the values `args`; none without
/// distances.
fn copies(extractions: &[Extraction], args: &[Arg]) -> Result<Option<Copies>> {
    if extractions.iter().all(|x| x.distance.is_none()) {
        return Ok(None);
    }
    let mut copies = Vec::new();
    krummi_tx::try_reserve(&mut copies, extractions.len())?;
    for x in extractions {
        let copy = match (
            &x.distance,
            args.get(x.distance.map_or(usize::MAX, |d| d.param)),
        ) {
            (Some(d), Some(Arg::Scalar(Value::Vector(bytes)))) => {
                let mut copy = Vec::new();
                krummi_tx::try_reserve(&mut copy, bytes.len())?;
                copy.extend_from_slice(bytes);
                Some((*d, copy))
            }
            _ => None,
        };
        copies.push(copy);
    }
    Ok(Some(copies))
}

/// Keeps in `control`'s memory what the query vectors of `copies` hold past their copies, for the node at `nearest` or
/// for the scan (VQ17).
fn reserve(copies: &Copies, control: &mut Control, nearest: Option<&str>) -> Result<()> {
    for (d, _) in copies.iter().flatten() {
        let bytes = Exact::prepared_bytes(&d.vector, d.metric) as u64;
        match nearest {
            Some(path) => control.reserve_at(bytes, path)?,
            None => control.reserve(bytes)?,
        }
    }
    Ok(())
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
            distance: None,
            copy: None,
        }
    }

    /// The kind of its values: its read's type and collation, or `json`; a distance's is `f64`, and a copy's that of
    /// its column.
    pub(crate) fn kind(&self) -> ColumnKind {
        match (self.distance, self.copy) {
            (Some(_), _) => DISTANCE_KIND,
            (None, Some(ty)) => ColumnKind {
                ty,
                collation: crate::table::Collation::Binary,
            },
            (None, None) => kind_of(self.read),
        }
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

/// The kind of the values of a distance (VQ3): `f64`.
pub(crate) const DISTANCE_KIND: ColumnKind = ColumnKind {
    ty: ColumnType::F64,
    collation: crate::table::Collation::Binary,
};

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
    match list.iter().position(|x| {
        x.col == col
            && *x.path == *path
            && x.read == read
            && x.elem == elem
            && x.distance.is_none()
            && x.copy.is_none()
    }) {
        Some(at) => at,
        None => {
            list.push(Extraction {
                col,
                path: path.into(),
                read,
                elem,
                distance: None,
                copy: None,
            });
            list.len() - 1
        }
    }
}

/// The number of the extraction of the distance `distance` from the vector column at `col` in `list`, added when it
/// is not there yet.
pub(crate) fn number_distance(
    list: &mut Vec<Extraction>,
    col: usize,
    distance: DistanceOf,
) -> usize {
    numbered(
        list,
        Extraction {
            col: Some(col),
            path: Box::default(),
            read: None,
            elem: false,
            distance: Some(distance),
            copy: None,
        },
    )
}

/// The number of the copy of the vector column at `col`, of type `ty`, that a `nearest` gives (VQ5, VQ8), in `list`,
/// added when it is not there yet.
pub(crate) fn number_copy(list: &mut Vec<Extraction>, col: usize, ty: ColumnType) -> usize {
    numbered(
        list,
        Extraction {
            col: Some(col),
            path: Box::default(),
            read: None,
            elem: false,
            distance: None,
            copy: Some(ty),
        },
    )
}

/// The number of `x` in `list`, added when it is not there yet.
fn numbered(list: &mut Vec<Extraction>, x: Extraction) -> usize {
    match list.iter().position(|y| *y == x) {
        Some(at) => at,
        None => {
            list.push(x);
            list.len() - 1
        }
    }
}
