//! The quantifiers `any` and `all` over the arrays of JSON columns (TJ7, TJ11, TJ12, TJ15, TJ18 and TJ19 of the text and
//! JSON conditions PRD): AC-TJ6 (their three-valued results, nested and mixing `elem` and `col`), AC-TJ7 (their
//! normalized form and bytes), AC-TJ8 (their errors), AC-TJ14 (their versions and JSON Schemas), AC-CS6 with the
//! `nodes` and `depth` budgets full of nested quantifiers, their plans and explanation, and the fluent API (TJ1).

mod support;

use krummi::query::PrepareLimits;
use krummi::table::json::{Json, JsonRead};
use krummi::table::value::{ColumnType, Value};
use krummi::{
    Collation, Column, Detail, DocumentCode as C, ErrorKind, Schema, Store, StoreOptions, TableMode,
};
use krummi_query::fluent::{all, any, col, elem, table};
use krummi_query::{DocumentKind, ExecuteOptions, json_schema};
use support::{member, rows, schema::valid};

/// The documents of the table `o`, by `id`; `None` is a null column.
const DOCS: [Option<&str>; 10] = [
    Some(r#"{"lines":[{"p":"A","c":2},{"p":"B","c":9}],"tags":["x","y"]}"#),
    Some(r#"{"lines":[{"p":"A","c":9}],"tags":[]}"#),
    Some(r#"{"lines":[],"tags":["x"]}"#),
    Some(r#"{"lines":[{"p":"A"},{"p":"B","c":1}]}"#),
    Some(r#"{"lines":"no"}"#),
    Some("{}"),
    None,
    Some("null"),
    Some(r#"{"lines":[{"p":"A","c":7,"sub":[1,2,3]},{"p":"C","c":1,"sub":[]}]}"#),
    Some("[1,2]"),
];

/// A store with `o (id i64 key, doc json, n i32)` holding [`DOCS`]; `n` is the id.
fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I32),
        ],
        &["id"],
    );
    let t = write
        .open_table_with("o", TableMode::CreateNew(&schema))
        .unwrap();
    for (id, doc) in DOCS.iter().enumerate() {
        let doc = doc.map_or(Value::Null, |d| Value::Json(Json::new(d)));
        let row = [
            ("id", Value::I64(id as i64)),
            ("doc", doc),
            ("n", Value::I32(id as i32)),
        ];
        write.insert_row(&t, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

/// A `query/1.1` of `o` projecting `id`, filtered by `predicate`, with the declarations `params`.
fn filtered(params: &str, predicate: &str) -> String {
    format!(
        r#"{{"krummi":"query/1.1","table":"o","params":[{params}],"root":{{"op":"project","columns":["id"],"input":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}}}"#
    )
}

/// The ids, ascending, of the rows of `o` that `predicate` keeps with `params` and `args`.
fn ids(store: &Store, params: &str, predicate: &str, args: &str) -> Vec<i64> {
    let doc = format!(
        r#"{{"krummi":"execution/1.2","statement":{},"args":{args}}}"#,
        filtered(params, predicate)
    );
    let read = store.read().unwrap();
    let mut cursor = krummi_query::execute(&read, &doc, &ExecuteOptions::default())
        .unwrap_or_else(|e| panic!("{doc}: {e}"));
    let mut out: Vec<i64> = (rows(&mut cursor).iter())
        .map(|r| match r[0] {
            Value::I64(id) => id,
            ref other => panic!("{other:?}"),
        })
        .collect();
    out.sort_unstable();
    out
}

/// `not` of `e`.
fn not(e: &str) -> String {
    format!(r#"{{"op":"not","arg":{e}}}"#)
}

/// A quantifier `op` over `doc` at `path` with `where`.
fn quantifier(op: &str, path: &str, condition: &str) -> String {
    format!(r#"{{"op":"{op}","col":"doc","path":{path},"where":{condition}}}"#)
}

const I64: &str = r#"{"type":"i64"}"#;
const STRING: &str = r#"{"type":"string"}"#;

#[test]
fn ac_tj6_any_and_all_give_tj11_in_three_valued_logic() {
    let store = store();
    // The same element must satisfy the whole condition: row 0 has `A` with 2 and `B` with 9.
    let a_over_5 = quantifier(
        "any",
        r#"["lines"]"#,
        r#"{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string"},"value":{"param":0}},{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":1}}]}"#,
    );
    let params = format!("{STRING},{I64}");
    assert_eq!(ids(&store, &params, &a_over_5, r#"["A","5"]"#), [1, 8]);
    // An unknown element does not count for `any`: row 3 is false. No array is unknown: rows 4 to 7.
    assert_eq!(
        ids(&store, &params, &not(&a_over_5), r#"["A","5"]"#),
        [0, 2, 3]
    );
    let c_over = |op| {
        quantifier(
            op,
            r#"["lines"]"#,
            r#"{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}"#,
        )
    };
    // `all` is true on an empty array, unknown with an unknown element and no false one, false with a false one.
    assert_eq!(ids(&store, I64, &c_over("all"), r#"["0"]"#), [0, 1, 2, 8]);
    assert_eq!(
        ids(&store, I64, &not(&c_over("all")), r#"["0"]"#),
        Vec::<i64>::new()
    );
    assert_eq!(ids(&store, I64, &c_over("all"), r#"["1"]"#), [0, 1, 2]);
    assert_eq!(ids(&store, I64, &not(&c_over("all")), r#"["1"]"#), [3, 8]);
    assert_eq!(ids(&store, I64, &c_over("any"), r#"["1"]"#), [0, 1, 8]);
    assert_eq!(ids(&store, I64, &not(&c_over("any")), r#"["1"]"#), [2, 3]);
    // `elem: []` is the element itself; `all` of an empty array is true.
    let tag = |op| {
        quantifier(
            op,
            r#"["tags"]"#,
            r#"{"op":"eq","elem":[],"read":{"type":"string"},"value":{"param":0}}"#,
        )
    };
    assert_eq!(ids(&store, STRING, &tag("any"), r#"["x"]"#), [0, 2]);
    assert_eq!(ids(&store, STRING, &tag("all"), r#"["x"]"#), [1, 2]);
    // A quantifier without a path takes the column's value as its array: only row 9 has one.
    let whole = r#"{"op":"any","col":"doc","where":{"op":"exists","elem":["p"]}}"#;
    assert_eq!(ids(&store, "", whole, "[]"), Vec::<i64>::new());
    assert_eq!(ids(&store, "", &not(whole), "[]"), [9]);
    // `in` over element operands, with its list normalized for each execution.
    let listed = quantifier(
        "any",
        r#"["lines"]"#,
        r#"{"op":"in","elem":["p"],"read":{"type":"string"},"values":{"param":0}}"#,
    );
    let list = r#"{"type":"list","element":{"type":"string"}}"#;
    assert_eq!(ids(&store, list, &listed, r#"[["C","B"]]"#), [0, 3, 8]);
}

#[test]
fn ac_tj6_nested_quantifiers_mixed_operands_and_exists_with_elem() {
    let store = store();
    // A nested quantifier takes its array with `elem`, and its `elem`s are relative to its own element.
    let nested = quantifier(
        "any",
        r#"["lines"]"#,
        r#"{"op":"any","elem":["sub"],"where":{"op":"eq","elem":[],"read":{"type":"i64"},"value":{"param":0}}}"#,
    );
    assert_eq!(ids(&store, I64, &nested, r#"["3"]"#), [8]);
    assert_eq!(ids(&store, I64, &nested, r#"["4"]"#), Vec::<i64>::new());
    // `where` may also read the row's columns with `col`.
    let mixed = quantifier(
        "any",
        r#"["lines"]"#,
        r#"{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string"},"value":{"param":0}},{"op":"gt","col":"id","value":{"param":1}}]}"#,
    );
    let params = format!("{STRING},{I64}");
    assert_eq!(ids(&store, &params, &mixed, r#"["A","5"]"#), [8]);
    assert_eq!(ids(&store, &params, &mixed, r#"["A","0"]"#), [1, 3, 8]);
    // `exists` with `elem` inside a quantifier is never unknown.
    let has_c = r#"{"op":"exists","elem":["c"]}"#;
    assert_eq!(
        ids(&store, "", &quantifier("any", r#"["lines"]"#, has_c), "[]"),
        [0, 1, 3, 8]
    );
    assert_eq!(
        ids(
            &store,
            "",
            &quantifier("any", r#"["lines"]"#, &not(has_c)),
            "[]"
        ),
        [3]
    );
}

#[test]
fn ac_tj7_quantifiers_normalize_after_the_leaves_and_write_their_members_in_order() {
    let store = store();
    let read = store.read().unwrap();
    let w = |p: usize| {
        format!(r#"{{"op":"gt","elem":["c"],"read":{{"type":"i64"}},"value":{{"param":{p}}}}}"#)
    };
    let args = [
        quantifier("all", r#"["lines"]"#, &w(0)),
        not(&quantifier("any", r#"["lines"]"#, &w(0))),
        // `where` is normalized: the `and` of the same leaf twice is that leaf.
        quantifier(
            "any",
            r#"["lines"]"#,
            &format!(r#"{{"op":"and","args":[{},{}]}}"#, w(1), w(1)),
        ),
        quantifier("any", r#"["lines"]"#, &w(0)),
        r#"{"op":"is_null","col":"n"}"#.to_owned(),
        // An equal quantifier collapses into one.
        quantifier("all", r#"["lines"]"#, &w(0)),
        // `elem` operands before `col` ones inside `where`, members in the order of TJ12.
        quantifier(
            "any",
            r#"["tags"]"#,
            r#"{"op":"or","args":[{"op":"is_null","col":"n"},{"read":{"type":"i64"},"elem":[0],"op":"is_null"}]}"#,
        ),
    ];
    let normalized = |args: &[String]| {
        let doc = filtered(
            &format!("{I64},{I64}"),
            &format!(r#"{{"op":"and","args":[{}]}}"#, args.join(",")),
        );
        let validated = krummi_query::validate(&read, &doc).unwrap();
        member(&validated, "root").unwrap().to_owned()
    };
    let expected = r#"{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"and","args":[{"op":"is_null","col":"n"},{"op":"any","col":"doc","path":["lines"],"where":{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}},{"op":"not","arg":{"op":"any","col":"doc","path":["lines"],"where":{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}}},{"op":"any","col":"doc","path":["lines"],"where":{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":1}}},{"op":"any","col":"doc","path":["tags"],"where":{"op":"or","args":[{"op":"is_null","elem":[0],"read":{"type":"i64"}},{"op":"is_null","col":"n"}]}},{"op":"all","col":"doc","path":["lines"],"where":{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}}]},"input":{"op":"scan"}}}"#;
    assert_eq!(normalized(&args), expected);
    let mut reversed = args.to_vec();
    reversed.reverse();
    assert_eq!(normalized(&reversed), expected);
    // `not` stays over a quantifier: it is never rewritten into the other one.
    let negated = not(&quantifier("all", r#"["lines"]"#, &w(0)));
    let doc = filtered(I64, &negated);
    let validated = krummi_query::validate(&read, &doc).unwrap();
    assert!(
        member(&validated, "root")
            .unwrap()
            .contains(r#""predicate":{"op":"not","arg":{"op":"all","#),
        "{validated}"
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
fn ac_tj8_each_invalid_quantifier_fails_with_its_code_path_expected_and_found() {
    let at = "/root/input/predicate";
    let exists = r#"{"op":"exists","elem":["c"]}"#;
    // `misplaced_elem`: an `elem` outside a quantifier, a quantifier with `col` inside `where`, and an `elem` next to
    // `col` or `path`.
    assert_invalid(
        &filtered("", exists),
        C::MisplacedElem,
        &format!("{at}/elem"),
        "col",
        "elem",
    );
    assert_invalid(
        &filtered(
            "",
            &quantifier(
                "any",
                r#"["lines"]"#,
                &quantifier("any", r#"["sub"]"#, exists),
            ),
        ),
        C::MisplacedElem,
        &format!("{at}/where/col"),
        "elem",
        "col",
    );
    for (member, operand) in [
        ("col", r#""elem":["c"],"col":"doc""#),
        ("path", r#""elem":["c"],"path":["c"]"#),
    ] {
        assert_invalid(
            &filtered(
                "",
                &quantifier(
                    "any",
                    r#"["lines"]"#,
                    &format!(r#"{{"op":"exists",{operand}}}"#),
                ),
            ),
            C::MisplacedElem,
            &format!("{at}/where/{member}"),
            "elem",
            member,
        );
    }
    // `invalid_path` of an `elem`: 0 to 128 steps, 1 to 128 for an `exists`.
    let long = format!("[{}]", vec!["0"; 129].join(","));
    assert_invalid(
        &filtered(
            "",
            &quantifier(
                "any",
                r#"["lines"]"#,
                &format!(r#"{{"op":"is_null","elem":{long}}}"#),
            ),
        ),
        C::InvalidPath,
        &format!("{at}/where/elem"),
        "0 to 128 steps",
        "129 steps",
    );
    assert_invalid(
        &filtered(
            "",
            &quantifier("any", r#"["lines"]"#, r#"{"op":"exists","elem":[]}"#),
        ),
        C::InvalidPath,
        &format!("{at}/where/elem"),
        "1 to 128 steps",
        "0 steps",
    );
    assert_invalid(
        &filtered(
            "",
            &quantifier("any", r#"["lines"]"#, r#"{"op":"is_null","elem":"c"}"#),
        ),
        C::WrongKind,
        &format!("{at}/where/elem"),
        "an array",
        "a string",
    );
    // Missing and unknown members.
    assert_invalid(
        &filtered("", r#"{"op":"any","col":"doc"}"#),
        C::MissingMember,
        at,
        "where",
        "no member where",
    );
    assert_invalid(
        &filtered(
            "",
            r#"{"op":"any","col":"doc","read":{"type":"i64"},"where":{"op":"exists","elem":["c"]}}"#,
        ),
        C::UnknownMember,
        &format!("{at}/read"),
        "one of op, col, elem, path, where",
        "read",
    );
    // The type phase: a quantifier over a column that is not JSON.
    assert_invalid(
        &filtered(
            "",
            r#"{"op":"all","col":"n","where":{"op":"exists","elem":["c"]}}"#,
        ),
        C::TypeMismatch,
        at,
        "a json column",
        "all on a i32 column",
    );
    // A quantifier counts for the nodes and depth budgets with its `where`: nested ones fill them.
    let store = store();
    let read = store.read().unwrap();
    let mut predicate = r#"{"op":"exists","elem":["c"]}"#.to_owned();
    for _ in 0..3 {
        predicate = format!(r#"{{"op":"any","elem":["sub"],"where":{predicate}}}"#);
    }
    let doc = filtered("", &quantifier("any", r#"["lines"]"#, &predicate));
    // project, filter, five expressions and scan; depth: project 1, filter 2, quantifiers 3 to 6, exists 7.
    let limits = |nodes, depth| PrepareLimits {
        nodes: Some(nodes),
        depth: Some(depth),
        ..PrepareLimits::default()
    };
    assert!(krummi_query::prepare_with(&read, &doc, &limits(8, 7)).is_ok());
    let code = |limits: &PrepareLimits| {
        let error = krummi_query::prepare_with(&read, &doc, limits)
            .err()
            .unwrap();
        error.query().unwrap().code
    };
    assert_eq!(code(&limits(7, 7)), Some(C::TooManyNodes));
    assert_eq!(code(&limits(8, 6)), Some(C::TooDeep));
}

#[test]
fn ac_tj14_quantifiers_are_of_query_1_1_and_pass_their_json_schemas() {
    let store = store();
    let read = store.read().unwrap();
    let doc = filtered(
        I64,
        &quantifier(
            "any",
            r#"["lines"]"#,
            r#"{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":0}}"#,
        ),
    );
    assert!(krummi_query::prepare(&read, &doc).is_ok());
    let old = doc.replace("query/1.1", "query/1");
    let error = krummi_query::prepare(&read, &old).err().unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::UnknownOp));
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/input/predicate/op")
    );
    let elem = r#"{"krummi":"query/1","table":"o","params":[],"root":{"op":"filter","predicate":{"op":"is_null","elem":["c"]},"input":{"op":"scan"}}}"#;
    let error = krummi_query::prepare(&read, elem).err().unwrap();
    assert_eq!(error.query().unwrap().code, Some(C::UnknownMember));
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/root/predicate/elem")
    );
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    assert!(valid(&schema(DocumentKind::Query), &value(&doc)));
    for bad in [
        doc.replace(r#""where""#, r#""arg""#),
        doc.replace(r#""elem":["c"]"#, r#""elem":"c""#),
    ] {
        assert!(!valid(&schema(DocumentKind::Query), &value(&bad)), "{bad}");
    }
    // The plan and explanation of a query with a quantifier: its filter holds it, which the explanation writes.
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    assert!(valid(&schema(DocumentKind::Explain), &value(&explained)));
    let plan = member(&explained, "plan").unwrap();
    assert!(valid(&schema(DocumentKind::Plan), &value(plan)));
    assert!(plan.contains(r#""op":"any""#), "{plan}");
    let text = krummi_query::explain_text(&explained).unwrap();
    assert!(
        text.contains(r#"any(doc["lines"]: elem["c"]::i64 > $0)"#),
        "{text}"
    );
    // The plan runs and gives the query's rows.
    let run = |statement: &str| {
        let doc = format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":["1"]}}"#);
        let mut cursor = krummi_query::execute(&read, &doc, &ExecuteOptions::default()).unwrap();
        rows(&mut cursor).len()
    };
    assert_eq!(run(plan), 3);
    assert_eq!(run(&doc), 3);
}

#[test]
fn tj1_the_fluent_api_writes_quantifiers_and_element_operands_as_their_json() {
    let store = store();
    let read = store.read().unwrap();
    let query = table("o")
        .filter(any(
            col("doc").path(["lines"]),
            elem(["p"])
                .read(JsonRead::String(Collation::Binary))
                .eq("A")
                .and(elem(["c"]).read(JsonRead::I64).gt(5i64))
                .and(all(elem(["sub"]), elem::<&str>([]).is_null().not())),
        ))
        .project(["id"]);
    let json = r#"{"krummi":"query/1.1","table":"o","params":[{"type":"string"},{"type":"i64"}],"root":{"op":"project","columns":["id"],"input":{"op":"filter","predicate":{"op":"any","col":"doc","path":["lines"],"where":{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string","collation":"binary"},"value":{"param":0}},{"op":"gt","elem":["c"],"read":{"type":"i64"},"value":{"param":1}},{"op":"all","elem":["sub"],"where":{"op":"not","arg":{"op":"is_null","elem":[]}}}]}},"input":{"op":"scan"}}}}"#;
    assert_eq!(query.document(), json);
    assert_eq!(krummi_query::rewrite(json).unwrap(), json);
    let mut cursor = query.run(&read, &ExecuteOptions::default()).unwrap();
    assert_eq!(rows(&mut cursor).len(), 1);
}

#[test]
fn a_quantifier_whose_where_reads_only_row_columns_runs_as_a_query_a_plan_and_a_comparison() {
    let store = store();
    let read = store.read().unwrap();
    // Every element of row 9's array makes `where` true: the row's `id` passes.
    let doc = filtered(
        I64,
        r#"{"op":"any","col":"doc","where":{"op":"gt","col":"id","value":{"param":0}}}"#,
    );
    assert_eq!(ids(&store, I64, &member_of(&doc), r#"["5"]"#), [9]);
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    let plan = member(&explained, "plan").unwrap();
    let execution = |statement: &str| {
        format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":["5"]}}"#)
    };
    let mut cursor =
        krummi_query::execute(&read, execution(plan), &ExecuteOptions::default()).unwrap();
    assert_eq!(rows(&mut cursor), [[Value::I64(9)]]);
    let compared = krummi_query::compare(
        &read,
        execution(plan),
        execution(&doc),
        &ExecuteOptions::default(),
    )
    .unwrap();
    assert_eq!(
        member(&compared, "verdict"),
        Some(r#""admissible""#),
        "{compared}"
    );
    // A `like` pattern inside a `where` is checked when executing, as any other.
    let like = filtered(
        STRING,
        &quantifier(
            "any",
            r#"["tags"]"#,
            r#"{"op":"like","elem":[],"read":{"type":"string"},"value":{"param":0}}"#,
        ),
    );
    let error = krummi_query::execute(
        &read,
        format!(r#"{{"krummi":"execution/1.2","statement":{like},"args":["\\x"]}}"#),
        &ExecuteOptions::default(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error:?}");
    assert_eq!(
        error.query().unwrap().path.as_deref(),
        Some("/statement/root/input/predicate/where")
    );
}

/// The predicate of `doc`, a document of [`filtered`].
fn member_of(doc: &str) -> String {
    let root = member(doc, "root").unwrap();
    let input = member(root, "input").unwrap();
    member(input, "predicate").unwrap().to_owned()
}

#[test]
fn ac_tj14_the_query_schema_rejects_an_elem_next_to_col_or_path_as_the_reader_does() {
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Query)).unwrap();
    let doc = |predicate: &str| -> serde_json::Value {
        serde_json::from_str(&filtered("", &quantifier("any", r#"["lines"]"#, predicate))).unwrap()
    };
    for operand in [
        r#""elem":["c"],"col":"doc""#,
        r#""elem":["c"],"path":["c"]"#,
        r#""elem":["c"],"col":"doc","path":["c"]"#,
    ] {
        for predicate in [
            format!(r#"{{"op":"is_null",{operand}}}"#),
            format!(r#"{{"op":"exists",{operand}}}"#),
            format!(r#"{{"op":"any",{operand},"where":{{"op":"is_null","elem":[]}}}}"#),
        ] {
            assert!(!valid(&schema, &doc(&predicate)), "{predicate}");
        }
    }
    for predicate in [
        r#"{"op":"is_null","elem":["c"]}"#,
        r#"{"op":"exists","elem":["c"]}"#,
        r#"{"op":"exists","col":"doc","path":["c"]}"#,
        r#"{"op":"is_null","col":"doc","path":["c"]}"#,
    ] {
        assert!(valid(&schema, &doc(predicate)), "{predicate}");
    }
}

#[test]
fn ac_tj6_in_over_an_element_nested_element_arrays_and_mixed_operands_run_as_plans() {
    let store = store();
    let read = store.read().unwrap();
    let list = r#"{"type":"list","element":{"type":"i64"}}"#;
    let mixed_params = format!("{STRING},{I64}");
    let cases: [(&str, String, &str, &[i64]); 3] = [
        (
            list,
            quantifier(
                "any",
                r#"["lines"]"#,
                r#"{"op":"in","elem":["c"],"read":{"type":"i64"},"values":{"param":0}}"#,
            ),
            r#"[["2","1"]]"#,
            &[0, 3, 8],
        ),
        (
            I64,
            quantifier(
                "any",
                r#"["lines"]"#,
                r#"{"op":"any","elem":["sub"],"where":{"op":"eq","elem":[],"read":{"type":"i64"},"value":{"param":0}}}"#,
            ),
            r#"["3"]"#,
            &[8],
        ),
        (
            &mixed_params,
            quantifier(
                "any",
                r#"["lines"]"#,
                r#"{"op":"and","args":[{"op":"eq","elem":["p"],"read":{"type":"string"},"value":{"param":0}},{"op":"gt","col":"id","value":{"param":1}}]}"#,
            ),
            r#"["A","0"]"#,
            &[1, 3, 8],
        ),
    ];
    for (params, predicate, args, expected) in cases {
        assert_eq!(
            ids(&store, params, &predicate, args),
            expected,
            "{predicate}"
        );
        let doc = filtered(params, &predicate);
        let statement = krummi_query::prepare(&read, &doc).unwrap();
        let explained =
            krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues)
                .unwrap();
        let plan = member(&explained, "plan").unwrap();
        let execution = |statement: &str| {
            format!(r#"{{"krummi":"execution/1.2","statement":{statement},"args":{args}}}"#)
        };
        let mut cursor =
            krummi_query::execute(&read, execution(plan), &ExecuteOptions::default()).unwrap();
        let mut got: Vec<i64> = (rows(&mut cursor).iter())
            .map(|r| match r[0] {
                Value::I64(id) => id,
                ref other => panic!("{other:?}"),
            })
            .collect();
        got.sort_unstable();
        assert_eq!(got, expected, "{plan}");
        let compared = krummi_query::compare(
            &read,
            execution(plan),
            execution(&doc),
            &ExecuteOptions::default(),
        )
        .unwrap();
        assert_eq!(
            member(&compared, "verdict"),
            Some(r#""admissible""#),
            "{compared}"
        );
    }
}
