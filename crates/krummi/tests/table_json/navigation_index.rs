//! AC-TJ16 of the text and JSON conditions PRD (TJ24, TJ22): the navigation index D1 of a stored JSON value. The
//! documents of the 7.5 tests and documents with containers over and under 256 bytes read, navigate and compare the
//! same through the index as through a scan of their text; the test hook says a value carries the index exactly when
//! it has a container of more than 256 bytes and the row fits with it; and the largest document a row admits, with a
//! container over 256 bytes, is stored without its index and reads the same. Most of the tests after the first two
//! come from the independent verification of T10: the exact fit boundary with one and several JSON columns, every write
//! path (included columns, updates, merged values, defaults) and damaged rows.

use std::borrow::Cow;

use krummi::table::json::{normalize, trusted_document};
use krummi::table::row::{MAX_ROW, RowColumn, RowLayout};
use krummi::table::value::normalize as value_normalize;
use krummi::{IndexDefinition, IndexKey, IndexMode};

use super::generator::{Rng, random_node};
use super::round_trip::corpus;
use super::writes::{longest, string_document};
use super::*;

/// The threshold of TJ24: a container whose text spans more bytes gets an entry.
const SPAN: usize = 256;

/// An array of `n` objects `{"x":<i>,"y":"…"}`, over 256 bytes from about 12 elements.
fn lines(n: usize) -> String {
    let items: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"x":{i},"y":"sku-{i:04}","q":[{i},"é\n"]}}"#))
        .collect();
    format!("[{}]", items.join(","))
}

