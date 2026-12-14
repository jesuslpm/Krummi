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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::Result;
use crate::table::VectorMetric;
use crate::table::distance::{Exact, stored_norm};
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
    /// else the `f64` of the kernels, `-0` as `+0` (VQ3). `stored` is the column's bytes in the stored row when the
    /// caller has them, whose norm a cosine distance uses (NV6 of the vector kernels PRD); `None` when that norm is
    /// damaged.
    fn of(
        &self,
        query: Option<&Exact<'_>>,
        value: Value<'_>,
        stored: Option<&[u8]>,
    ) -> Option<Value<'static>> {
        Some(match (query, value) {
            (Some(query), Value::Vector(bytes)) => {
                let key = query.row_key(&bytes, stored)?;
                let value = if self.key {
                    key
                } else {
                    self.metric.distance(key)
                };
                Value::F64(value + 0.0)
            }
            _ => Value::Null,
        })
    }

    /// Whether the norm a cosine column stores after the vector in `stored`, the column's bytes in a stored row, is
    /// damaged (NV6 of the vector kernels PRD); false for another metric.
    pub(crate) fn damaged_norm(&self, stored: &[u8]) -> bool {
        self.vector.cosine && stored_norm(&self.vector, stored).is_none()
    }
}

/// The query vectors of an execution's distances, by the number of their extraction, each prepared once for all the
/// rows (RR14): `None` for an extraction that is no distance, or whose query vector is null. Empty for an execution
/// without distances, which allocates nothing. A query prepares them all when it opens ([`new`](Queries::new)); a plan
/// copies them then ([`copied`](Queries::copied)), and each node that reads a distance prepares its query vector before
/// it reads its first row ([`prepare`](Queries::prepare)), so that a branch that gives no row, as a `nearest` of `k` 0,
/// prepares none (VQ5), and each is counted for the node that reads it (VQ17). With them, the mark that a distance met
/// a damaged stored norm (NV6 of the vector kernels PRD), shared by its copies, which the execution's cursor turns into
/// its failure ([`damaged`](Queries::damaged)).
#[derive(Debug, Clone, Default)]
pub(crate) struct Queries {
    vectors: Option<Vectors>,
    damaged: Option<Arc<AtomicBool>>,
}

#[derive(Debug, Clone)]
enum Vectors {
    /// Prepared.
    Ready(Arc<[Option<Exact<'static>>]>),
    /// Copied, each to prepare.
    Deferred(Arc<[Slot]>),
}

/// The query vector of a distance of a plan: its copy with its distance until it is prepared, then prepared.
#[derive(Debug)]
struct Slot {
    copy: Mutex<Option<(DistanceOf, Vec<u8>)>>,
    vector: OnceLock<Option<Exact<'static>>>,
}

impl Slot {
    /// Its query vector from its copy, which it takes.
    fn build(&self) -> Option<Exact<'static>> {
        let copy = self.copy.lock().unwrap_or_else(|e| e.into_inner()).take();
        copy.map(|(d, copy)| Exact::owned(d.vector, d.metric, copy))
    }

    /// Its query vector. A read before [`Queries::prepare`] is a broken invariant: it prepares it without counting it,
    /// so that its distances are still right.
    #[cold]
    fn unprepared(&self) -> Option<&Exact<'static>> {
        self.vector
            .get_or_init(|| {
                debug_assert!(
                    false,
                    "a distance read before its query vector was prepared"
                );
                self.build()
            })
            .as_ref()
    }
}

impl Queries {
    /// The copies of the query vectors of the distances among `extractions`, from the values `args` of an execution,
    /// to [`prepare`](Queries::prepare). The admission of the values gave each a normalized vector of its parameter's
    /// type, or a null; a cosine distance's is never zero.
    pub(crate) fn copied(extractions: &[Extraction], args: &[Arg]) -> Result<Queries> {
        let Some(copies) = copies(extractions, args)? else {
            return Ok(Queries::default());
        };
        let mut slots = Vec::new();
        krummi_tx::try_reserve(&mut slots, copies.len())?;
        slots.extend(copies.into_iter().map(|copy| Slot {
            copy: Mutex::new(copy),
            vector: OnceLock::new(),
        }));
        Ok(Queries {
            vectors: Some(Vectors::Deferred(slots.into())),
            damaged: Some(Arc::default()),
        })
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
        let Some(copies) = copies(extractions, args)? else {
            return Ok(Queries::default());
        };
        for (d, _) in copies.iter().flatten() {
            reserve(d, control, nearest)?;
        }
        let mut vectors = Vec::new();
        krummi_tx::try_reserve(&mut vectors, copies.len())?;
        vectors.extend(
            (copies.into_iter()).map(|c| c.map(|(d, copy)| Exact::owned(d.vector, d.metric, copy))),
        );
        Ok(Queries {
            vectors: Some(Vectors::Ready(vectors.into())),
            damaged: Some(Arc::default()),
        })
    }

