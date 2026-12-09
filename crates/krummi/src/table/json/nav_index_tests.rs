//! Tests of the navigation index D1 (TJ24, AC-TJ16), adopted from the independent verification of T10: a randomized
//! differential of indexed documents against the same texts scanned, with an independent check of the index's
//! structure; the threshold and the width boundaries; deep, wide and prefix-named documents; damaged indexes; the jump
//! past broken text that shows the index is used; and the limit of A1 that bounds a build's memory.

use std::time::Instant;

use super::*;
use crate::table::json::JsonKind;
use crate::table::json::normalize as normalize_fn;

/// [`build`] with no limit.
fn build_all(text: &str) -> Option<Vec<u8>> {
    build(text, usize::MAX)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

enum Node {
    Lit(String),
    Arr(Vec<Node>),
    Obj(Vec<(String, Node)>),
}

/// The raw JSON text of the name for the decoded name `name`, with a random escape style (the input of a write, not normalized).
fn raw_name(rng: &mut Rng, name: &str) -> String {
    let mut out = String::from("\"");
    for c in name.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if rng.below(2) == 0 => out.push_str("\\/"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c if (c as u32) > 0x7f && rng.below(2) == 0 => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const NAMES: &[&str] = &[
    "",
    "a",
    "ab",
    "abc",
    "a\"",
    "a\\",
    "a\"b",
    "\u{e9}",
    "\u{f1}and\u{fa}",
    "\u{65e5}\u{672c}",
    "a/b",
    "a~b",
    "\u{0}",
    "\u{1}",
    "a\nb",
    "z",
    "Z",
    "a b",
    "\u{1f600}",
    "k",
    "k1",
    "k10",
    "k100",
    "k1000",
    "\\u0041",
    "A",
    "\u{7f}",
    "\u{2028}",
    "ab\u{0}",
    "~",
    "/",
    "~0",
    "~1",
    "a\u{301}",
];

fn gen_node(rng: &mut Rng, depth: usize) -> Node {
    match rng.below(if depth == 0 { 4 } else { 8 }) {
        0 => Node::Lit("null".into()),
        1 => Node::Lit(
            [
                "0",
                "-1",
                "1.5e3",
                "12345678901234567890",
                "true",
                "false",
                "0.1",
                "-0",
            ][rng.below(8)]
            .into(),
        ),
        2 => {
            let n = [0usize, 1, 5, 20, 100, 250, 254, 255, 256, 257, 300, 700][rng.below(12)];
            let mut s = String::from("\"");
            for i in 0..n {
                s.push(
                    ['a', 'b', 'é', '\\', '"', '{', '[', ',', ':', '}'][(i + rng.below(3)) % 10],
                );
                // keep escapes well formed
                if matches!(s.chars().last(), Some('\\')) {
                    s.push('\\');
                } else if matches!(s.chars().last(), Some('"')) {
                    s.pop();
                    s.push_str("\\\"");
                }
            }
            s.push('"');
            Node::Lit(s)
        }
        3 => Node::Lit("\"x\"".into()),
        4 | 5 => {
            let n = if depth >= 3 {
                [0usize, 1, 2, 3, 4][rng.below(5)]
            } else {
                [0usize, 1, 2, 3, 8, 20, 40][rng.below(7)]
            };
            Node::Arr((0..n).map(|_| gen_node(rng, depth - 1)).collect())
        }
        _ => {
            let n = if depth >= 3 {
                [0usize, 1, 2, 3, 4][rng.below(5)]
            } else {
                [0usize, 1, 2, 3, 8, 20, 40][rng.below(7)]
            };
            let mut used: Vec<String> = Vec::new();
            let mut members = Vec::new();
            for _ in 0..n {
                let name = if rng.below(3) == 0 {
                    format!("k{}", rng.below(1500))
                } else if rng.below(4) == 0 {
                    format!("{}{}", NAMES[rng.below(NAMES.len())], rng.below(3))
                } else {
                    NAMES[rng.below(NAMES.len())].to_string()
                };
                if used.contains(&name) {
                    continue;
                }
                used.push(name.clone());
                members.push((name, gen_node(rng, depth - 1)));
            }
            // shuffle order
            for i in (1..members.len()).rev() {
                let j = rng.below(i + 1);
                members.swap(i, j);
            }
            Node::Obj(members)
        }
    }
}

fn write_raw(rng: &mut Rng, node: &Node, out: &mut String) {
    match node {
        Node::Lit(s) => out.push_str(s),
        Node::Arr(items) => {
            out.push('[');
            for (i, n) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_raw(rng, n, out);
            }
            out.push(']');
        }
        Node::Obj(members) => {
            out.push('{');
            for (i, (name, n)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&raw_name(rng, name));
                out.push(':');
                write_raw(rng, n, out);
            }
            out.push('}');
        }
    }
}

fn offset(text: &str, v: JsonValue<'_>) -> usize {
    v.text().as_ptr() as usize - text.as_ptr() as usize
}

fn is_container(v: JsonValue<'_>) -> bool {
    matches!(v.kind(), JsonKind::Object | JsonKind::Array)
}

/// The number of containers of `v` spanning more than SPAN bytes.
fn large_containers(v: JsonValue<'_>) -> usize {
    let mut n = usize::from(is_container(v) && v.text().len() > SPAN);
    for (_, c) in v.members().into_iter().flatten() {
        n += large_containers(c);
    }
    for c in v.elements().into_iter().flatten() {
        n += large_containers(c);
    }
    n
}

/// Independent structural check of the entry at `at` for the scanned container `v`; returns the entry count under it.
fn check_entry(text: &str, index: &[u8], at: usize, v: JsonValue<'_>) -> usize {
    let w = usize::from(index[0]);
    let off = offset(text, v);
    assert_eq!(word(index, at).unwrap(), off + v.text().len(), "end");
    let count = word(index, at + w).unwrap();
    let mut entries = 1;
    let bytes = text.as_bytes();
    if v.kind() == JsonKind::Object {
        let members: Vec<(String, JsonValue)> = v
            .members()
            .unwrap()
            .map(|(n, c)| (n.into_owned(), c))
            .collect();
        assert_eq!(count, members.len());
        let mut prev: Option<&[u8]> = None;
        let mut seen = Vec::new();
        for k in 0..count {
            let base = at + 2 * w + k * 3 * w;
            let name = word(index, base).unwrap();
            let value = word(index, base + w).unwrap();
            let child = word(index, base + 2 * w).unwrap();
            assert_eq!(bytes[name], b'"');
            assert_eq!(&bytes[value - 2..value], b"\":");
            let key = &bytes[name + 1..value - 2];
            if let Some(p) = prev {
                assert!(p < key, "sorted strictly by normalized name bytes");
            }
            prev = Some(key);
            let (decoded, member) = members
                .iter()
                .find(|(_, c)| offset(text, *c) == value)
                .expect("a member at this value position");
            assert_eq!(escaped(decoded).as_bytes(), key);
            seen.push(value);
            let large = is_container(*member) && member.text().len() > SPAN;
            assert_eq!(
                child != 0,
                large,
                "child iff the member spans more than SPAN"
            );
            if large {
                assert!(child < at, "children before parents");
                entries += check_entry(text, index, child, *member);
            }
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), members.len(), "every member once");
    } else {
        let elems: Vec<JsonValue> = v.elements().unwrap().collect();
        assert_eq!(count, elems.len());
        for (k, e) in elems.iter().enumerate() {
            let base = at + 2 * w + k * 2 * w;
            assert_eq!(word(index, base).unwrap(), offset(text, *e));
            let child = word(index, base + w).unwrap();
            let large = is_container(*e) && e.text().len() > SPAN;
            assert_eq!(child != 0, large);
            if large {
                assert!(child < at);
                entries += check_entry(text, index, child, *e);
            }
        }
    }
    entries
}