/// Documents shaped as those of 17.3 (W36, W37 and the extraction tests): an early `a`, a large array, nested objects
/// over and under the threshold, a late `z`; and documents whose only containers are under it.
fn shaped() -> Vec<String> {
    let mut docs = vec![
        format!(r#"{{"a":7,"lines":{},"z":42}}"#, lines(40)),
        format!(
            r#"{{"a":1,"customer":{{"name":"Ana","address":{{"city":"Lugo","street":"{}"}}}},"lines":{},"total":12.50,"z":-3}}"#,
            "c".repeat(300),
            lines(5)
        ),
        format!(
            r#"[{},{},"tail",{{"k":{}}}]"#,
            lines(3),
            lines(20),
            lines(15)
        ),
        format!(r#"{{"m":{},"z":true}}"#, lines(11)),
        r#"{"a":1,"s":"Ana","arr":[10,{"x":"y"}],"z":null}"#.to_owned(),
        format!(r#""{}""#, "a".repeat(1_000)),
        format!(r#"{{"s":"{}","z":1}}"#, "a".repeat(1_000)),
    ];
    // Names that need escapes and that sort before and after each other by their bytes.
    let names: Vec<String> = (0..40)
        .map(|i| format!(r#""n\"{i}\\\n{}":{i}"#, "é".repeat(i % 3)))
        .collect();
    docs.push(format!("{{{}}}", names.join(",")));
    docs
}

/// Whether the normalized text `text` has a container whose text spans more than 256 bytes.
fn has_large_container(text: &str) -> bool {
    let mut values = vec![trusted_document(text)];
    while let Some(value) = values.pop() {
        if matches!(value.kind(), JsonKind::Object | JsonKind::Array) && value.text().len() > SPAN {
            return true;
        }
        values.extend(value.members().into_iter().flatten().map(|(_, v)| v));
        values.extend(value.elements().into_iter().flatten());
    }
    false
}

/// RFC 6901's token of a name.
fn token(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// Asserts that `stored`, a document read back, navigates as `text` scanned: every value at every pointer, its class,
/// length and typed reads, and the absent member and position after the last of each container.
#[track_caller]
fn assert_same_navigation(stored: JsonValue<'_>, text: &str) {
    let scanned = trusted_document(text);
    assert_eq!(stored.text(), text);
    assert_eq!(stored, scanned);
    let mut pointers = vec![String::new()];
    while let Some(pointer) = pointers.pop() {
        let want = scanned.pointer(&pointer).unwrap().unwrap();
        let got = stored.pointer(&pointer).unwrap().unwrap();
        assert_eq!(got.text(), want.text(), "{pointer}");
        assert_eq!(got.kind(), want.kind(), "{pointer}");
        assert_eq!(got.len(), want.len(), "{pointer}");
        assert_eq!(got.as_text(), want.as_text(), "{pointer}");
        assert_eq!(got.as_i64(), want.as_i64(), "{pointer}");
        assert_eq!(
            got.as_f64().map(f64::to_bits),
            want.as_f64().map(f64::to_bits)
        );
        assert_eq!(got.as_bool(), want.as_bool(), "{pointer}");
        assert_eq!(
            got.as_decimal(38, 4).unwrap(),
            want.as_decimal(38, 4).unwrap()
        );
        if let Some(members) = want.members() {
            assert_eq!(stored.pointer(&format!("{pointer}/no such")).unwrap(), None);
            for (name, _) in members {
                assert!(got.get(&name).is_some(), "{pointer} {name}");
                pointers.push(format!("{pointer}/{}", token(&name)));
            }
        }
        if let Some(elements) = want.elements() {
            let len = elements.count();
            assert_eq!(got.element(len), None, "{pointer}");
            pointers.extend((0..len).map(|i| format!("{pointer}/{i}")));
        }
    }
}

/// AC-TJ16: the corpus of AC-JS1, documents generated with containers over and under 256 bytes and those shaped as
/// the 17.3 tests', stored and read back by key and by a scan, give the same bytes and navigate, read and compare
/// the same as their text scanned; and, by the hook of TJ22, a value carries the index exactly when it has a
/// container of more than 256 bytes (all of them fit in the row with it).
#[test]
fn ac_tj16_documents_read_the_same_with_and_without_the_index() {
    let mut rng = Rng(0x0d1_0d1);
    let mut texts: Vec<String> = corpus().iter().map(|(node, _)| node.normalized()).collect();
    texts.extend((0..60).map(|_| random_node(&mut rng, 5).normalized()));
    texts.extend(shaped());
    let indexed = texts.iter().filter(|t| has_large_container(t)).count();
    assert!(
        indexed >= 20 && indexed < texts.len(),
        "{indexed} of {}",
        texts.len()
    );
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create(&mut write, "t", &docs());
        for (id, text) in texts.iter().enumerate() {
            let row = [("id", Value::I64(id as i64)), ("doc", doc(text))];
            write.insert_row(&table, &row).unwrap();
        }
        write.commit().unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        let check = |id: usize, json: &Json<'_>| {
            let text = &texts[id];
            assert_eq!(json.text(), Some(text.as_str()));
            assert_eq!(json.as_bytes(), text.as_bytes());
            assert_eq!(*json, Json::new(text.as_str()), "equal by their bytes");
            assert_eq!(
                json.has_navigation_index(),
                has_large_container(text),
                "{text}"
            );
            assert_same_navigation(json.document().unwrap(), text);
            let copied = json.clone().into_owned();
            assert_eq!(copied.has_navigation_index(), json.has_navigation_index());
            assert_same_navigation(copied.document().unwrap(), text);
        };
        for id in 0..texts.len() {
            let row = read
                .get_row(&table, &[Value::I64(id as i64)])
                .unwrap()
                .unwrap();
            check(id, &row.json(1).unwrap());
        }
        for row in read.range_rows(&table, &[], ..).unwrap() {
            let row = row.unwrap();
            let Some(Value::I64(id)) = row.value(0) else {
                panic!("a key")
            };
            check(id as usize, &row.json(1).unwrap());
        }
    });
}

/// AC-TJ16: the largest document a row admits (AC-JS10), `["aaa…"]`, an array over 256 bytes, is stored without its
/// index, because the row does not fit with it, and reads the same; one a little shorter fits with it and has it.
#[test]
fn ac_tj16_the_largest_document_is_stored_without_its_index() {
    let store = Store::open_temporary(&krummi::StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let table = create(&mut write, "t", &docs());
    let buffer: &'static [u8] = vec![b'a'; MAX_VALUE + 1].leak();
    let n = longest(&write, &table, |n| {
        Value::Json(Json::from_bytes(&buffer[..n]))
    });
    for (id, len, index) in [(1, n, false), (2, n - 1_000, true)] {
        let document = format!("[{}]", string_document(len - 2));
        assert_eq!(document.len(), len);
        write
            .insert_row(&table, &[("id", Value::I64(id)), ("doc", doc(&document))])
            .unwrap();
        let row = write.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
        let json = row.json(1).unwrap();
        assert_eq!(json.has_navigation_index(), index, "{len} bytes");
        assert!(json.text() == Some(document.as_str()));
        let read = json.document().unwrap();
        assert_eq!(read.element(0).map(|v| v.text().len()), Some(len - 2));
        assert_eq!(read.element(1), None);
    }
}

/// `["aaa…"]` of exactly `n` bytes: one container over 256 bytes (the array itself) when `n` > 256.
fn arr(n: usize) -> String {
    format!("[\"{}\"]", "a".repeat(n - 4))
}

/// The layout of rows of an `i64` key, `columns` nullable JSON columns and a `bytes` column that fills the row, so that
/// the fit boundary is reached without JSON texts of 256 MiB.
fn json_layout(columns: u64) -> RowLayout {
    let column = |id: u64, ty: ColumnType, key: bool| RowColumn {
        id,
        ty,
        nullable: !key,
        key,
    };
    let json = (1..=columns).map(|id| column(id, ColumnType::Json, false));
    let mut all = vec![column(0, ColumnType::I64, true)];
    all.extend(json);
    all.push(column(columns + 1, ColumnType::Bytes, false));
    RowLayout::new(1, all)
}

/// `n` bytes of padding, borrowed from one buffer of the row's maximum.
fn pad(n: usize) -> Value<'static> {
    static PAD: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    Value::Bytes(Cow::Borrowed(&PAD.get_or_init(|| vec![0; MAX_ROW])[..n]))
}

/// The stored length of the row of `texts` and `padding` bytes in `layout` with the texts alone: given, not
/// normalized, they have no index.
fn plain_len(layout: &RowLayout, texts: &[&str], padding: usize) -> usize {
    let mut values = vec![Value::I64(0)];
    values.extend(texts.iter().map(|t| Value::Json(Json::new(*t))));
    values.push(pad(padding));
    layout.encoded_len(&values)
}

/// The row of the normalized `texts` and `padding` bytes in `layout`, encoded as a write stores it and read back:
/// within the maximum, of the length `encoded_len` gives, with the same texts; and whether each carries its index (the
/// hook of TJ22).
fn stored_hooks(layout: &RowLayout, texts: &[&str], padding: usize) -> Vec<bool> {
    let mut values = vec![Value::I64(1)];
    for text in texts {
        let given = Value::Json(Json::new(*text));
        values.push(value_normalize(&ColumnType::Json, true, given).unwrap());
    }
    values.push(pad(padding));
    let bytes = layout.encode(&values);
    assert_eq!(bytes.len(), layout.encoded_len(&values));
    assert!(bytes.len() <= MAX_ROW, "{}", bytes.len());
    let row = layout.row(&bytes).unwrap();
    (texts.iter().enumerate())
        .map(|(i, text)| {
            let Ok(Some(Value::Json(json))) = row.value(i + 1) else {
                panic!("a document")
            };
            assert!(json.text() == Some(*text), "column {i}");
            json.has_navigation_index()
        })
        .collect()
}

/// The padding that makes the row of `texts` take exactly `MAX_ROW - slack` bytes with the texts alone.
fn padding_for(layout: &RowLayout, texts: &[&str], slack: usize) -> usize {
    let padding = MAX_ROW - slack - plain_len(layout, texts, 0);
    assert_eq!(plain_len(layout, texts, padding), MAX_ROW - slack);
    padding
}

/// AC-TJ16, the fit rule with one column, a text over 64 KiB: a row whose texts alone take `MAX_ROW - 25` bytes stores
/// the index (25 = a width byte, the root's position, an entry of one element at width 4 and the text's length), one
/// of `MAX_ROW - 24` does not, nor a row of the maximum.
#[test]
fn ac_tj16_the_index_is_stored_exactly_when_the_row_fits_with_it() {
    let layout = json_layout(1);
    let text = arr(70_000);
    for (slack, indexed) in [(26, true), (25, true), (24, false), (0, false)] {
        let padding = padding_for(&layout, &[&text], slack);
        assert_eq!(
            stored_hooks(&layout, &[&text], padding),
            [indexed],
            "{slack} bytes under the maximum"
        );
    }
}

/// AC-TJ16, the fit rule with several JSON columns: their indexes are kept in the order of the columns, first come
/// first served, each while the row still fits with it, so a later smaller index may fit after a larger one did not.
#[test]
fn ac_tj16_several_json_columns_keep_their_indexes_first_come_first_served() {
    let layout = json_layout(3);
    // `a` and `b` cost 15 bytes each (width 2: 11 of index and 4 of length), `c`, over 64 KiB, 25.
    let (a, b, c) = (arr(2_000), arr(600), arr(70_000));
    assert_eq!(
        stored_hooks(&layout, &[&a, &b, "[]"], 0),
        [true, true, false]
    );
    for slack in [0usize, 14, 15, 29, 30, 54, 55, 56, 100] {
        let padding = padding_for(&layout, &[&a, &b, &c], slack);
        let mut left = slack;
        let want: Vec<bool> = ([15usize, 15, 25].iter())
            .map(|&cost| {
                let kept = cost <= left;
                left -= if kept { cost } else { 0 };
                kept
            })
            .collect();
        assert_eq!(
            stored_hooks(&layout, &[&a, &b, &c], padding),
            want,
            "slack {slack}"
        );
    }
}

fn big(prefix: &str) -> String {
    format!(
        r#"{{"a":1,"lines":[{}],"z":{prefix}9}}"#,
        (0..40)
            .map(|i| format!("{{\"x\":{i}}}"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn wide() -> Schema {
    Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("k", ColumnType::I64),
            Column::new("s", ColumnType::String),
            Column::new("doc", ColumnType::Json),
            Column::new("doc2", ColumnType::Json),
        ],
        &["id"],
    )
}

/// AC-TJ16, the write paths: insert, update of another column (merged old values), update of the documents, an included column of
/// an index: the hook agrees with the text size, and reading through the entry or the row is the same.
#[test]
fn ac_tj16_every_write_path_stores_the_index() {
    let (big, small) = (big(""), r#"{"a":1}"#.to_owned());
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create(&mut write, "t", &wide());
        let index = IndexDefinition::new("ix", vec![IndexKey::new("k")])
            .with_included(&["s", "doc", "doc2"]);
        write
            .create_index(&table, &index, IndexMode::CreateNew)
            .unwrap();
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(1)),
                    ("k", Value::I64(7)),
                    ("s", Value::String("x".into())),
                    ("doc", doc(&big)),
                    ("doc2", doc(&small)),
                ],
            )
            .unwrap();
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(2)),
                    ("k", Value::I64(8)),
                    ("doc", doc(&small)),
                    ("doc2", doc(&big)),
                ],
            )
            .unwrap();
        write.commit().unwrap();
        let check = |store: &Store, expect: [(bool, bool); 2]| {
            let read = store.read().unwrap();
            let table = read.open_table("t").unwrap();
            for (id, (e1, e2)) in [(1i64, expect[0]), (2, expect[1])] {
                let row = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
                let (d1, d2) = (row.json(3).unwrap(), row.json(4).unwrap());
                assert_eq!(
                    (d1.has_navigation_index(), d2.has_navigation_index()),
                    (e1, e2),
                    "id {id}"
                );
                for d in [&d1, &d2] {
                    let text = d.text().unwrap();
                    assert_eq!(
                        d.document().unwrap().get("a").map(|v| v.text()),
                        trusted_document(text).get("a").map(|v| v.text())
                    );
                    assert_eq!(
                        d.document()
                            .unwrap()
                            .pointer("/lines/39/x")
                            .unwrap()
                            .map(|v| v.text()),
                        trusted_document(text)
                            .pointer("/lines/39/x")
                            .unwrap()
                            .map(|v| v.text())
                    );
                }
            }
            let mut entries = 0;
            for entry in read.index_entries(&table, "ix", &[], ..).unwrap() {
                let entry = entry.unwrap();
                let (Some(Value::Json(a)), Some(Value::Json(b))) =
                    (entry.get("doc"), entry.get("doc2"))
                else {
                    panic!()
                };
                for j in [&a, &b] {
                    assert_eq!(
                        j.has_navigation_index(),
                        j.text().unwrap().len() > 256,
                        "entry"
                    );
                }
                entries += 1;
            }
            assert_eq!(entries, 2);
        };
        check(store, [(true, false), (false, true)]);
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write
            .update_row(
                &table,
                &[
                    ("id", Value::I64(1)),
                    ("s", Value::String("changed".into())),
                ],
            )
            .unwrap();
        write
            .update_row(&table, &[("id", Value::I64(2)), ("k", Value::I64(80))])
            .unwrap();
        write.commit().unwrap();
        check(store, [(true, false), (false, true)]);
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        write
            .update_row(
                &table,
                &[
                    ("id", Value::I64(1)),
                    ("doc", doc(&small)),
                    ("doc2", doc(&big)),
                ],
            )
            .unwrap();
        write.commit().unwrap();
        check(store, [(false, true), (false, true)]);
        // an identical update of an indexed document changes nothing (E10)
        let mut write = store.write().unwrap();
        let table = write.open_table("t").unwrap();
        let before = write.modification_counter(&table).unwrap();
        let row = write.get_row(&table, &[Value::I64(1)]).unwrap().unwrap();
        let again = row.get("doc2").unwrap().into_owned();
        drop(row);
        write
            .update_row(&table, &[("id", Value::I64(1)), ("doc2", again)])
            .unwrap();
        assert_eq!(write.modification_counter(&table).unwrap(), before);
    });
}

