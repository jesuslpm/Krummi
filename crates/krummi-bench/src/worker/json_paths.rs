//! The JSON path loads W36 and W37, which only Krummi runs (TJ20 of queries-text-json.prd.md), and their direct
//! operation and floor, which their process measures beside them.
//!
//! W36's process builds, before its first repetition and outside every measured time, the table [`DOCS`] of
//! [`crate::json_data`] (a `u64` key `id` and a JSON column `doc` with class M documents) and the table [`TEXTS`] with
//! the same keys and the same texts in a `string` column, in writes of 1,000 rows; then, in each repetition, with the
//! statements prepared once when the store opens ([`EARLY`] and [`LATE`]), and each measure in a read of its own:
//!
//! 1. W36: the statement that keeps the rows whose `a`, read as `i64`, is [`PATH_VALUE`], projecting `id`, executed
//!    once, reading every row of its cursor; then its direct operation: a scan of [`DOCS`] that reads `a` from each
//!    document with the navigation of 7.5 ([`direct`]).
//! 2. W37: the same with `z`, the last property.
//! 3. The floor: a scan of [`TEXTS`] that reads the text of every row ([`floor`]), once for both loads, printed for each.
//!
//! Each measure counts the rows of the table as its operations. The statement and the direct operation must give the
//! number of keys and the checksum of [`json_data::expected_keys`], and the floor the bytes the load wrote.

use std::borrow::Cow;

use krummi::table::json::Json;
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, Schema, TableMode};
use krummi_query::{PreparedColumn, Statement};

use super::{Context, Measured, check_count, check_sum, timed};
use crate::engines::{self, Result, Tree, cause};
use crate::json_data::{self, PATH_VALUE};
use crate::workload::{BATCH, Load, Side, params};

type Krummi = engines::krummi::Store;

/// The table of JSON documents.
pub const DOCS: &str = "docs";
/// The table of the floor: the same rows with the text in a `string` column.
pub const TEXTS: &str = "texts";

/// W36's statement: the `id` of the rows whose first property `a`, read as `i64`, is the parameter 0.
pub const EARLY: &str = r#"{"krummi":"query/1.1","table":"docs","params":[{"type":"i64"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"eq","col":"doc","path":["a"],"read":{"type":"i64"},"value":{"param":0}},"input":{"op":"scan"}}}}"#;

/// W37's statement: as [`EARLY`] with the last property, `z`.
pub const LATE: &str = r#"{"krummi":"query/1.1","table":"docs","params":[{"type":"i64"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"eq","col":"doc","path":["z"],"read":{"type":"i64"},"value":{"param":0}},"input":{"op":"scan"}}}}"#;

/// The statement of a JSON path load.
pub fn statement_of(load: Load) -> &'static str {
    match load {
        Load::W36 => EARLY,
        Load::W37 => LATE,
        _ => panic!("{load:?} is not a JSON path load"),
    }
}

/// A statement whose result is the `u64` key `id` alone, with that column prepared.
#[derive(Debug)]
pub struct KeyStatement {
    pub statement: Statement,
    id: PreparedColumn<u64>,
}

/// `document` prepared in a read of its own; its result must be the column `id` alone.
pub fn prepare(store: &krummi::Store, document: &str) -> Result<KeyStatement> {
    let tx = store.read().map_err(cause)?;
    let statement = krummi_query::prepare(&tx, document).map_err(cause)?;
    let names: Vec<String> = statement.columns().into_iter().map(|c| c.name).collect();
    if names != ["id"] {
        return Err(format!(
            "la consulta da las columnas {names:?} y se esperaba [\"id\"]"
        ));
    }
    Ok(KeyStatement {
        id: statement.column(0).map_err(cause)?,
        statement,
    })
}

/// Executes `statement` once, in a read of its own, with `value` as its parameter 0, and reads every row of its
/// cursor: the number of rows and the wrapping sum of their keys.
pub fn query_keys(
    store: &krummi::Store,
    statement: &KeyStatement,
    value: Value<'_>,
) -> Result<(u64, u64)> {
    let tx = store.read().map_err(cause)?;
    let mut args = statement.statement.args();
    args.set(0, value).map_err(cause)?;
    let mut cursor = (statement.statement)
        .execute(&tx, &args, &krummi_query::ExecuteOptions::default())
        .map_err(cause)?;
    let (mut count, mut sum) = (0u64, 0u64);
    while let Some(row) = cursor.next().map_err(cause)? {
        let id = row.get(&statement.id).ok_or("una fila sin id")?;
        sum = sum.wrapping_add(id);
        count += 1;
    }
    Ok((count, sum))
}

/// The direct operation of a JSON path load: a scan of [`DOCS`] with 7.1 that reads the root property `name` of every
/// document with 7.5's navigation, as `i64`, and keeps the rows where it is `value`: their number and the wrapping sum
/// of their keys.
pub fn direct(store: &krummi::Store, name: &str, value: i64) -> Result<(u64, u64)> {
    let tx = store.read().map_err(cause)?;
    let table = tx.open_table(DOCS).map_err(cause)?;
    let mut rows = tx.range_rows(&table, &[], ..).map_err(cause)?;
    let (mut count, mut sum) = (0u64, 0u64);
    while let Some(row) = rows.next_row().map_err(cause)? {
        let doc = row.json(1).ok_or("un documento nulo")?;
        let found = doc.document().and_then(|d| d.get(name)?.as_i64());
        if found == Some(value) {
            sum = sum.wrapping_add(row.u64(0).ok_or("una fila sin id")?);
            count += 1;
        }
    }
    Ok((count, sum))
}