    /// Whether the query vector of a distance among the extractions `numbers` waits for
    /// [`prepare`](Queries::prepare).
    pub(crate) fn pending(&self, numbers: &[usize]) -> bool {
        let Some(Vectors::Deferred(slots)) = &self.vectors else {
            return false;
        };
        (numbers.iter()).any(|&n| slots.get(n).is_some_and(|s| s.vector.get().is_none()))
    }

    /// Prepares the query vectors of the distances among the extractions `numbers` not prepared yet. What each holds
    /// past its copy counts in `control`'s memory before it is prepared, for the node at `path`, the one that reads it
    /// first (VQ17), or for the scan without one.
    pub(crate) fn prepare(
        &self,
        control: &mut Control,
        path: Option<&str>,
        numbers: &[usize],
    ) -> Result<()> {
        let Some(Vectors::Deferred(slots)) = &self.vectors else {
            return Ok(());
        };
        for slot in numbers.iter().filter_map(|&n| slots.get(n)) {
            if slot.vector.get().is_some() {
                continue;
            }
            let distance = slot
                .copy
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|(d, _)| *d);
            if let Some(d) = distance {
                reserve(&d, control, path)?;
            }
            let _ = slot.vector.set(slot.build());
        }
        Ok(())
    }

    /// The value of the distance `x`, the extraction at `number`, for the row whose vector column is `value`, and
    /// whose stored bytes for that column are `stored` when the caller has them: null, with the execution marked
    /// [`damaged`](Self::damaged), when their norm is damaged (NV6 of the vector kernels PRD).
    pub(crate) fn distance(
        &self,
        number: usize,
        x: &DistanceOf,
        value: Value<'_>,
        stored: Option<&[u8]>,
    ) -> Value<'static> {
        let query = match &self.vectors {
            None => None,
            Some(Vectors::Ready(vectors)) => vectors.get(number).and_then(Option::as_ref),
            Some(Vectors::Deferred(slots)) => {
                slots.get(number).and_then(|s| match s.vector.get() {
                    Some(vector) => vector.as_ref(),
                    None => s.unprepared(),
                })
            }
        };
        x.of(query, value, stored).unwrap_or_else(|| {
            if let Some(damaged) = &self.damaged {
                damaged.store(true, Ordering::Relaxed);
            }
            Value::Null
        })
    }

    /// Whether the distance, the extraction at `number`, has a query vector, so that it computes a distance for a row
    /// with a vector: not with a null one, which gives null (VQ3 of the vectors in queries PRD).
    pub(crate) fn computes(&self, number: usize) -> bool {
        match &self.vectors {
            None => false,
            Some(Vectors::Ready(vectors)) => vectors.get(number).is_some_and(Option::is_some),
            Some(Vectors::Deferred(slots)) => {
                slots.get(number).is_some_and(|s| match s.vector.get() {
                    Some(vector) => vector.is_some(),
                    None => s.copy.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                })
            }
        }
    }

    /// Whether a distance of the execution met a damaged stored norm, which fails it (NV6 of the vector kernels PRD).
    pub(crate) fn damaged(&self) -> bool {
        self.damaged
            .as_ref()
            .is_some_and(|d| d.load(Ordering::Relaxed))
    }
}

/// The copies of an execution's query vectors with their distances, by the number of their extraction.
type Copies = Vec<Option<(DistanceOf, Vec<u8>)>>;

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

/// Keeps in `control`'s memory what the query vector of the distance `d` holds past its copy, for the node at `path`
/// or for the scan (VQ17).
fn reserve(d: &DistanceOf, control: &mut Control, path: Option<&str>) -> Result<()> {
    let bytes = Exact::prepared_bytes(&d.vector, d.metric) as u64;
    match path {
        Some(path) => control.reserve_at(bytes, path),
        None => control.reserve(bytes),
    }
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