fn verify_structure(text: &str) -> Option<Vec<u8>> {
    let scanned = JsonValue::new(text);
    let large = large_containers(scanned);
    let index = build_all(text);
    match &index {
        None => assert_eq!(large, 0, "no index iff no container over SPAN: {text}"),
        Some(index) => {
            assert!(large > 0);
            let w = usize::from(index[0]);
            let root = word(index, 1).unwrap();
            assert_eq!(
                check_entry(text, index, root, scanned),
                large,
                "every large container has one entry"
            );
            // root is the last entry: nothing after it
            let count = word(index, root + w).unwrap();
            let fields = if scanned.kind() == JsonKind::Object {
                3
            } else {
                2
            };
            assert_eq!(
                index.len(),
                root + 2 * w + count * fields * w,
                "root entry is last, no trailing bytes"
            );
            let k = (index.len() - 1 - w) / w; // words after the header
            if w == 2 {
                assert!(text.len() <= 65535 && index.len() <= 65535);
            } else {
                assert!(
                    text.len() > 65535 || 1 + 2 + k * 2 > 65535,
                    "width 4 only when needed"
                );
            }
        }
    }
    index
}

/// Every container of the document, every member and position, present and absent, through the index and by scan.
fn assert_same(text: &str, index: Option<&[u8]>) {
    let scanned = JsonValue::new(text);
    let stored = JsonValue::stored(text, index);
    assert_eq!(stored, scanned);
    let mut stack = vec![(stored, scanned)];
    while let Some((s, c)) = stack.pop() {
        assert_eq!(s.text(), c.text());
        assert_eq!(s.kind(), c.kind());
        assert_eq!(s.len(), c.len());
        assert_eq!(s.as_text(), c.as_text());
        assert_eq!(s.as_i64(), c.as_i64());
        if let Some(members) = c.members() {
            let names: Vec<String> = members.map(|(n, _)| n.into_owned()).collect();
            for name in &names {
                let a = s.get(name).expect("present through the index");
                let b = c.get(name).unwrap();
                assert_eq!(a.text(), b.text(), "{name:?}");
                stack.push((a, b));
                // absent neighbours
                let mut longer = name.clone();
                longer.push('x');
                let mut cut = name.clone();
                cut.pop();
                for absent in [longer, cut, format!("{name}\u{0}"), format!("\u{1}{name}")] {
                    assert_eq!(
                        s.get(&absent).map(|v| v.text()),
                        c.get(&absent).map(|v| v.text()),
                        "{absent:?}"
                    );
                }
            }
            for absent in ["", "q", "\u{ffff}", "~", "zzzz"] {
                assert_eq!(
                    s.get(absent).map(|v| v.text()),
                    c.get(absent).map(|v| v.text())
                );
            }
            assert_eq!(s.element(0), None);
        }
        if let Some(elements) = c.elements() {
            let len = elements.count();
            for i in 0..len {
                let a = s.element(i).expect("present");
                let b = c.element(i).unwrap();
                assert_eq!(a.text(), b.text());
                stack.push((a, b));
            }
            for i in [len, len + 1, len + 1000, usize::MAX] {
                assert_eq!(s.element(i), None);
            }
            assert_eq!(s.get("0"), None);
        }
    }
}