/// The floor: a scan of [`TEXTS`] that reads the text of every row: the number of rows and of bytes of text.
pub fn floor(store: &krummi::Store) -> Result<(u64, u64)> {
    let tx = store.read().map_err(cause)?;
    let table = tx.open_table(TEXTS).map_err(cause)?;
    let mut rows = tx.range_rows(&table, &[], ..).map_err(cause)?;
    let (mut count, mut bytes) = (0u64, 0u64);
    while let Some(row) = rows.next_row().map_err(cause)? {
        bytes += row.text(1).ok_or("un texto nulo")?.len() as u64;
        count += 1;
    }
    Ok((count, bytes))
}

/// The schema of [`DOCS`] (`doc` of type `json`) or [`TEXTS`] (`string`): the key `id` and the not nullable `doc`.
fn schema(doc: ColumnType) -> Schema {
    Schema::new(
        vec![
            Column::new("id", ColumnType::U64).not_null(),
            Column::new("doc", doc).not_null(),
        ],
        &["id"],
    )
}

/// Fills an empty `store` with the `rows` documents of [`json_data::path_documents`] in [`DOCS`] and, with `texts`, the
/// same texts in [`TEXTS`], in writes of 1,000 rows; returns the bytes of the texts.
pub fn load(store: &krummi::Store, rows: u64, texts: bool) -> Result<u64> {
    let mut tables = vec![(DOCS, schema(ColumnType::Json))];
    if texts {
        tables.push((TEXTS, schema(ColumnType::String)));
    }
    let mut documents = json_data::path_documents(rows).peekable();
    let mut bytes = 0u64;
    while documents.peek().is_some() {
        let mut tx = store.write().map_err(cause)?;
        let opened = tables
            .iter()
            .map(|(name, schema)| tx.open_table_with(name, TableMode::OpenOrCreate(schema)))
            .collect::<krummi::Result<Vec<_>>>()
            .map_err(cause)?;
        for (k, text) in documents.by_ref().take(BATCH as usize) {
            bytes += text.len() as u64;
            let doc = Value::Json(Json::new(text.as_str()));
            tx.insert_row(&opened[0], &[("id", Value::U64(k)), ("doc", doc)])
                .map_err(cause)?;
            if let Some(texts) = opened.get(1) {
                let text = Value::String(Cow::Borrowed(text.as_str()));
                tx.insert_row(texts, &[("id", Value::U64(k)), ("doc", text)])
                    .map_err(cause)?;
            }
        }
        tx.commit().map_err(cause)?;
    }
    Ok(bytes)
}

/// What W36's process prepares when its store opens: the tables, their bytes of text and the statement of each load.
struct Prepared {
    bytes: u64,
    statements: Vec<KeyStatement>,
}

/// Runs W36's process: W36 and W37, each with its direct operation, and the floor.
pub(super) fn run(cx: &Context) -> Result<()> {
    let n = params(cx.load, cx.scale).entries;
    let loads = cx.load.printed();
    let mut expected = Vec::new();
    for &load in loads {
        cx.data(load, json_data::digest(load.number(), n))?;
        expected.push(json_data::expected_keys(
            json_data::property(load.number()),
            n,
        ));
    }
    let mut repetition = 0;
    cx.read_only_prepared::<Krummi, _>(
        Tree::Normal,
        |store| {
            let store = store.inner();
            let bytes = load(store, n, true)?;
            let statements = loads
                .iter()
                .map(|&load| prepare(store, statement_of(load)))
                .collect::<Result<_>>()?;
            Ok(Prepared { bytes, statements })
        },
        |store, prepared| {
            let store = store.inner();
            let mut measured: Measured = Vec::new();
            for (i, &load) in loads.iter().enumerate() {
                let statement = &prepared.statements[i];
                let name = json_data::property(load.number());
                let query = || -> Result<std::time::Duration> {
                    let (keys, time) =
                        timed(|| query_keys(store, statement, Value::I64(PATH_VALUE)))?;
                    check_keys(expected[i], keys)?;
                    Ok(time)
                };
                let reference = || -> Result<std::time::Duration> {
                    let (keys, time) = timed(|| direct(store, name, PATH_VALUE))?;
                    check_keys(expected[i], keys)?;
                    Ok(time)
                };
                // The statement and its direct operation read the same pages: which goes first alternates with the
                // repetition, so that a warmer cache does not favor the same side of the threshold every time.
                let (query_time, direct_time) = if repetition % 2 == 0 {
                    let query_time = query()?;
                    (query_time, reference()?)
                } else {
                    let direct_time = reference()?;
                    (query()?, direct_time)
                };
                measured.push((load, n, query_time));
                cx.side(repetition, load, Side::Direct, n, direct_time)?;
            }
            let ((rows, bytes), time) = timed(|| floor(store))?;
            check_count(n, rows)?;
            check_sum(prepared.bytes, bytes)?;
            for &load in loads {
                cx.side(repetition, load, Side::Floor, n, time)?;
            }
            repetition += 1;
            Ok(measured)
        },
    )
}

/// Checks the number of keys and their checksum against `expected`.
fn check_keys(expected: (u64, u64), (count, sum): (u64, u64)) -> Result<()> {
    check_count(expected.0, count)?;
    check_sum(expected.1, sum)
}
