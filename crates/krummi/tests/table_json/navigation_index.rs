//! AC-TJ16 of the text and JSON conditions PRD (TJ24, TJ22): the navigation index D1 of a stored JSON value. The
//! documents of the 7.5 tests and documents with containers over and under 256 bytes read, navigate and compare the
//! same through the index as through a scan of their text; the test hook says a value carries the index exactly when
//! it has a container of more than 256 bytes and the row fits with it; and the largest document a row admits, with a
//! container over 256 bytes, is stored without its index and reads the same.

use krummi::table::json::trusted_document;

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