fn check_text(text: &str) -> bool {
    let index = verify_structure(text);
    assert_same(text, index.as_deref());
    index.is_some()
}

#[test]
fn ac_tj16_random_documents_navigate_the_same_through_their_index() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let (mut indexed, mut docs, mut rejected, mut deep_names) = (0, 0, 0, 0);
    for _ in 0..4000 {
        let node = gen_node(&mut rng, 5);
        let mut raw = String::new();
        write_raw(&mut rng, &node, &mut raw);
        let Ok(text) = normalize_fn(raw.as_bytes()) else {
            rejected += 1;
            continue;
        };
        docs += 1;
        deep_names += usize::from(text.contains("\\u") || text.contains("\\\""));
        indexed += usize::from(check_text(&text));
    }
    eprintln!("docs {docs} indexed {indexed} rejected {rejected} with escaped names {deep_names}");
    assert!(indexed > 300 && docs > 2000);
}

/// Codex `code-06#R1`, adopted from its verification: the fallible build that storage writes use stores the same bytes
/// as the infallible one, for random documents and for the room left in a row below, at and above the index's length.
#[test]
fn the_fallible_build_stores_the_same_index_as_the_infallible_one() {
    let mut rng = Rng(0x2545f4914f6cdd1d);
    let mut indexed = 0;
    for _ in 0..1500 {
        let node = gen_node(&mut rng, 5);
        let mut raw = String::new();
        write_raw(&mut rng, &node, &mut raw);
        let Ok(text) = normalize_fn(raw.as_bytes()) else {
            continue;
        };
        let whole = build_all(&text);
        let len = whole.as_ref().map_or(0, Vec::len);
        indexed += usize::from(whole.is_some());
        for max in [
            0,
            1,
            len.saturating_sub(1),
            len,
            len + 1,
            len / 2,
            usize::MAX,
        ] {
            assert_eq!(
                try_build(&text, max).unwrap(),
                build(&text, max),
                "{text} {max}"
            );
        }
    }
    assert!(indexed > 100, "{indexed}");
}

