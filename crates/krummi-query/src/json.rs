//! The syntax phase of a document (CU19 of the single-table queries PRD): `serde_json` reads it into a tree that keeps
//! the order of members, the text of every number and each value's place in the reading order, finding repeated
//! members and the value at the nesting ceiling on the way.
//!
//! `serde_json` gives a visitor a number already parsed, and fails on one that does not fit an `f64`, before any
//! visitor sees it. So a first pass over the bytes, which only tracks strings, collects the text of every number in
//! the order of the text, and replaces a number beyond `f64` by a zero of the same length: positions do not change,
//! and the tree gets the original text of each number in the order the visitor sees them.

use std::cell::{Cell, RefCell};
use std::fmt;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};

/// A value of a document, with its place in the reading order (a pre-order count in the order of the text).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub value: Json,
    pub order: u32,
}

/// A JSON value. Numbers keep their text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Node>),
    /// Members in the order of the text.
    Object(Vec<(String, Node)>),
}

impl Json {
    /// The kind of value, for `found` in errors.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Json::Null => "null",
            Json::Bool(_) => "a boolean",
            Json::Number(_) => "a number",
            Json::String(_) => "a string",
            Json::Array(_) => "an array",
            Json::Object(_) => "an object",
        }
    }
}

/// A segment of a JSON Pointer.
#[derive(Debug, Clone)]
pub(crate) enum Segment {
    Member(String),
    Index(usize),
}

/// `segments` as an RFC 6901 JSON Pointer.
pub(crate) fn pointer(segments: &[Segment]) -> String {
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        match segment {
            Segment::Member(name) => out.push_str(&escape(name)),
            Segment::Index(i) => out.push_str(&i.to_string()),
        }
    }
    out
}

/// A member's name escaped for a JSON Pointer (`~` as `~0`, `/` as `~1`).
pub(crate) fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// Why a document is not a well-formed JSON tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SyntaxError {
    /// Not JSON or not UTF-8, at `line` and `column`, with `serde_json`'s message.
    Malformed {
        line: u64,
        column: u64,
        message: String,
    },
    /// A value past the nesting ceiling of `serde_json`, 128 levels counting the innermost value (so at most 127
    /// nested arrays or objects), at `path`.
    TooDeep { path: String },
    /// A repeated member `name` in the object at `path`.
    Duplicate { path: String, name: String },
}

struct Context<'a> {
    numbers: Vec<&'a str>,
    next_number: Cell<usize>,
    order: Cell<u32>,
    path: RefCell<Vec<Segment>>,
    duplicate: RefCell<Option<SyntaxError>>,
}

impl Context<'_> {
    fn number(&self) -> String {
        let at = self.next_number.get();
        self.next_number.set(at + 1);
        self.numbers.get(at).copied().unwrap_or("0").to_owned()
    }
}

struct Seed<'c, 'a>(&'c Context<'a>);

impl<'de> DeserializeSeed<'de> for Seed<'_, '_> {
    type Value = Node;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        let order = self.0.order.get();
        self.0.order.set(order.saturating_add(1));
        let value = deserializer.deserialize_any(ValueVisitor(self.0))?;
        Ok(Node { value, order })
    }
}

struct ValueVisitor<'c, 'a>(&'c Context<'a>);

