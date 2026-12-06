//! The bounded execution of an execution document (PE15 of the plans and explain PRD) and its `result/1` document, the
//! canonical output of a result for agents and tools: its columns, its rows in the forms Krummi writes (CU6, PE17) and
//! whether the statement had more rows than the maximum.

use krummi::query::{ExecuteOptions, Origin, QueryTx, ResultColumn, Row};
use krummi::{Detail, ErrorKind, QueryError, Result};

use crate::store::column_type;
use crate::values;

/// The most rows a bounded execution returns (PE15).
pub const MAX_BOUNDED_ROWS: u64 = 10_000;

/// Executes the `execution/1` or `execution/1.1` document `document` in `tx` as [`execute`](crate::execute) does, with
/// at most `max_rows` rows, and writes its `result/1` document (PE15): `columns`, the result's columns as the cursor
/// describes them with the type descriptor of `store/1`; `rows`, each one the list of its values in the order of
/// `columns` and in the forms Krummi writes (CU6, PE17), in the cursor's order; and `truncated`, true when the
/// statement, with its own `limit`, had more than `max_rows` rows. A `max_rows` above [`MAX_BOUNDED_ROWS`] fails with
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
    if truncated {
        cursor.end_bounded();
    }
    let mut out = String::from("{\"krummi\":\"result/1\",\"columns\":");
    write_columns(&mut out, &columns);
    out.push_str(",\"rows\":[");
    for (at, row) in rows.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(row);
    }
    out.push_str(&format!("],\"truncated\":{truncated}}}"));
    Ok(out)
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

/// The row `row`, of a result with `columns`, as the list of its values in the forms of `result/1` (CU6, PE17).
pub(crate) fn row_text(row: &Row<'_, '_>, columns: &[ResultColumn]) -> String {
    let mut out = String::from("[");
    for (at, c) in columns.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        let value = row.value(at).expect("a value per column");
        out.push_str(&values::write_typed(&value, &c.ty));
    }
    out.push(']');
    out
}