/// AC-TJ16, a merged old value (I8): a row whose big column is stored with its index; another column grows until the row does
/// not fit with the index, which is then dropped; shrinking it brings the index back. Text is the same throughout.
#[test]
fn ac_tj16_an_unchanged_document_loses_and_regains_its_index_with_the_room_of_its_row() {
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("blob", ColumnType::Bytes),
        ],
        &["id"],
    );
    let store = Store::open_temporary(&krummi::StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let table = create(&mut write, "t", &schema);
    let text = big("");
    write
        .insert_row(&table, &[("id", Value::I64(1)), ("doc", doc(&text))])
        .unwrap();
    let hook = |write: &WriteTransaction<'_>, table: &WriteTable<'_>| {
        let row = write.get_row(table, &[Value::I64(1)]).unwrap().unwrap();
        let json = row.json(1).unwrap();
        assert_eq!(
            json.text(),
            Some(normalize(text.as_bytes()).unwrap().as_str())
        );
        json.has_navigation_index()
    };
    assert!(hook(&write, &table));
    // the largest blob that fits with the text only, and with the text and its index
    let layout = write.table_schema(&table).unwrap().layout();
    let plain = layout.encoded_len(&[
        Value::I64(1),
        Value::Json(Json::new(text.as_str())),
        Value::Bytes(Cow::Owned(Vec::new())),
    ]);
    let mut room = MAX_ROW - plain;
    while layout.encoded_len(&[
        Value::I64(1),
        Value::Json(Json::new(text.as_str())),
        Value::Bytes(Cow::Owned(vec![0; room])),
    ]) > MAX_ROW
    {
        room -= 1;
    }
    let blob = vec![7u8; room];
    write
        .update_row(
            &table,
            &[
                ("id", Value::I64(1)),
                ("blob", Value::Bytes(Cow::Borrowed(&blob))),
            ],
        )
        .unwrap();
    assert!(
        !hook(&write, &table),
        "no room for the index: stored without"
    );
    let blob = vec![7u8; 10];
    write
        .update_row(
            &table,
            &[
                ("id", Value::I64(1)),
                ("blob", Value::Bytes(Cow::Borrowed(&blob))),
            ],
        )
        .unwrap();
    assert!(
        hook(&write, &table),
        "room again: the merged old value regains its index"
    );
}

