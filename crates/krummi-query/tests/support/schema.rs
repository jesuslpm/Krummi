//! A small JSON Schema validator for the tests, of the keywords Krummi's schemas use: `$ref` to `#/$defs/...`,
//! `type`, `properties`, `required`, `additionalProperties` (a boolean or a schema), `items`, `minItems`, `enum`,
//! `const`, `oneOf`, `anyOf`, `allOf`, `not`, `pattern` (only the anchored forms Krummi's schemas have), `minLength`,
//! `maxItems`, `contains`, `minimum` and `maximum`. It says whether a document is valid, not why.

#![allow(dead_code)]

use serde_json::Value;

pub fn valid(schema: &Value, document: &Value) -> bool {
    check(schema, schema, document)
}

fn resolve<'s>(root: &'s Value, reference: &str) -> &'s Value {
    let path = reference.strip_prefix("#/").expect("a local reference");
    path.split('/').fold(root, |node, part| &node[part])
}

fn check(root: &Value, schema: &Value, v: &Value) -> bool {
    let Some(s) = schema.as_object() else {
        return schema.as_bool().unwrap_or(true);
    };
    if let Some(r) = s.get("$ref").and_then(Value::as_str)
        && !check(root, resolve(root, r), v)
    {
        return false;
    }
    if let Some(t) = s.get("type").and_then(Value::as_str) {
        let ok = match t {
            "object" => v.is_object(),
            "array" => v.is_array(),
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            "null" => v.is_null(),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        return false;
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array)
        && !e.contains(v)
    {
        return false;
    }
    if let Some(one) = s.get("oneOf").and_then(Value::as_array)
        && one.iter().filter(|o| check(root, o, v)).count() != 1
    {
        return false;
    }
    if let Some(any) = s.get("anyOf").and_then(Value::as_array)
        && !any.iter().any(|o| check(root, o, v))
    {
        return false;
    }
    if let Some(all) = s.get("allOf").and_then(Value::as_array)
        && !all.iter().all(|o| check(root, o, v))
    {
        return false;
    }
    if let Some(not) = s.get("not")
        && check(root, not, v)
    {
        return false;
    }
    if let Some(text) = v.as_str() {
        if let Some(min) = s.get("minLength").and_then(Value::as_u64)
            && (text.chars().count() as u64) < min
        {
            return false;
        }
        if let Some(p) = s.get("pattern").and_then(Value::as_str)
            && !pattern(p, text)
        {
            return false;
        }
    }
    if let Some(n) = v.as_f64() {
        if s.get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|m| n < m)
        {
            return false;
        }
        if s.get("maximum")
            .and_then(Value::as_f64)
            .is_some_and(|m| n > m)
        {
            return false;
        }
    }
    if let Some(items) = v.as_array() {
        if let Some(min) = s.get("minItems").and_then(Value::as_u64)
            && (items.len() as u64) < min
        {
            return false;
        }
        if let Some(max) = s.get("maxItems").and_then(Value::as_u64)
            && (items.len() as u64) > max
        {
            return false;
        }
        if let Some(item) = s.get("items")
            && !items.iter().all(|i| check(root, item, i))
        {
            return false;
        }
        if let Some(item) = s.get("contains")
            && !items.iter().any(|i| check(root, item, i))
        {
            return false;
        }
    }
    if let Some(members) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        if let Some(required) = s.get("required").and_then(Value::as_array)
            && !required
                .iter()
                .all(|r| members.contains_key(r.as_str().unwrap()))
        {
            return false;
        }
        for (name, value) in members {
            match props.and_then(|p| p.get(name)) {
                Some(p) => {
                    if !check(root, p, value) {
                        return false;
                    }
                }
                None => match s.get("additionalProperties") {
                    Some(Value::Bool(false)) => return false,
                    Some(extra) if extra.is_object() && !check(root, extra, value) => return false,
                    _ => {}
                },
            }
        }
    }
    true
}

/// The end of the pattern of a kind's versions from 1.1 on.
const FROM_1_1: &str = "/1\\.[1-9][0-9]*$";

/// The anchored patterns of Krummi's schemas: a hexadecimal identity, a decimal `u64`, and the kinds and versions.
fn pattern(p: &str, text: &str) -> bool {
    let digits = |t: &str| {
        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) && (t == "0" || !t.starts_with('0'))
    };
    match p {
        "^[0-9a-f]{16}$" => {
            text.len() == 16
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }
        "^(0|[1-9][0-9]*)$" => digits(text),
        // A document of its kind from version 1.1 on: an execution, which may have a plan; an explanation, which may
        // hold a plan and a query of 17.3; a store, which may have a multi-entry index (TJ19).
        // It assumes every pattern ending in FROM_1_1 is `^` and a plain kind name before it, with no alternation.
        _ if p.ends_with(FROM_1_1) => {
            let kind = &p[1..p.len() - FROM_1_1.len()];
            (text.strip_prefix(kind))
                .and_then(|t| t.strip_prefix("/1."))
                .is_some_and(|minor| digits(minor) && minor != "0")
        }
        // An execution from 1.2 on, which may hold a statement of 17.3 (TJ19).
        "^execution/1\\.([2-9]|[1-9][0-9]+)$" => text
            .strip_prefix("execution/1.")
            .is_some_and(|minor| digits(minor) && minor != "0" && minor != "1"),
        // An execution from 1.3 and an explanation from 1.2 on, which may hold a statement of 17.4 (VQ14).
        "^execution/1\\.([3-9]|[1-9][0-9]+)$" => text
            .strip_prefix("execution/1.")
            .is_some_and(|minor| digits(minor) && !["0", "1", "2"].contains(&minor)),
        "^explain/1\\.([2-9]|[1-9][0-9]+)$" => text
            .strip_prefix("explain/1.")
            .is_some_and(|minor| digits(minor) && minor != "0" && minor != "1"),
        // A store from 1.2 on, which may have the metric of a vector index, and one up to 1.1, which may not (VQ14).
        "^store/1\\.([2-9]|[1-9][0-9]+)$" => text
            .strip_prefix("store/1.")
            .is_some_and(|minor| digits(minor) && minor != "0" && minor != "1"),
        "^store/1(\\.[01])?$" => matches!(text, "store/1" | "store/1.0" | "store/1.1"),
        // A statement of 1.0 or 1.1, which an execution up to 1.2 and an explanation up to 1.1 hold.
        "^(query|plan)/1(\\.[01])?$" => matches!(
            text,
            "query/1" | "query/1.0" | "query/1.1" | "plan/1" | "plan/1.0" | "plan/1.1"
        ),
        // A statement of 1.0, which any execution and explanation holds.
        "^(query|plan)/1(\\.0)?$" => {
            matches!(text, "query/1" | "query/1.0" | "plan/1" | "plan/1.0")
        }
        _ => {
            let kind = p
                .strip_prefix('^')
                .and_then(|p| p.split_once("/1"))
                .map(|(k, _)| k)
                .expect("a kind pattern");
            match text.strip_prefix(kind).and_then(|t| t.strip_prefix("/1")) {
                Some("") => true,
                Some(rest) => rest.strip_prefix('.').is_some_and(digits),
                None => false,
            }
        }
    }
}