impl<'de> Visitor<'de> for ValueVisitor<'_, '_> {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
        Ok(Json::Bool(v))
    }

    fn visit_i64<E>(self, _: i64) -> Result<Json, E> {
        Ok(Json::Number(self.0.number()))
    }

    fn visit_u64<E>(self, _: u64) -> Result<Json, E> {
        Ok(Json::Number(self.0.number()))
    }

    fn visit_f64<E>(self, _: f64) -> Result<Json, E> {
        Ok(Json::Number(self.0.number()))
    }

    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(Json::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Json, E> {
        Ok(Json::String(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        loop {
            self.0.path.borrow_mut().push(Segment::Index(items.len()));
            let item = seq.next_element_seed(Seed(self.0))?;
            self.0.path.borrow_mut().pop();
            match item {
                Some(item) => items.push(item),
                None => return Ok(Json::Array(items)),
            }
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut members: Vec<(String, Node)> = Vec::new();
        // A set of the names, so that finding a repeated one is linear in the object's members.
        let mut names = std::collections::HashSet::new();
        while let Some(name) = map.next_key::<String>()? {
            if !names.insert(name.clone()) {
                let mut duplicate = self.0.duplicate.borrow_mut();
                if duplicate.is_none() {
                    *duplicate = Some(SyntaxError::Duplicate {
                        path: pointer(&self.0.path.borrow()),
                        name: name.clone(),
                    });
                }
            }
            self.0.path.borrow_mut().push(Segment::Member(name.clone()));
            let value = map.next_value_seed(Seed(self.0))?;
            self.0.path.borrow_mut().pop();
            members.push((name, value));
        }
        Ok(Json::Object(members))
    }
}

/// Whether `token` is a number of the JSON grammar.
fn is_number(token: &[u8]) -> bool {
    let mut i = 0;
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < token.len() && token[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > start
    };
    if token.first() == Some(&b'-') {
        i += 1;
    }
    match token.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            digits(&mut i);
        }
        _ => return false,
    }
    if token.get(i) == Some(&b'.') {
        i += 1;
        if !digits(&mut i) {
            return false;
        }
    }
    if matches!(token.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(token.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !digits(&mut i) {
            return false;
        }
    }
    i == token.len()
}

/// The text of every number outside strings, in order, and the document with each number beyond `f64` replaced by a
/// zero of the same length.
fn numbers(text: &[u8]) -> (Vec<&str>, Option<Vec<u8>>) {
    let mut out = Vec::new();
    let mut replaced: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'"' => {
                i += 1;
                while i < text.len() && text[i] != b'"' {
                    i += if text[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                while i < text.len()
                    && matches!(text[i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    i += 1;
                }
                let token = &text[start..i];
                if let Ok(token) = std::str::from_utf8(token) {
                    out.push(token);
                    if is_number(token.as_bytes())
                        && token.parse::<f64>().is_ok_and(f64::is_infinite)
                        && token.len() >= 3
                    {
                        let doc = replaced.get_or_insert_with(|| text.to_vec());
                        doc[start] = b'0';
                        doc[start + 1] = b'e';
                        doc[start + 2..i].fill(b'0');
                    }
                }
            }
            _ => i += 1,
        }
    }
    (out, replaced)
}

/// Reads `text` as a JSON tree, or its first syntax error: a repeated member that comes before the place where
/// `serde_json` stops wins, as it comes first in the reading order.
pub(crate) fn parse(text: &[u8]) -> Result<Node, SyntaxError> {
    let (tokens, replaced) = numbers(text);
    let context = Context {
        numbers: tokens,
        next_number: Cell::new(0),
        order: Cell::new(0),
        path: RefCell::new(Vec::new()),
        duplicate: RefCell::new(None),
    };
    let input = replaced.as_deref().unwrap_or(text);
    let mut deserializer = serde_json::Deserializer::from_slice(input);
    let parsed = Seed(&context)
        .deserialize(&mut deserializer)
        .and_then(|node| deserializer.end().map(|()| node));
    if let Some(duplicate) = context.duplicate.into_inner() {
        return Err(duplicate);
    }
    parsed.map_err(|error| {
        if error.to_string().starts_with("recursion limit exceeded") {
            SyntaxError::TooDeep {
                path: pointer(&context.path.borrow()),
            }
        } else {
            SyntaxError::Malformed {
                line: error.line() as u64,
                column: error.column() as u64,
                message: error.to_string(),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(node: &Node) -> Vec<&str> {
        match &node.value {
            Json::Object(m) => m.iter().map(|(n, _)| n.as_str()).collect(),
            _ => panic!("an object"),
        }
    }

    #[test]
    fn the_tree_keeps_member_order_numbers_and_reading_order() {
        let node = parse(br#"{"b": [1.50, -0, 1e400], "a": {"x": null}}"#).unwrap();
        assert_eq!(members(&node), ["b", "a"]);
        let Json::Object(m) = &node.value else {
            panic!()
        };
        let Json::Array(items) = &m[0].1.value else {
            panic!()
        };
        let texts: Vec<_> = items
            .iter()
            .map(|n| match &n.value {
                Json::Number(t) => t.as_str(),
                _ => panic!(),
            })
            .collect();
        assert_eq!(texts, ["1.50", "-0", "1e400"]);
        assert_eq!(node.order, 0);
        assert_eq!(m[0].1.order, 1);
        assert_eq!(items[2].order, 4);
        assert_eq!(m[1].1.order, 5);
    }

    #[test]
    fn a_repeated_member_names_its_object() {
        let error = parse(br#"{"a": {"x": 1, "x": 2}}"#).unwrap_err();
        assert_eq!(
            error,
            SyntaxError::Duplicate {
                path: "/a".into(),
                name: "x".into()
            }
        );
    }

    #[test]
    fn the_nesting_ceiling_names_the_first_value_too_deep() {
        let mut text = String::new();
        for _ in 0..200 {
            text.push_str("{\"a\":");
        }
        text.push('1');
        for _ in 0..200 {
            text.push('}');
        }
        let SyntaxError::TooDeep { path } = parse(text.as_bytes()).unwrap_err() else {
            panic!()
        };
        // serde_json's ceiling of 128 levels counts the innermost value: 127 arrays or objects nest, 128 do not.
        assert_eq!(path, "/a".repeat(127));
        let nested = |levels: usize| "[".repeat(levels) + &"]".repeat(levels);
        assert!(parse(nested(127).as_bytes()).is_ok());
        assert!(matches!(
            parse(nested(128).as_bytes()),
            Err(SyntaxError::TooDeep { .. })
        ));
    }

    #[test]
    fn malformed_json_has_a_line_and_a_column() {
        let SyntaxError::Malformed { line, column, .. } = parse(b"{\n  \"a\": tru }").unwrap_err()
        else {
            panic!()
        };
        assert_eq!((line, column), (2, 11));
        assert!(matches!(
            parse(b"\"\\ud800\"").unwrap_err(),
            SyntaxError::Malformed { .. }
        ));
        assert!(matches!(
            parse(b"\"\xff\"").unwrap_err(),
            SyntaxError::Malformed { .. }
        ));
        assert!(matches!(
            parse(b"1 2").unwrap_err(),
            SyntaxError::Malformed { .. }
        ));
    }

    #[test]
    fn a_pointer_escapes_its_members() {
        assert_eq!(
            pointer(&[Segment::Member("a/b~c".into()), Segment::Index(3)]),
            "/a~1b~0c/3"
        );
    }
}