/// A string-padded array/object whose container text has exactly `n` bytes.
fn array_of(n: usize) -> String {
    format!("[\"{}\"]", "a".repeat(n - 4))
}
fn object_of(n: usize) -> String {
    format!("{{\"k\":\"{}\"}}", "a".repeat(n - 8))
}

#[test]
fn only_containers_over_256_bytes_get_an_entry() {
    for n in [255, 256, 257, 258] {
        for text in [array_of(n), object_of(n)] {
            assert_eq!(text.len(), n);
            assert_eq!(check_text(&text), n > 256, "root of {n} bytes");
        }
        // a child of n bytes inside a larger root: the child has an entry iff it spans more than 256 bytes
        let child = array_of(n);
        let root = format!(
            "[{child},{},{}]",
            object_of(300),
            "\"".to_string() + &"b".repeat(100) + "\""
        );
        let index = verify_structure(&root).unwrap();
        // entries: root, the 300-byte object, and the child when n > 256
        let entries = large_containers(JsonValue::new(&root));
        assert_eq!(entries, 2 + usize::from(n > 256));
        assert_same(&root, Some(&index));
    }
    // a root of exactly 256 bytes holding a child of 255: no index at all
    assert!(build_all(&format!("[{}]", array_of(254))).is_none());
    // A text over the threshold with no container over it: a long string.
    assert!(build_all(&format!("\"{}\"", "a".repeat(400))).is_none());
    // a 257-byte root holding a 255-byte child: only the root has an entry
    let t = format!("[{}]", array_of(255));
    assert_eq!(t.len(), 257);
    assert!(check_text(&t));
    assert_eq!(large_containers(JsonValue::new(&t)), 1);
}

#[test]
fn positions_take_4_bytes_when_the_text_or_the_index_passes_65535() {
    // text exactly 65,535 and 65,536 bytes
    for (n, width) in [(65_534, 2u8), (65_535, 2), (65_536, 4), (65_537, 4)] {
        let text = array_of(n);
        assert_eq!(text.len(), n);
        let index = build_all(&text).unwrap();
        assert_eq!(index[0], width, "text of {n} bytes");
        assert_same(&text, Some(&index));
        let obj = object_of(n);
        let index = build_all(&obj).unwrap();
        assert_eq!(index[0], width, "object text of {n} bytes");
        assert_same(&obj, Some(&index));
    }
    // text within 65,535 but an index that is not: many small elements. Index length at width 2 = 7 + 4n for n zeros.
    for (n, width) in [(16_381usize, 2u8), (16_382, 2), (16_383, 4)] {
        let text = format!("[{}0]", "0,".repeat(n - 1));
        let index = build_all(&text).unwrap();
        assert!(text.len() <= 65_535);
        let at2 = 7 + 4 * n;
        assert_eq!(
            index[0], width,
            "n = {n}, index at width 2 would be {at2} bytes"
        );
        assert_eq!(at2 <= 65_535, width == 2);
        assert_eq!(
            index.len(),
            if width == 2 {
                at2
            } else {
                1 + 4 + 4 * (2 + 2 * n)
            }
        );
        // Every element where the text has it (a scan of each would be quadratic), and none past the last.
        let stored = JsonValue::stored(&text, Some(&index));
        for i in 0..n {
            let element = stored.element(i).unwrap();
            assert_eq!((offset(&text, element), element.text()), (1 + 2 * i, "0"));
        }
        assert_eq!(stored.element(n), None);
        verify_structure(&text);
    }
}