/// AC-TJ16: a JSON default over 256 bytes, the rows that existed before its column and the new ones read it the same,
/// with its index.
#[test]
fn ac_tj16_a_json_default_over_256_bytes_reads_the_same() {
    let big = big("");
    stores(|store, _| {
        let mut write = store.write().unwrap();
        let table = create(
            &mut write,
            "t",
            &Schema::new(vec![Column::new("id", ColumnType::I64).not_null()], &["id"]),
        );
        write.insert_row(&table, &[("id", Value::I64(1))]).unwrap();
        write
            .add_column(
                &table,
                &Column::new("d", ColumnType::Json).with_default(doc(&big).into_owned()),
            )
            .unwrap();
        write.insert_row(&table, &[("id", Value::I64(2))]).unwrap();
        write.commit().unwrap();
        let read = store.read().unwrap();
        let table = read.open_table("t").unwrap();
        for id in [1, 2] {
            let row = read.get_row(&table, &[Value::I64(id)]).unwrap().unwrap();
            let d = row.json(1).unwrap();
            assert_eq!(
                d.text(),
                Some(normalize(big.as_bytes()).unwrap().as_str()),
                "id {id}"
            );
            assert!(d.has_navigation_index(), "id {id}");
            assert_eq!(d.document().unwrap().get("z").map(|v| v.text()), Some("9"));
        }
    });
}

