//! The text operations of the queries (TJ2–TJ4, TJ12, TJ18, TJ19 and TJ22 of the text and JSON conditions PRD):
//! AC-TJ1 and AC-TJ2 (`prefix` and `like` over the three collations and `bytes`, against a reference model, with the
//! invalid pattern at admission and the cost of `like`), AC-TJ7 (their normalized form), AC-TJ8 (their type errors)
//! and AC-TJ14 (the versions of the documents that have them).

mod support;

use std::borrow::Cow;

use krummi::query::Explain;
use krummi::table::collation::fold;
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ErrorKind, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::{DocumentKind, ExecuteOptions, json_schema};
use support::documents::plan_refs_of;
use support::{member, rows, s, schema::valid};

/// The texts of the rows of `w`, by `id`; `None` is a null. The same text is in its `binary`, `ci` and `ci_ai`
/// columns.
const TEXTS: [Option<&str>; 16] = [
    Some("Jose"),
    Some("Josefa"),
    Some("JOSE"),
    Some("josefa"),
    Some("José"),
    Some("JOSÉ"),
    // `José` decomposed: `e` and a combining acute accent.
    Some("Jose\u{301}"),
    Some("Straße"),
    Some("STRASSE"),
    Some("x%y"),
    Some("a_b"),
    Some("back\\slash"),
    Some(""),
    None,
    Some("ǅungla"),
    Some("añoA"),
];

/// The long text of the row [`LONG`], past the 2,048 bytes of a key.
fn long_text() -> String {
    "Q".repeat(2_500)
}

const LONG: i64 = 16;

/// The `bytes` of the row `id`.
fn raw(id: i64) -> Value<'static> {
    match id % 5 {
        0 => Value::Bytes(Cow::Owned(vec![1, 2, 3])),
        1 => Value::Bytes(Cow::Owned(vec![1, 2])),
        2 => Value::Bytes(Cow::Owned(Vec::new())),
        3 => Value::Bytes(Cow::Owned(vec![0xff, 1])),
        _ => Value::Null,
    }
}