#[test]
fn deep_wide_and_prefix_named_documents_navigate_the_same() {
    // 128 levels (the maximum), each over 256 bytes thanks to a long string at the bottom
    let mut text = format!("\"{}\"", "a".repeat(300));
    for i in 0..127 {
        text = if i % 2 == 0 {
            format!("[{text}]")
        } else {
            format!("{{\"n\":{text}}}")
        };
    }
    assert!(check_text(&text));
    // wide: many empty containers
    let items = ["{}", "[]", "[[]]", "{\"a\":{}}", "[{}]"].join(",");
    let text = format!(
        "[{items},{items},{items},{items},{items},{items},{items},{items},{items},{items},{items}]"
    );
    assert!(text.len() > 256);
    assert!(check_text(&text));
    // names prefixes of each other
    let names: Vec<String> = (0..60)
        .map(|i| format!("\"{}\":{i}", "a".repeat(i)))
        .collect();
    assert!(check_text(&format!("{{{}}}", names.join(","))));
    // empty-name member
    assert!(check_text(&format!(
        "{{\"\":1,\"a\":\"{}\"}}",
        "x".repeat(300)
    )));
}

/// A damaged index never loops, never panics and costs little: byte changes, truncations, extensions, whole words set
/// to their largest value and another document's index, each kind on every document. An index cut short or of another
/// text is not used, so navigation gives the scan's results.
#[test]
fn navigation_with_a_damaged_index_terminates() {
    let mut rng = Rng(0xdead_beef_1234);
    let mut docs = Vec::new();
    while docs.len() < 8 {
        let node = gen_node(&mut rng, 5);
        let mut raw = String::new();
        write_raw(&mut rng, &node, &mut raw);
        if let Ok(text) = normalize_fn(raw.as_bytes())
            && build_all(&text).is_some()
        {
            docs.push(text);
        }
    }
    let (mut trials, mut wrong, mut slowest) = (0u64, 0u64, 0u128);
    for (d, text) in docs.iter().enumerate() {
        let index = build_all(text).unwrap();
        let scanned = JsonValue::new(text);
        // Up to 150 pointers of the document, 8 elements per array.
        let mut pointers = vec![String::new()];
        let mut all = Vec::new();
        while let Some(p) = pointers.pop() {
            if all.len() > 150 {
                break;
            }
            let v = scanned.pointer(&p).unwrap().unwrap();
            if let Some(m) = v.members() {
                for (n, _) in m {
                    pointers.push(format!("{p}/{}", n.replace('~', "~0").replace('/', "~1")));
                }
            }
            if let Some(e) = v.elements() {
                pointers.extend((0..e.count().min(8)).map(|i| format!("{p}/{i}")));
            }
            all.push(p);
        }
        let navigate = |index: &[u8]| -> u64 {
            let doc = JsonValue::stored(text, Some(index));
            let _ = (doc.get("k1"), doc.element(3));
            (all.iter())
                .filter(|p| {
                    let got = doc.pointer(p).unwrap().map(|v| v.text());
                    got != scanned.pointer(p).unwrap().map(|v| v.text())
                })
                .count() as u64
        };
        for trial in 0..25 {
            let mut damaged = index.clone();
            let kind = trial % 5;
            match kind {
                0 => {
                    for _ in 0..1 + rng.below(4) {
                        let at = rng.below(damaged.len());
                        damaged[at] = rng.next() as u8;
                    }
                }
                1 => damaged.truncate(rng.below(damaged.len())),
                2 => damaged.extend((0..1 + rng.below(20)).map(|_| rng.next() as u8)),
                3 => {
                    let w = usize::from(damaged[0].clamp(1, 4));
                    let at = 1 + rng.below(damaged.len().saturating_sub(w).max(1));
                    for b in damaged.iter_mut().skip(at).take(w) {
                        *b = 0xff;
                    }
                }
                _ => damaged = build_all(&docs[(d + 1) % docs.len()]).unwrap(),
            }
            let start = Instant::now();
            let differ = navigate(&damaged);
            slowest = slowest.max(start.elapsed().as_millis());
            trials += 1;
            // Cut short, or another text's: the index is not used.
            if kind == 1 || kind == 4 {
                assert_eq!(differ, 0, "kind {kind}");
            }
            wrong += differ;
        }
    }
    // The counts are informational: a damaged index may give a wrong value (L2). What the test asserts is that every
    // trial ends without a panic, and in bounded work: one navigation over a damaged index of these documents (at most a
    // few KiB) has taken at most 143 ms in a debug build; 5 s, 35 times that, leaves room for a loaded runner and still
    // fails a navigation that rescans the text for every step.
    eprintln!(
        "damage: {trials} trials, {wrong} pointer results differing from the scan, slowest {slowest} ms"
    );
    assert!(
        slowest < 5_000,
        "a damaged index made one navigation take {slowest} ms"
    );
}