/// Damaged rows with an index (L1, L2): every byte of a stored indexed value changed, truncations and random multi-byte damage; reading and
/// navigating terminates; panics are counted (L2 allows a normal panic).
#[test]
fn damaged_rows_with_an_index_terminate() {
    let text = format!(
        r#"{{"a":1,"l":[{}],"m":{{{}}},"z":[{}]}}"#,
        (0..30)
            .map(|i| format!("{{\"a\":{i},\"b\":[{i},\"x\"]}}"))
            .collect::<Vec<_>>()
            .join(","),
        (0..40)
            .map(|i| format!("\"k{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(","),
        (0..100)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let layout = RowLayout::new(
        1,
        vec![RowColumn {
            id: 1,
            ty: ColumnType::Json,
            nullable: true,
            key: false,
        }],
    );
    let owned = {
        let store = Store::open_temporary(&krummi::StoreOptions::default()).unwrap();
        let mut write = store.write().unwrap();
        let table = create(&mut write, "t", &docs());
        write
            .insert_row(&table, &[("id", Value::I64(1)), ("doc", doc(&text))])
            .unwrap();
        let row = write.get_row(&table, &[Value::I64(1)]).unwrap().unwrap();
        let json = row.json(1).unwrap();
        assert!(json.has_navigation_index());
        json.into_owned()
    };
    let row = layout.encode(&[Value::Json(owned)]);
    let navigate = |bytes: &[u8]| -> Option<usize> {
        let read = layout.row(bytes).ok()?;
        let Ok(Some(Value::Json(j))) = read.value(0) else {
            return None;
        };
        let doc = j.document()?;
        let mut n = 0;
        for p in [
            "/z/99",
            "/l/29/b/1",
            "/m/k39",
            "/m/z",
            "/l/3",
            "/q",
            "/l/30",
            "/a",
            "/z/100",
        ] {
            n += usize::from(doc.pointer(p).ok()?.is_some());
        }
        Some(n)
    };
    let want = navigate(&row);
    assert!(want.is_some());
    let (mut trials, mut panics, mut rejected, mut differ) = (0, 0, 0, 0);
    let mut rng = Rng(0x5eed);
    let mut variants: Vec<Vec<u8>> = Vec::new();
    for at in 0..row.len() {
        for b in [0u8, 1, 0x7f, 0xff] {
            let mut d = row.clone();
            d[at] = b;
            variants.push(d);
        }
    }
    for len in 0..row.len() {
        variants.push(row[..len].to_vec());
    }
    for _ in 0..3000 {
        let mut d = row.clone();
        for _ in 0..1 + rng.below(6) {
            let at = (rng.next() as usize) % d.len();
            d[at] = rng.next() as u8;
        }
        variants.push(d);
    }
    let start = std::time::Instant::now();
    for d in &variants {
        trials += 1;
        match std::panic::catch_unwind(|| navigate(d)) {
            Ok(None) => rejected += 1,
            Ok(got) => differ += usize::from(got != want),
            Err(_) => panics += 1,
        }
    }
    eprintln!(
        "damaged rows: trials {trials}, rejected {rejected}, panics {panics}, navigation differing {differ}, {:?}",
        start.elapsed()
    );
    // The counts are informational (L2 allows a damaged value to read wrong or to fail); what the test asserts is that
    // every trial ends in bounded work: the whole run has taken about 0.2 s; 60 s leaves room for a loaded runner and
    // turns a hang or a pathological slowdown into a failure.
    assert!(
        start.elapsed().as_secs() < 60,
        "damaged rows took {:?}",
        start.elapsed()
    );
}
