//! The description of a store, `store/1` (CU20 of the single-table queries PRD): its tables in the order of their
//! names' bytes, each with its identity, schema version and state tokens, its columns in schema order with their
//! descriptors, its primary key, its indexes and its vector indexes. Only Krummi writes it. `store/1.1` (TJ19 of the
//! text and JSON conditions PRD) adds to each multi-entry index its `elements`, after its ordinary key columns, and
//! `store/1.2` (VQ14 of the vectors in queries PRD) to each vector index its `metric`, after its column, so that a tool
//! knows which distance its approximate path serves; a store without them is still described as `store/1` or
//! `store/1.1`, with the same bytes.

use std::fmt::Write as _;

use krummi::Result;
use krummi::query::QueryTx;
use krummi::table::json::JsonStep;
use krummi::table::value::{ColumnType, UuidOrder};
use krummi::table::{Collation, Direction, Nulls, SchemaElements, TableSchema};

use crate::values::string;
use crate::version::{self, Kind};

fn id(v: u64) -> String {
    string(&format!("{v:016x}"))
}

/// The descriptor of a column's type in `store/1`, also of a result's column in `result/1` (CU20, PE15): `ty`, with
/// `collation` for text.
pub(crate) fn column_type(ty: &ColumnType, collation: Option<Collation>) -> String {
    match *ty {
        ColumnType::Decimal { precision, scale } => {
            format!(r#"{{"type":"decimal","precision":{precision},"scale":{scale}}}"#)
        }
        ColumnType::Uuid(order) => format!(
            r#"{{"type":"uuid","order":"{}"}}"#,
            match order {
                UuidOrder::Rfc9562 => "rfc9562",
                UuidOrder::SqlServer => "sql_server",
            }
        ),
        ColumnType::String => format!(
            r#"{{"type":"string","collation":"{}"}}"#,
            match collation.unwrap_or_default() {
                Collation::Binary => "binary",
                Collation::Ci => "ci",
                Collation::CiAi => "ci_ai",
            }
        ),
        ColumnType::Vector(v) => format!(
            r#"{{"type":"vector","element":"{}","dim":{},"cosine":{}}}"#,
            v.element.name(),
            v.dimension,
            v.cosine
        ),
        ColumnType::Json => r#"{"type":"json"}"#.to_owned(),
        other => format!(r#"{{"type":"{other}"}}"#),
    }
}

/// A key's `"desc"` and `"nulls"` members.
fn order(direction: Direction, nulls: Nulls) -> String {
    format!(
        r#""desc":{},"nulls":"{}""#,
        direction == Direction::Descending,
        match nulls {
            Nulls::First => "first",
            Nulls::Last => "last",
        }
    )
}

/// A path as a list of its steps: names as strings, positions as numbers (TJ5).
pub(crate) fn path(steps: &[JsonStep]) -> String {
    let steps: Vec<String> = (steps.iter())
        .map(|step| match step {
            JsonStep::Name(name) => string(name),
            JsonStep::Position(position) => position.to_string(),
        })
        .collect();
    format!("[{}]", steps.join(","))
}

/// The `elements` member of a multi-entry index in `store/1.1` (TJ19), every member always written.
fn elements(out: &mut String, multi_entry: &SchemaElements) {
    let _ = write!(
        out,
        r#","elements":{{"col":{},"path":{},"keys":["#,
        string(&multi_entry.name),
        path(&multi_entry.path)
    );
    for (j, k) in multi_entry.keys.iter().enumerate() {
        if j > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"elem":{},"read":{},{}}}"#,
            path(&k.elem),
            column_type(&k.read.ty(), Some(k.read.collation())),
            order(k.direction, k.nulls)
        );
    }
    out.push_str("]}");
}

fn table(out: &mut String, name: &str, schema: &TableSchema) {
    let _ = write!(
        out,
        r#"{{"name":{},"id":{},"schema_version":{},"schema_state":{},"index_state":{},"columns":["#,
        string(name),
        id(schema.table_id()),
        schema.version(),
        id(schema.schema_state()),
        id(schema.index_state())
    );
    for (i, c) in schema.columns().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"name":{},"id":{},"type":{},"nullable":{}}}"#,
            string(&c.name),
            id(c.id),
            column_type(&c.ty, c.collation),
            c.nullable
        );
    }
    out.push_str(r#"],"primary_key":["#);
    for (i, k) in schema.primary_key().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&string(k));
    }
    out.push_str(r#"],"indexes":["#);
    for (i, ix) in schema.indexes().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"name":{},"id":{},"unique":{},"keys":["#,
            string(&ix.name),
            id(ix.id),
            ix.unique
        );
        for (j, k) in ix.key.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"col":{},{}}}"#,
                string(&k.name),
                order(k.direction, k.nulls)
            );
        }
        out.push(']');
        if let Some(e) = &ix.elements {
            elements(out, e);
        }
        out.push_str(r#","include":["#);
        for (j, c) in ix.included.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(&string(&c.name));
        }
        out.push_str("]}");
    }
    out.push_str(r#"],"vector_indexes":["#);
    for (i, v) in schema.vector_indexes().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let column = v.column.name.as_str();
        let _ = write!(
            out,
            r#"{{"name":{},"id":{},"col":{},"metric":{}}}"#,
            string(&v.name),
            id(v.id),
            string(column),
            string(&v.metric.to_string())
        );
    }
    out.push_str("]}");
}

/// The description of the store that `tx` sees (CU20), in the lowest version that has its constructs: `store/1.2` when
/// a table has a vector index (VQ14), else `store/1.1` when one has a multi-entry index (TJ19), `store/1` otherwise.
pub fn describe_store(tx: &dyn QueryTx) -> Result<String> {
    let mut names = tx.table_names()?;
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let schemas = (names.iter())
        .map(|name| tx.table_schema(name))
        .collect::<Result<Vec<_>>>()?;
    let multi_entry = (schemas.iter()).any(|s| s.indexes().iter().any(|i| i.is_multi_entry()));
    let vector = (schemas.iter()).any(|s| !s.vector_indexes().is_empty());
    let release = [
        (multi_entry, version::added("elements")),
        (vector, version::added(version::VECTOR_INDEX_METRIC)),
    ]
    .into_iter()
    .filter_map(|(has, release)| has.then_some(release))
    .fold(version::FIRST, usize::max);
    let mut out = format!(
        r#"{{"krummi":{},"tables":["#,
        string(&version::written(Kind::Store, release))
    );
    for (i, (name, schema)) in names.iter().zip(&schemas).enumerate() {
        if i > 0 {
            out.push(',');
        }
        table(&mut out, name, schema);
    }
    out.push_str("]}");
    Ok(out)
}