/// The last root property of an object over 1 KiB is reached without scanning the text before it: the text before it
/// is broken (a `]` where a number was, which stops a scan), and the index still finds `z`; a scan does not.
#[test]
fn the_last_property_and_element_are_reached_without_scanning() {
    let members: Vec<String> = (0..120).map(|i| format!("\"p{i:03}\":{i:03}")).collect();
    let text = format!("{{{},\"z\":42}}", members.join(","));
    assert!(text.len() > 1_000);
    let index = build_all(&text).unwrap();
    let broken = text.replacen("\"p000\":000", "\"p000\":]00", 1);
    assert_eq!(broken.len(), text.len());
    let by_index = JsonValue::stored(&broken, Some(&index));
    let by_scan = JsonValue::new(&broken);
    assert_eq!(by_index.get("z").map(|v| v.text()), Some("42"));
    assert_ne!(by_scan.get("z").map(|v| v.text()), Some("42"));
    // the same for the last element of a large array
    let items: Vec<String> = (0..300).map(|i| format!("{i:03}")).collect();
    let text = format!("[{},777]", items.join(","));
    let index = build_all(&text).unwrap();
    let broken = text.replacen("[000", "[]00", 1);
    let by_index = JsonValue::stored(&broken, Some(&index));
    assert_eq!(by_index.element(300).map(|v| v.text()), Some("777"));
    assert_ne!(
        JsonValue::new(&broken).element(300).map(|v| v.text()),
        Some("777")
    );
}

/// A1 of the verification (J4): an index is built only within its limit, the room it has beside the text in its row,
/// and its build stops once the items it must write pass it; at the exact limit it is built, one byte under it not, in
/// both widths; and an array of 2,000,000 small elements with no room gets none.
#[test]
fn an_index_over_its_limit_is_not_built() {
    let items = |n: usize| format!("[{}0]", "0,".repeat(n - 1));
    for text in [items(200), items(16_383), items(40_000), object_of(70_000)] {
        let full = build_all(&text).unwrap();
        assert_eq!(build(&text, full.len()).as_deref(), Some(&full[..]));
        assert_eq!(build(&text, full.len() - 1), None, "{} bytes", full.len());
    }
    // A text under 64 KiB whose index at width 2 would pass 65,535 bytes, with no room for width 4.
    assert_eq!(build(&items(16_383), usize::from(u16::MAX)), None);
    let large = items(2_000_000);
    assert_eq!(build(&large, 1_000), None);
    assert_eq!(build(&large, 0), None);
}
