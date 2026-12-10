//! The bounded execution of an execution document (PE15 of the plans and explain PRD) and its `result` document, the
//! canonical output of a result for agents and tools: its columns, its rows in the forms Krummi writes (CU6, PE17, and
//! VQ14 of the vectors in queries PRD for an `i8` vector), whether the statement had more rows than the maximum and, for
//! a statement with a `nearest`, whether the result was exact (VQ11). The versions of `result` and `comparison`, which
//! the rows of both decide, are here too.

use krummi::query::{
    ExecuteOptions, Op, Operator, Origin, Output, QueryTx, ResultColumn, Row, Statement,
};
use krummi::table::value::{ColumnType, Value, VectorElement};
use krummi::{Detail, ErrorKind, QueryError, Result};

use crate::store::column_type;
use crate::values;

/// The most rows a bounded execution returns (PE15).
pub const MAX_BOUNDED_ROWS: u64 = 10_000;

/// Executes the execution document `document` in `tx` as [`execute`](crate::execute) does, with at most `max_rows`
/// rows, and writes its `result` document (PE15): `columns`, the result's columns as the cursor describes them with the
/// type descriptor of `store/1`; `rows`, each one the list of its values in the order of `columns` and in the forms
/// Krummi writes (CU6, PE17), in the cursor's order; `truncated`, true when the statement, with its own `limit`, had
/// more than `max_rows` rows; and, when the statement has a `nearest`, `exact`, whether no `nearest` took the
/// approximate path, as the cursor says it (VQ11), also when the result was cut. It is written at the lowest version
/// that has its members ([`result_version`]). A `max_rows` above [`MAX_BOUNDED_ROWS`] fails with
/// invalid options, checked as the other options of the execution are (CU14): after the document is prepared and
/// before it executes. To know whether there are more rows, it reads one row past `max_rows`, so one row when
/// `max_rows` is 0; a failure of the execution, also when reading that row, fails the call, without the rows read.
/// When the store has an execution sink, the execution's record has the origin `bounded`, and says finished also when
/// it stopped at its maximum (PE21).
pub fn execute_bounded(
    tx: &dyn QueryTx,
    document: impl AsRef<[u8]>,
    max_rows: u64,
    options: &ExecuteOptions,
) -> Result<String> {
    let prepared = crate::prepare_execution(tx, document.as_ref(), options)?;
    if max_rows > MAX_BOUNDED_ROWS {
        return Err(QueryError::new(
            ErrorKind::InvalidOptions,
            format!(
                "the maximum of rows of a bounded execution, {max_rows}, is not from 0 to {MAX_BOUNDED_ROWS}"
            ),
        )
        .expected(Detail::text(format!("from 0 to {MAX_BOUNDED_ROWS}")))
        .found(Detail::text(max_rows.to_string()))
        .into());
    }
    let mut cursor =
        (prepared.statement).execute_as(tx, &prepared.args, &prepared.options, Origin::Bounded)?;
    let columns = cursor.columns().to_vec();
    let mut rows = Vec::new();
    let mut truncated = false;
    while let Some(row) = cursor.next()? {
        if rows.len() as u64 == max_rows {
            truncated = true;
            break;
        }
        rows.push(row_text(&row, &columns));
    }
    // The cursor was read, so it knows; were it not, the result would not claim to be exact.
    let exact = has_nearest(&prepared.statement).then(|| cursor.exact().unwrap_or(false));
    if truncated {
        cursor.end_bounded();
    }
    let mut out = format!(
        "{{\"krummi\":\"{}\",\"columns\":",
        result_version(exact.is_some(), &columns)
    );
    write_columns(&mut out, &columns);
    out.push_str(",\"rows\":[");
    for (at, row) in rows.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(row);
    }
    out.push_str(&format!("],\"truncated\":{truncated}"));
    if let Some(exact) = exact {
        out.push_str(&format!(",\"exact\":{exact}"));
    }
    out.push('}');
    Ok(out)
}

/// Whether `columns` have an `i8` vector column, whose values `result/1.1` and `comparison/1.1` write with their scale
/// (VQ14 of the vectors in queries PRD): the construct of 17.4 that the rows of both documents may have.
fn scaled_vectors(columns: &[ResultColumn]) -> bool {
    (columns.iter())
        .any(|c| matches!(c.ty, ColumnType::Vector(v) if v.element == VectorElement::I8))
}

/// The version of a `result` document (VQ14 of the vectors in queries PRD): the lowest that has its constructs, so that
/// the results of 17.1 to 17.3 keep their bytes. `result/1.1` adds `exact`, which the document has when `with_exact`,
/// and writes an `i8` vector with its scale, which a result with such a column among `columns` needs.
pub(crate) fn result_version(with_exact: bool, columns: &[ResultColumn]) -> &'static str {
    if with_exact || scaled_vectors(columns) {
        "result/1.1"
    } else {
        "result/1"
    }
}

/// The version of a `comparison` document (VQ14): `comparison/1.1`, which writes an `i8` vector with its scale, when
/// one of the compared results, whose columns `results` gives, has an `i8` vector column; `comparison/1` otherwise.
pub(crate) fn comparison_version<'c>(
    results: impl IntoIterator<Item = &'c [ResultColumn]>,
) -> &'static str {
    if results.into_iter().any(scaled_vectors) {
        "comparison/1.1"
    } else {
        "comparison/1"
    }
}

/// Whether `statement` has a `nearest` (VQ5, VQ8 of the vectors in queries PRD), whose result may be approximate.
pub(crate) fn has_nearest(statement: &Statement) -> bool {
    fn operator(o: &Operator) -> bool {
        matches!(o.op, Op::Nearest { .. }) || o.op.inputs().iter().any(operator)
    }
    match (statement.query(), statement.plan()) {
        (Some(query), _) => matches!(
            &query.chain.output,
            Output::Rows {
                nearest: Some(_),
                ..
            }
        ),
        (None, Some(plan)) => operator(&plan.root),
        (None, None) => false,
    }
}

/// Writes `columns` as `result/1` describes them: `{"name", "type", "nullable"}` each, with the type descriptor of
/// `store/1`.
pub(crate) fn write_columns(out: &mut String, columns: &[ResultColumn]) {
    out.push('[');
    for (at, c) in columns.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"name\":{},\"type\":{},\"nullable\":{}}}",
            values::string(&c.name),
            column_type(&c.ty, c.collation),
            c.nullable
        ));
    }
    out.push(']');
}

/// The row `row`, of a result with `columns`, as the list of its values in the forms of `result` (CU6, PE17, VQ14).
pub(crate) fn row_text(row: &Row<'_, '_>, columns: &[ResultColumn]) -> String {
    values_text(|at| row.value(at).expect("a value per column"), columns)
}

/// The values of a row of a result with `columns`, the one at each position that `value` gives, as the list of their
/// forms in `result` (CU6, PE17, VQ14).
pub(crate) fn values_text<'v>(
    value: impl Fn(usize) -> Value<'v>,
    columns: &[ResultColumn],
) -> String {
    let mut out = String::from("[");
    for (at, c) in columns.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&values::write_typed(&value(at), &c.ty));
    }
    out.push(']');
    out
}
