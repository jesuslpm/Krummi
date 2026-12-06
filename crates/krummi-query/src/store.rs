//! The description of a store, `store/1` (CU20 of the single-table queries PRD): its tables in the order of their
//! names' bytes, each with its identity, schema version and state tokens, its columns in schema order with their
//! descriptors, its primary key, its indexes and its vector indexes. Only Krummi writes it.

use std::fmt::Write as _;

use krummi::Result;
use krummi::query::QueryTx;
use krummi::table::value::{ColumnType, UuidOrder, VectorElement};
use krummi::table::{Collation, Direction, Nulls, TableSchema};

use crate::values::string;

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
            match v.element {
                VectorElement::F32 => "f32",
                VectorElement::F16 => "f16",
                VectorElement::I8 => "i8",
                VectorElement::Bit => "bit",
            },
            v.dimension,
            v.cosine
        ),
        ColumnType::Json => r#"{"type":"json"}"#.to_owned(),
        other => format!(r#"{{"type":"{other}"}}"#),
    }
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
                r#"{{"col":{},"desc":{},"nulls":"{}"}}"#,
                string(&k.name),
                k.direction == Direction::Descending,
                match k.nulls {
                    Nulls::First => "first",
                    Nulls::Last => "last",
                }
            );
        }
        out.push_str(r#"],"include":["#);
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
            r#"{{"name":{},"id":{},"col":{}}}"#,
            string(&v.name),
            id(v.id),
            string(column)
        );
    }
    out.push_str("]}");
}

/// The description of the store that `tx` sees, `store/1` (CU20).
pub fn describe_store(tx: &dyn QueryTx) -> Result<String> {
    let mut names = tx.table_names()?;
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let mut out = String::from(r#"{"krummi":"store/1","tables":["#);
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        table(&mut out, name, &tx.table_schema(name)?);
    }
    out.push_str("]}");
    Ok(out)
}