/// A store with `w (id i64 key, b string, ci string ci, ai string ci_ai, raw bytes, n i32)` holding [`TEXTS`], the row
/// [`LONG`], and the empty table `e` of the same columns.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("b", ColumnType::String),
            Column::new("ci", ColumnType::String).with_collation(Collation::Ci),
            Column::new("ai", ColumnType::String).with_collation(Collation::CiAi),
            Column::new("raw", ColumnType::Bytes),
            Column::new("n", ColumnType::I32),
        ],
        &["id"],
    );
    let w = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    write
        .open_table_with("e", TableMode::CreateNew(&schema))
        .unwrap();
    let long = long_text();
    let texts = (TEXTS.iter().copied()).chain([Some(long.as_str())]);
    for (id, text) in texts.enumerate() {
        let id = id as i64;
        let text = text.map_or(Value::Null, s);
        write
            .insert_row(
                &w,
                &[
                    ("id", Value::I64(id)),
                    ("b", text.clone()),
                    ("ci", text.clone()),
                    ("ai", text),
                    ("raw", raw(id)),
                    ("n", Value::I32(id as i32)),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

/// The text of the row `id`.
fn text(id: i64) -> Option<String> {
    if id == LONG {
        return Some(long_text());
    }
    TEXTS[id as usize].map(str::to_owned)
}

const COLUMNS: [(&str, Collation); 3] = [
    ("b", Collation::Binary),
    ("ci", Collation::Ci),
    ("ai", Collation::CiAi),
];

/// A `query/1.1` over `table` with the declarations `params` and the filter `predicate`, projecting `id`.
fn query(table: &str, params: &str, predicate: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"{table}","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// An `execution/1.2` of `statement` with `args`.
fn execution(statement: &str, args: &str) -> String {
    format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
}

/// The ids of the rows of the execution document `doc`, ascending.
fn ids(store: &Store, doc: &str) -> Vec<i64> {
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    let mut out: Vec<i64> = (rows(&mut cursor).iter())
        .map(|r| match r[0] {
            Value::I64(id) => id,
            _ => unreachable!(),
        })
        .collect();
    out.sort_unstable();
    out
}

/// The ids `op` over the text column `col` with the `string` value `value` gives.
fn text_ids(store: &Store, op: &str, col: &str, value: &str) -> Vec<i64> {
    let predicate = format!(r#"{{"op":"{op}","col":"{col}","value":{{"param":0}}}}"#);
    let args = format!("[{}]", krummi_query::value_text(&s(value)));
    ids(
        store,
        &execution(&query("w", r#"{"type":"string"}"#, &predicate), &args),
    )
}

/// The ids whose text makes `matches` true, by the reference model.
fn model_ids(matches: impl Fn(&str) -> bool) -> Vec<i64> {
    (0..=LONG)
        .filter(|&id| text(id).is_some_and(|t| matches(&t)))
        .collect()
}

fn model_prefix(collation: Collation, value: &str, prefix: &str) -> bool {
    fold(collation, value)
        .as_bytes()
        .starts_with(fold(collation, prefix).as_bytes())
}

/// A token of a `like` pattern in the reference model.
#[derive(Clone, Copy, PartialEq)]
enum Token {
    Char(char),
    One,
    Many,
}

/// The tokens of `pattern` with each literal run folded whole, or `None` for an invalid pattern.
fn tokens(collation: Collation, pattern: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut Vec<Token>| {
        out.extend(fold(collation, run).chars().map(Token::Char));
        run.clear();
    };
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(e @ ('%' | '_' | '\\')) => run.push(e),
                _ => return None,
            },
            '%' | '_' => {
                flush(&mut run, &mut out);
                out.push(if c == '%' { Token::Many } else { Token::One });
            }
            other => run.push(other),
        }
    }
    flush(&mut run, &mut out);
    Some(out)
}

/// Whether `value` matches `pattern` under `collation`, by dynamic programming over the folded value's scalars.
fn model_like(collation: Collation, value: &str, pattern: &str) -> bool {
    let t = tokens(collation, pattern).expect("a valid pattern");
    let v: Vec<char> = fold(collation, value).chars().collect();
    // m[j]: whether the tokens so far match the first j scalars.
    let mut m = vec![false; v.len() + 1];
    m[0] = true;
    for token in &t {
        let mut next = vec![false; v.len() + 1];
        for j in 0..=v.len() {
            next[j] = match token {
                Token::Many => m[j] || (j > 0 && next[j - 1]),
                Token::One => j > 0 && m[j - 1],
                Token::Char(c) => j > 0 && m[j - 1] && v[j - 1] == *c,
            };
        }
        m = next;
    }
    m[v.len()]
}

#[test]
fn ac_tj1_prefix_over_the_three_collations_matches_the_folded_forms() {
    let store = store();
    // The example of TJ2.
    assert_eq!(text_ids(&store, "prefix", "b", "Jose"), [0, 1, 6]);
    assert_eq!(text_ids(&store, "prefix", "ci", "Jose"), [0, 1, 2, 3]);
    assert_eq!(
        text_ids(&store, "prefix", "ai", "Jose"),
        [0, 1, 2, 3, 4, 5, 6]
    );
    // The empty prefix is true on every value that is not null.
    let not_null = model_ids(|_| true);
    for (col, _) in COLUMNS {
        assert_eq!(text_ids(&store, "prefix", col, ""), not_null, "{col}");
    }
    // A prefix past 2,048 folded bytes matches the long text and no other; a longer one matches nothing.
    assert_eq!(text_ids(&store, "prefix", "ci", &"q".repeat(2_100)), [LONG]);
    assert_eq!(
        text_ids(&store, "prefix", "b", &"Q".repeat(2_501)),
        Vec::<i64>::new()
    );
    for prefix in [
        "Jose", "jos", "JOSÉ", "José", "Stra", "strass", "STRASS", "x%", "a_", "back\\", "ǆ", "Dž",
        "añoa", "ano", "e\u{301}",
    ] {
        for (col, collation) in COLUMNS {
            assert_eq!(
                text_ids(&store, "prefix", col, prefix),
                model_ids(|t| model_prefix(collation, t, prefix)),
                "{prefix} on {col}"
            );
        }
    }
}

#[test]
fn ac_tj1_prefix_on_bytes_compares_byte_by_byte_and_a_null_is_unknown() {
    let store = store();
    let bytes = |prefix: &[u8], negated: bool| {
        let mut predicate = r#"{"op":"prefix","col":"raw","value":{"param":0}}"#.to_owned();
        if negated {
            predicate = format!(r#"{{"op":"not","arg":{predicate}}}"#);
        }
        let args = format!(
            "[{}]",
            krummi_query::value_text(&Value::Bytes(prefix.into()))
        );
        ids(
            &store,
            &execution(&query("w", r#"{"type":"bytes"}"#, &predicate), &args),
        )
    };
    let model = |prefix: &[u8], negated: bool| -> Vec<i64> {
        (0..=LONG)
            .filter(|&id| match raw(id) {
                Value::Bytes(b) => b.starts_with(prefix) != negated,
                _ => false,
            })
            .collect()
    };
    for prefix in [
        &[][..],
        &[1],
        &[1, 2],
        &[1, 2, 3],
        &[1, 2, 3, 4],
        &[0xff],
        &[2],
    ] {
        for negated in [false, true] {
            assert_eq!(bytes(prefix, negated), model(prefix, negated), "{prefix:?}");
        }
    }
    // A null parameter makes it unknown on every row, also under `not`.
    for predicate in [
        r#"{"op":"prefix","col":"b","value":{"param":0}}"#,
        r#"{"op":"not","arg":{"op":"prefix","col":"b","value":{"param":0}}}"#,
        r#"{"op":"like","col":"ci","value":{"param":0}}"#,
        r#"{"op":"not","arg":{"op":"like","col":"ci","value":{"param":0}}}"#,
    ] {
        let doc = execution(&query("w", r#"{"type":"string"}"#, predicate), "[null]");
        assert_eq!(ids(&store, &doc), Vec::<i64>::new(), "{predicate}");
    }
    // A null value is unknown too: `not prefix ''` keeps no row, not even the null one.
    assert_eq!(text_ids(&store, "prefix", "b", "zzz"), Vec::<i64>::new());
    let doc = execution(
        &query(
            "w",
            r#"{"type":"string"}"#,
            r#"{"op":"not","arg":{"op":"prefix","col":"b","value":{"param":0}}}"#,
        ),
        r#"[""]"#,
    );
    assert_eq!(ids(&store, &doc), Vec::<i64>::new());
}

#[test]
fn ac_tj2_like_matches_whole_values_with_wildcards_and_the_strict_escape() {
    let store = store();
    // TJ3: in `ci`, `stra_e` does not match `Straße` (folded `strasse`) and `stra__e` does.
    assert_eq!(text_ids(&store, "like", "ci", "stra_e"), Vec::<i64>::new());
    assert_eq!(text_ids(&store, "like", "ci", "stra__e"), [7, 8]);
    assert_eq!(text_ids(&store, "like", "b", "stra__e"), Vec::<i64>::new());
    // The escapes are literals; `%` and `_` alone are wildcards.
    assert_eq!(text_ids(&store, "like", "b", "x\\%y"), [9]);
    assert_eq!(text_ids(&store, "like", "b", "x%y"), [9]);
    assert_eq!(text_ids(&store, "like", "b", "a\\_b"), [10]);
    assert_eq!(text_ids(&store, "like", "b", "back\\\\slash"), [11]);
    assert_eq!(text_ids(&store, "like", "b", ""), [12]);
    assert_eq!(text_ids(&store, "like", "b", "Jose"), [0]);
    assert_eq!(text_ids(&store, "like", "ai", "jose"), [0, 2, 4, 5, 6]);
    // A character is one scalar of the folded form: `ǅ` folds to the one scalar `ǆ`.
    assert_eq!(text_ids(&store, "like", "ci", "_ungla"), [14]);
    for pattern in [
        "Jose",
        "Jos_",
        "Jos%",
        "%se%",
        "%",
        "_",
        "",
        "J%a",
        "x\\%y",
        "a\\_b",
        "back\\\\slash",
        "stra_e",
        "stra__e",
        "%a%a%b",
        "\\%%",
        "%\\_%",
        "%\\\\%",
        "j_s_",
        "%É",
        "%é",
        "%e",
        "_____",
        "%A",
        "q%",
        "%Q",
        "%ss%",
        "%ß%",
        "ǆ%",
        "a%o%",
    ] {
        for (col, collation) in COLUMNS {
            assert_eq!(
                text_ids(&store, "like", col, pattern),
                model_ids(|t| model_like(collation, t, pattern)),
                "{pattern} on {col}"
            );
        }
    }
}

/// The error of executing `doc` over `store`, which gives no cursor.
fn execution_error(store: &Store, doc: &str) -> krummi::Error {
    let read = store.read().unwrap();
    krummi_query::execute(&read, doc, &ExecuteOptions::default())
        .err()
        .unwrap_or_else(|| panic!("{doc} executes"))
}

fn assert_invalid_pattern(error: &krummi::Error, path: &str, pattern: &str) {
    let q = error.query().expect("a query error");
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
    assert_eq!(q.code, None);
    assert_eq!(q.path.as_deref(), Some(path));
    assert_eq!(q.found, Some(Detail::text(pattern)));
    assert_eq!(q.expected, Some(Detail::text("\\ followed by %, _ or \\")));
}

#[test]
fn ac_tj2_an_invalid_pattern_fails_at_admission_even_over_an_empty_table() {
    let store = store();
    let like = r#"{"op":"like","col":"b","value":{"param":0}}"#;
    for (pattern, json) in [
        ("abc\\", r#"["abc\\"]"#),
        ("a\\b", r#"["a\\b"]"#),
        ("\\", r#"["\\"]"#),
        ("%\\x%", r#"["%\\x%"]"#),
    ] {
        for table in ["w", "e"] {
            let doc = execution(&query(table, r#"{"type":"string"}"#, like), json);
            let error = execution_error(&store, &doc);
            assert_invalid_pattern(&error, "/statement/root/input/predicate", pattern);
        }
    }
    // Under `not` and inside an `and`, the path is its expression's.
    let nested = format!(
        r#"{{"op":"and","args":[{{"op":"eq","col":"n","value":{{"param":1}}}},{{"op":"not","arg":{like}}}]}}"#
    );
    let doc = execution(
        &query("e", r#"{"type":"string"},{"type":"i32"}"#, &nested),
        r#"["a\\",1]"#,
    );
    assert_invalid_pattern(
        &execution_error(&store, &doc),
        "/statement/root/input/predicate/args/1/arg",
        "a\\",
    );
}

#[test]
fn ac_tj2_the_invalid_pattern_is_checked_with_count_and_offset_in_document_order_before_the_budgets()
 {
    let store = store();
    let like = r#"{"op":"like","col":"b","value":{"param":0}}"#;
    let params = r#"{"type":"string"},{"type":"u64"}"#;
    // The `count` is read before the filter: its null wins.
    let count_first = format!(
        r#"{{"krummi":"query/1.1","table":"e","params":[{params}],"root":{{"op":"limit","count":{{"param":1}},"input":{{"op":"filter","predicate":{like},"input":{{"op":"scan"}}}}}}}}"#
    );
    let error = execution_error(&store, &execution(&count_first, r#"["a\\",null]"#));
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/statement/root")
    );
    // The filter is read before the `count` that follows its `input`: the pattern wins.
    let filter_first = format!(
        r#"{{"krummi":"query/1.1","table":"e","params":[{params}],"root":{{"op":"limit","input":{{"op":"filter","predicate":{like},"input":{{"op":"scan"}}}},"count":{{"param":1}}}}}}"#
    );
    assert_invalid_pattern(
        &execution_error(&store, &execution(&filter_first, r#"["a\\",null]"#)),
        "/statement/root/input/predicate",
        "a\\",
    );
    // Before the budget of an `in` list.
    let both =
        format!(r#"{{"op":"and","args":[{{"op":"in","col":"n","values":{{"param":1}}}},{like}]}}"#);
    let doc = format!(
        r#"{{"krummi":"execution/1.2","statement":{},"args":["a\\",[1,2,3]],"limits":{{"max_lookup_points":"1"}}}}"#,
        query(
            "e",
            r#"{"type":"string"},{"type":"list","element":{"type":"i32"}}"#,
            &both
        )
    );
    assert_invalid_pattern(
        &execution_error(&store, &doc),
        "/statement/root/input/predicate/args/1",
        "a\\",
    );
}

#[test]
fn ac_tj2_an_invalid_pattern_fails_a_plan_and_an_explanation_with_values() {
    let store = store();
    let read = store.read().unwrap();
    let q = query(
        "w",
        r#"{"type":"string"}"#,
        r#"{"op":"like","col":"b","value":{"param":0}}"#,
    );
    let statement = krummi_query::prepare(&read, &q).unwrap();
    let mut args = statement.args();
    krummi_query::set_args(&mut args, r#"["a\\"]"#).unwrap();
    let error = krummi_query::explain(&read, &statement, Explain::WithValues(&args))
        .err()
        .unwrap();
    assert_invalid_pattern(&error, "/root/input/predicate", "a\\");
    // The plan of the query, from its explanation, as an execution's statement.
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(explained.starts_with(r#"{"krummi":"explain/1.1","plan":{"krummi":"plan/1.1","#));
    let plan = member(&explained, "plan").unwrap();
    let error = execution_error(&store, &execution(plan, r#"["a\\"]"#));
    let path = error.query().unwrap().path.clone().unwrap();
    assert!(path.starts_with("/statement/root"), "{path}");
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(error.query().unwrap().found, Some(Detail::text("a\\")));
    // With a valid pattern, the plan gives the query's rows.
    assert_eq!(ids(&store, &execution(plan, r#"["Jose%"]"#)), [0, 1, 6]);
    let prepared = krummi_query::prepare(&read, plan).unwrap();
    let mut args = prepared.args();
    krummi_query::set_args(&mut args, r#"["a\\"]"#).unwrap();
    let error = krummi_query::explain(&read, &prepared, Explain::WithValues(&args))
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue);
    assert_eq!(error.query().unwrap().found, Some(Detail::text("a\\")));
}

#[test]
fn ac_tj7_prefix_and_like_keep_their_not_and_sort_after_in_and_before_is_null() {
    let store = store();
    let read = store.read().unwrap();
    let leaves = [
        r#"{"op":"is_null","col":"b"}"#,
        r#"{"op":"like","col":"b","value":{"param":1}}"#,
        r#"{"op":"not","arg":{"op":"prefix","col":"b","value":{"param":0}}}"#,
        r#"{"op":"prefix","col":"b","value":{"param":0}}"#,
        r#"{"op":"not","arg":{"op":"not","arg":{"op":"like","col":"b","value":{"param":1}}}}"#,
        r#"{"op":"in","col":"b","values":{"param":2}}"#,
        r#"{"op":"eq","col":"b","value":{"param":3}}"#,
        r#"{"op":"not","arg":{"op":"like","col":"b","value":{"param":1}}}"#,
        r#"{"op":"prefix","col":"ai","value":{"param":0}}"#,
    ];
    let params = r#"{"type":"string"},{"type":"string"},{"type":"list","element":{"type":"string"}},{"type":"string"}"#;
    let normalized = |order: &[usize]| {
        let args: Vec<&str> = order.iter().map(|&i| leaves[i]).collect();
        let predicate = format!(r#"{{"op":"and","args":[{}]}}"#, args.join(","));
        krummi_query::validate(&read, query("w", params, &predicate)).unwrap()
    };
    let forward = normalized(&[0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let backward = normalized(&[8, 7, 6, 5, 4, 3, 2, 1, 0]);
    assert_eq!(forward, backward);
    assert!(
        forward.starts_with(r#"{"krummi":"query/1.1","#),
        "{forward}"
    );
    let expected = concat!(
        r#""predicate":{"op":"and","args":["#,
        r#"{"op":"prefix","col":"ai","value":{"param":0}},"#,
        r#"{"op":"eq","col":"b","value":{"param":3}},"#,
        r#"{"op":"in","col":"b","values":{"param":2}},"#,
        r#"{"op":"prefix","col":"b","value":{"param":0}},"#,
        r#"{"op":"not","arg":{"op":"prefix","col":"b","value":{"param":0}}},"#,
        r#"{"op":"like","col":"b","value":{"param":1}},"#,
        r#"{"op":"not","arg":{"op":"like","col":"b","value":{"param":1}}},"#,
        r#"{"op":"is_null","col":"b"}]}"#
    );
    assert!(forward.contains(expected), "{forward}");
    // De Morgan goes through `prefix` and `like` without rewriting them.
    let negated = krummi_query::validate(
        &read,
        query(
            "w",
            r#"{"type":"string"},{"type":"string"}"#,
            r#"{"op":"not","arg":{"op":"or","args":[{"op":"like","col":"b","value":{"param":1}},{"op":"prefix","col":"b","value":{"param":0}}]}}"#,
        ),
    )
    .unwrap();
    assert!(
        negated.contains(r#""predicate":{"op":"and","args":[{"op":"not","arg":{"op":"prefix","col":"b","value":{"param":0}}},{"op":"not","arg":{"op":"like","col":"b","value":{"param":1}}}]}"#),
        "{negated}"
    );
}

/// The error of preparing `doc` over [`store`].
fn prepare_error(doc: &str) -> krummi::Error {
    let store = store();
    let read = store.read().unwrap();
    krummi_query::prepare(&read, doc)
        .err()
        .unwrap_or_else(|| panic!("{doc} is valid"))
}

fn assert_invalid(doc: &str, code: C, path: &str, expected: &str, found: &str) {
    let error = prepare_error(doc);
    assert_eq!(error.kind(), ErrorKind::InvalidDocument, "{doc}");
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(code), "{doc}");
    assert_eq!(q.path.as_deref(), Some(path), "{doc}");
    assert_eq!(q.expected, Some(Detail::text(expected)), "{doc}");
    assert_eq!(q.found, Some(Detail::text(found)), "{doc}");
}

#[test]
fn ac_tj8_prefix_and_like_on_other_types_or_with_other_parameters_are_type_mismatches() {
    let at = "/root/input/predicate";
    let one = |ty: &str, op: &str, col: &str| {
        query(
            "w",
            ty,
            &format!(r#"{{"op":"{op}","col":"{col}","value":{{"param":0}}}}"#),
        )
    };
    let string = r#"{"type":"string"}"#;
    let bytes = r#"{"type":"bytes"}"#;
    let list = r#"{"type":"list","element":{"type":"string"}}"#;
    assert_invalid(
        &one(string, "prefix", "n"),
        C::TypeMismatch,
        at,
        "a string or bytes column",
        "prefix on a i32 column",
    );
    assert_invalid(
        &one(bytes, "like", "raw"),
        C::TypeMismatch,
        at,
        "a string column",
        "like on a bytes column",
    );
    assert_invalid(
        &one(bytes, "prefix", "b"),
        C::TypeMismatch,
        at,
        "a parameter that matches a string column",
        "prefix with a bytes parameter",
    );
    assert_invalid(
        &one(string, "prefix", "raw"),
        C::TypeMismatch,
        at,
        "a parameter that matches a bytes column",
        "prefix with a string parameter",
    );
    assert_invalid(
        &one(list, "like", "b"),
        C::TypeMismatch,
        at,
        "a parameter that matches a string column",
        "like with a list of string parameter",
    );
    assert_invalid(
        &one(r#"{"type":"i32"}"#, "like", "ci"),
        C::TypeMismatch,
        at,
        "a parameter that matches a string column",
        "like with a i32 parameter",
    );
    // The structure: its members, as a comparison's.
    let doc = query(
        "w",
        string,
        r#"{"op":"like","col":"b","values":{"param":0}}"#,
    );
    let error = prepare_error(&doc);
    assert_eq!(error.query().unwrap().code, Some(C::UnknownMember));
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/input/predicate/values")
    );
}

#[test]
fn ac_tj14_a_document_of_an_earlier_version_fails_on_prefix_and_like_as_its_reader_would() {
    let store = store();
    let read = store.read().unwrap();
    let like = r#"{"op":"like","col":"b","value":{"param":0}}"#;
    let new = query("w", r#"{"type":"string"}"#, like);
    let old = new.replace("query/1.1", "query/1");
    for doc in [old.clone(), new.replace("query/1.1", "query/1.0")] {
        let error = krummi_query::prepare(&read, &doc).err().unwrap();
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(C::UnknownOp), "{doc}");
        assert_eq!(q.path.as_deref(), Some("/root/input/predicate/op"));
        assert_eq!(
            q.expected,
            Some(Detail::text(
                "eq, lt, le, gt, ge, in, is_null, and, or or not"
            ))
        );
        assert_eq!(q.found, Some(Detail::text("like")));
    }
    let prefix = old.replace(r#""op":"like""#, r#""op":"prefix""#);
    let error = krummi_query::prepare(&read, &prefix).err().unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::UnknownOp));
    assert_eq!(error.query().unwrap().found, Some(Detail::text("prefix")));
    // `query/1.1` knows them.
    assert!(krummi_query::prepare(&read, &new).is_ok());
    // An execution of an earlier version with a statement of 17.3 fails at the statement's `krummi`.
    for version in ["execution/1", "execution/1.1"] {
        let doc = format!(r#"{{"krummi":"{version}","statement":{new},"args":["a"]}}"#);
        let error = execution_error(&store, &doc);
        let q = error.query().unwrap();
        assert_eq!(q.code, Some(C::UnsupportedVersion), "{doc}");
        assert_eq!(q.path.as_deref(), Some("/statement/krummi"));
        assert_eq!(q.expected, Some(Detail::text("query/1 at most")));
        assert_eq!(q.found, Some(Detail::text("query/1.1")));
    }
    // ... also a statement of 17.3 without its constructs, and a plan.
    let plain = format!(
        r#"{{"krummi":"execution/1","statement":{},"args":[]}}"#,
        r#"{"krummi":"query/1.1","table":"w","params":[],"root":{"op":"scan"}}"#
    );
    let error = execution_error(&store, &plain);
    assert_eq!(error.query().unwrap().code, Some(C::UnsupportedVersion));
    let statement = krummi_query::prepare(&read, &new).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    let doc = format!(r#"{{"krummi":"execution/1.1","statement":{plan},"args":["a"]}}"#);
    let error = execution_error(&store, &doc);
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(C::UnsupportedVersion));
    assert_eq!(q.path.as_deref(), Some("/statement/krummi"));
    assert_eq!(q.expected, Some(Detail::text("plan/1 at most")));
    // An `explain/1` holds the plans and queries of 17.2.
    let explained = explained.replace(r#"{"krummi":"explain/1.1""#, r#"{"krummi":"explain/1""#);
    let error = krummi_query::rewrite(&explained).err().unwrap();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(C::UnsupportedVersion));
    assert_eq!(q.path.as_deref(), Some("/plan/krummi"));
    assert_eq!(q.expected, Some(Detail::text("plan/1 at most")));
    // A `plan/1` with `like` fails as the reader of 17.2 would.
    let old_plan = plan.replace("plan/1.1", "plan/1");
    let error = krummi_query::prepare(&read, &old_plan).err().unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::UnknownOp));
    assert_eq!(error.query().unwrap().found, Some(Detail::text("like")));
}

#[test]
fn ac_tj14_krummi_writes_the_lowest_version_that_has_the_constructs_of_each_document() {
    let like = r#"{"op":"like","col":"b","value":{"param":0}}"#;
    let new = query("w", r#"{"type":"string"}"#, like);
    assert_eq!(krummi_query::rewrite(&new).unwrap(), new);
    // A `query/1.1` without the constructs of 17.3 is written as `query/1`, and its execution as `execution/1`.
    let plain = r#"{"krummi":"query/1.1","table":"w","params":[],"root":{"op":"scan"}}"#;
    let written = plain.replace("query/1.1", "query/1");
    assert_eq!(krummi_query::rewrite(plain).unwrap(), written);
    assert_eq!(
        krummi_query::rewrite(execution(plain, "[]")).unwrap(),
        format!(r#"{{"krummi":"execution/1","statement":{written},"args":[]}}"#)
    );
    // An execution whose statement is `query/1.1` is `execution/1.2`.
    let run = execution(&new, r#"["a%"]"#);
    assert_eq!(krummi_query::rewrite(&run).unwrap(), run);
    // The explanation of a query with `like`, and its plan, are of the versions of 17.3; without it, of 17.2.
    let store = store();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &new).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(explained.starts_with(r#"{"krummi":"explain/1.1","plan":{"krummi":"plan/1.1","#));
    assert!(explained.contains(r#""query":{"krummi":"query/1.1","#));
    assert_eq!(krummi_query::rewrite(&explained).unwrap(), explained);
    let plan = member(&explained, "plan").unwrap();
    assert_eq!(krummi_query::rewrite(plan).unwrap(), plan);
    let text = krummi_query::explain_text(&explained).unwrap();
    assert!(text.contains("b like $0"), "{text}");
    let eq = new.replace(r#""op":"like""#, r#""op":"eq""#);
    let statement = krummi_query::prepare(&read, &eq).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(explained.starts_with(r#"{"krummi":"explain/1","plan":{"krummi":"plan/1","#));
    assert!(explained.contains(r#""query":{"krummi":"query/1","#));
    let prefix = new.replace(r#""op":"like""#, r#""op":"prefix""#);
    let statement = krummi_query::prepare(&read, &prefix).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    let text = krummi_query::explain_text(&explained).unwrap();
    assert!(text.contains("b prefix $0"), "{text}");
    // The filter of a `prefix` estimates no fraction: it counts the rows of its input, as an upper bound.
    let nodes = member(member(&explained, "diagnostics").unwrap(), "nodes").unwrap();
    let nodes: serde_json::Value = serde_json::from_str(nodes).unwrap();
    let filter = (nodes.as_array().unwrap().iter())
        .find(|n| n["node"] == "/plan/root/input")
        .unwrap_or_else(|| panic!("{explained}"));
    assert_eq!(filter["confidence"], "upper_bound", "{explained}");
    assert_eq!(filter["est_rows"], 17.0, "{explained}");
}

#[test]
fn ac_tj14_the_documents_with_prefix_and_like_pass_their_json_schemas() {
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let (query_schema, execution_schema) =
        (schema(DocumentKind::Query), schema(DocumentKind::Execution));
    let predicate = r#"{"op":"and","args":[{"op":"prefix","col":"b","value":{"param":0}},{"op":"not","arg":{"op":"like","col":"ci","value":{"param":1}}}]}"#;
    let new = query("w", r#"{"type":"string"},{"type":"string"}"#, predicate);
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    assert!(valid(&query_schema, &value(&new)));
    let run = execution(&new, r#"["a","b%"]"#);
    assert!(valid(&execution_schema, &value(&run)));
    for older in ["execution/1", "execution/1.1"] {
        let bad = run.replace("execution/1.2", older);
        assert!(!valid(&execution_schema, &value(&bad)), "{bad}");
    }
    // A `prefix` with `values`, or without `value`, is not of the grammar.
    for bad in [
        new.replace(
            r#""op":"prefix","col":"b","value""#,
            r#""op":"prefix","col":"b","values""#,
        ),
        new.replace(r#","value":{"param":1}"#, ""),
    ] {
        assert!(!valid(&query_schema, &value(&bad)), "{bad}");
    }
    let store = store();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, &new).unwrap();
    let explained = krummi_query::explain(&read, &statement, Explain::WithoutValues).unwrap();
    assert!(valid(&schema(DocumentKind::Explain), &value(&explained)));
    let plan = member(&explained, "plan").unwrap();
    assert!(valid(&schema(DocumentKind::Plan), &value(plan)));
    assert!(valid(
        &execution_schema,
        &value(&execution(plan, r#"["a","b%"]"#))
    ));
}

#[test]
fn ac_tj2_the_cost_of_like_is_at_most_the_product_of_the_lengths() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("b", ColumnType::String),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("w", TableMode::CreateNew(&schema))
        .unwrap();
    let value = "a".repeat(100_000);
    write
        .insert_row(&t, &[("id", Value::I64(1)), ("b", s(&value))])
        .unwrap();
    write.commit().unwrap();
    let pattern = "%a%a%a%a%a%a%a%a%b";
    let doc = execution(
        &query(
            "w",
            r#"{"type":"string"}"#,
            r#"{"op":"like","col":"b","value":{"param":0}}"#,
        ),
        &format!(r#"["{pattern}"]"#),
    );
    assert_eq!(ids(&store, &doc), Vec::<i64>::new());
    let steps = krummi::query::testing::like_steps();
    assert!(steps > 0);
    assert!(
        steps <= (value.len() * pattern.len()) as u64,
        "{steps} steps"
    );
    // A match counts its steps too.
    let doc = doc.replace("%b", "%");
    assert_eq!(ids(&store, &doc), [1]);
    assert!(krummi::query::testing::like_steps() <= (value.len() * pattern.len()) as u64);
}

/// The `like` over `col` of `w` with its pattern as parameter 0, as a `query/1.1` or, with `plan`, as a `plan/1.1`
/// filtering a table scan.
fn like_statement(store: &Store, col: &str, plan: bool) -> String {
    let like = format!(r#"{{"op":"like","col":"{col}","value":{{"param":0}}}}"#);
    if !plan {
        return query("w", r#"{"type":"string"}"#, &like);
    }
    format!(
        r#"{{"krummi":"plan/1.1","refs":{},"params":[{{"type":"string"}}],"root":{{"op":"filter","predicate":{like},"input":{{"op":"table_scan","table":"w","ranges":[{{}}],"dir":"forward","cols":["id","{col}"]}}}}}}"#,
        plan_refs_of(store, "w", &["id", col], &[])
    )
}

/// The ids of the rows of `statement` with the pattern `pattern` and the memory budget `memory`, or the error of the
/// first read of its cursor; the execution itself must start.
fn like_with_memory(
    store: &Store,
    statement: &str,
    pattern: &str,
    memory: Option<u64>,
) -> krummi::Result<Vec<i64>> {
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, statement).unwrap();
    let mut args = statement.args();
    args.set(0, s(pattern)).unwrap();
    let mut options = ExecuteOptions::default();
    options.limits.memory_bytes = memory;
    let mut cursor = statement
        .execute(&read, &args, &options)
        .expect("the execution starts: its pattern is kept at its first read");
    let mut ids = Vec::new();
    loop {
        let row = match cursor.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => {
                // A cursor that failed keeps failing as misused, never reaching an untokenized pattern.
                let again = (cursor.next().map(|_| ())).expect_err(
                    "a cursor that failed fails again, as misused, without reading a row",
                );
                assert_eq!(again.kind(), ErrorKind::Misuse, "{again}");
                return Err(error);
            }
        };
        ids.push(match row.value(0).unwrap() {
            Value::I64(id) => id,
            other => panic!("{other:?}"),
        });
    }
    ids.sort_unstable();
    Ok(ids)
}

/// Codex `code-07#R1` (CU16, CF4): an empty pattern has no tokens but still takes its place among the execution's
/// patterns, so a zero budget fails its first read too; a budget that holds it reads the rows.
#[test]
fn ac_cs6_an_empty_like_pattern_still_fails_a_zero_memory_budget() {
    let store = store();
    for plan in [false, true] {
        let statement = like_statement(&store, "b", plan);
        let error = like_with_memory(&store, &statement, "", Some(0)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{plan}: {error}");
        let error = error.query().unwrap();
        assert_eq!(error.found, Some(Detail::text("memory_bytes")), "{plan}");
        like_with_memory(&store, &statement, "", Some(1 << 20)).unwrap();
    }
}

#[test]
fn ac_cs6_the_pattern_of_like_is_kept_in_the_memory_budget_of_its_execution() {
    let store = store();
    let long = long_text();
    for plan in [false, true] {
        // A 0-byte budget is zero, not "no limit" (CU16): keeping the pattern passes it, at the first read (CF4).
        for col in ["b", "ci", "ai"] {
            let statement = like_statement(&store, col, plan);
            let error =
                like_with_memory(&store, &statement, &"a".repeat(100_000), Some(0)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{col}: {error}");
            let error = error.query().unwrap();
            assert_eq!(error.found, Some(Detail::text("memory_bytes")), "{col}");
            // The path of the filter, whose pattern passed the budget.
            let filter = if plan { "/root" } else { "/root/input" };
            assert_eq!(error.path.as_deref(), Some(filter), "{col}");
        }
        // A budget that holds the pattern matches as without a budget, the long row included.
        for (col, collation) in COLUMNS {
            let statement = like_statement(&store, col, plan);
            for pattern in [long.as_str(), "%Q", "jos%", "stra__e", "%"] {
                assert_eq!(
                    like_with_memory(&store, &statement, pattern, Some(1 << 20)).unwrap(),
                    model_ids(|t| model_like(collation, t, pattern)),
                    "{col} {pattern} plan: {plan}"
                );
            }
        }
    }
}

#[test]
fn ac_tj1_the_fluent_api_writes_prefix_and_like_as_their_json() {
    use krummi_query::fluent::{col, table};
    let built = table("w")
        .filter(col("b").prefix("Jo").and(col("ci").like("stra__e").not()))
        .project(["id"]);
    assert_eq!(
        built.document(),
        r#"{"krummi":"query/1.1","table":"w","params":[{"type":"string"},{"type":"string"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"prefix","col":"b","value":{"param":0}},{"op":"not","arg":{"op":"like","col":"ci","value":{"param":1}}}]},"input":{"op":"scan"}}}}"#
    );
    let store = store();
    let read = store.read().unwrap();
    let mut cursor = built.run(&read, &ExecuteOptions::default()).unwrap();
    let mut got: Vec<i64> = (rows(&mut cursor).iter())
        .map(|r| match r[0] {
            Value::I64(id) => id,
            _ => unreachable!(),
        })
        .collect();
    got.sort_unstable();
    assert_eq!(got, [0, 1, 4, 6]);
    let bytes = table("w")
        .filter(col("raw").prefix(&[1u8, 2][..]))
        .project(["id"]);
    assert!(bytes.document().contains(r#""params":[{"type":"bytes"}]"#));
}
