//! The JSON Schemas of the kinds of documents of 17.1 (CU20 of the single-table queries PRD; U6 of design document
//! 11), draft 2020-12, for generators and documentation. They describe the grammar and the members; Krummi's validator
//! stays the authority, and the rules that need the catalog (a column exists, a type matches) or the reading order are
//! not in them. They are not distributed as files.

/// The kinds that have a JSON Schema in 17.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Query,
    Execution,
    Store,
}

/// The names of the scalar types of parameters, in both the declarations and the elements of lists.
const SCALARS: &str = r#"["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "string", "bytes", "date", "time", "timestamp", "duration", "uuid", "ulid"]"#;

/// The shared definitions of the query documents, with `@SCALARS@` in place of the list of scalar types: parameters,
/// references, expressions and nodes.
const QUERY_DEFS: &str = r##""param_type": {
      "oneOf": [
        {"type": "object", "properties": {"type": {"enum": @SCALARS@},
          "name": {"type": "string"}}, "required": ["type"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "decimal"}, "precision": {"type": "integer", "minimum": 1,
          "maximum": 38}, "scale": {"type": "integer", "minimum": 0, "maximum": 38}, "name": {"type": "string"}},
          "required": ["type", "precision", "scale"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "list"}, "element": {"$ref": "#/$defs/element_type"},
          "name": {"type": "string"}}, "required": ["type", "element"], "additionalProperties": false}
      ]
    },
    "element_type": {
      "oneOf": [
        {"type": "object", "properties": {"type": {"enum": @SCALARS@}},
          "required": ["type"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "decimal"}, "precision": {"type": "integer", "minimum": 1,
          "maximum": 38}, "scale": {"type": "integer", "minimum": 0, "maximum": 38}},
          "required": ["type", "precision", "scale"], "additionalProperties": false}
      ]
    },
    "ref": {"type": "object", "properties": {"param": {"type": "integer", "minimum": 0}}, "required": ["param"],
      "additionalProperties": false},
    "identity": {"type": "string", "pattern": "^[0-9a-f]{16}$"},
    "expr": {
      "oneOf": [
        {"type": "object", "properties": {"op": {"enum": ["eq", "lt", "le", "gt", "ge"]}, "col": {"type": "string"},
          "value": {"$ref": "#/$defs/ref"}}, "required": ["op", "col", "value"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "in"}, "col": {"type": "string"},
          "values": {"$ref": "#/$defs/ref"}}, "required": ["op", "col", "values"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "is_null"}, "col": {"type": "string"}},
          "required": ["op", "col"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"enum": ["and", "or"]}, "args": {"type": "array",
          "items": {"$ref": "#/$defs/expr"}, "minItems": 2}}, "required": ["op", "args"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "not"}, "arg": {"$ref": "#/$defs/expr"}},
          "required": ["op", "arg"], "additionalProperties": false}
      ]
    },
    "scan": {"type": "object", "properties": {"op": {"const": "scan"}}, "required": ["op"],
      "additionalProperties": false},
    "below_output": {
      "oneOf": [
        {"$ref": "#/$defs/scan"},
        {"type": "object", "properties": {"op": {"const": "filter"}, "predicate": {"$ref": "#/$defs/expr"},
          "input": {"$ref": "#/$defs/scan"}}, "required": ["op", "predicate", "input"], "additionalProperties": false}
      ]
    },
    "below_limit": {
      "oneOf": [
        {"$ref": "#/$defs/below_output"},
        {"type": "object", "properties": {"op": {"const": "sort"}, "keys": {"type": "array", "minItems": 1, "items": {
          "type": "object", "properties": {"col": {"type": "string"}, "desc": {"type": "boolean"},
          "nulls": {"enum": ["first", "last"]}}, "required": ["col"], "additionalProperties": false}},
          "input": {"$ref": "#/$defs/below_output"}}, "required": ["op", "keys", "input"], "additionalProperties": false}
      ]
    },
    "below_project": {
      "oneOf": [
        {"$ref": "#/$defs/below_limit"},
        {"type": "object", "properties": {"op": {"const": "limit"}, "count": {"$ref": "#/$defs/ref"},
          "offset": {"$ref": "#/$defs/ref"}, "input": {"$ref": "#/$defs/below_limit"}},
          "required": ["op", "input"], "anyOf": [{"required": ["count"]}, {"required": ["offset"]}],
          "additionalProperties": false}
      ]
    },
    "root": {
      "oneOf": [
        {"$ref": "#/$defs/below_project"},
        {"type": "object", "properties": {"op": {"const": "project"}, "columns": {"type": "array", "minItems": 1,
          "items": {"type": "string"}}, "input": {"$ref": "#/$defs/below_project"}},
          "required": ["op", "columns", "input"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "aggregate"}, "aggregates": {"type": "array", "minItems": 1,
          "items": {"type": "object", "properties": {"fn": {"enum": ["count", "min", "max", "sum", "avg"]},
          "col": {"type": "string"}, "as": {"type": "string", "minLength": 1}}, "required": ["fn", "as"],
          "additionalProperties": false}}, "input": {"$ref": "#/$defs/below_output"}},
          "required": ["op", "aggregates", "input"], "additionalProperties": false}
      ]
    },
    "query": {
      "type": "object",
      "properties": {
        "krummi": {"type": "string", "pattern": "^query/1(\\.(0|[1-9][0-9]*))?$"},
        "table": {"type": "string", "minLength": 1},
        "bind": {"type": "object", "properties": {"table": {"$ref": "#/$defs/identity"},
          "columns": {"type": "object", "additionalProperties": {"$ref": "#/$defs/identity"}}},
          "required": ["table", "columns"], "additionalProperties": false},
        "params": {"type": "array", "items": {"$ref": "#/$defs/param_type"}},
        "root": {"$ref": "#/$defs/root"}
      },
      "required": ["krummi", "table", "params", "root"],
      "additionalProperties": false
    }"##;

/// The JSON Schema of `kind`, as a JSON text.
pub fn json_schema(kind: DocumentKind) -> String {
    let defs = QUERY_DEFS.replace("@SCALARS@", SCALARS);
    match kind {
        DocumentKind::Query => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/query/1",
  "title": "query/1", "$ref": "#/$defs/query", "$defs": {{{defs}}}}}"##
        ),
        DocumentKind::Execution => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/execution/1",
  "title": "execution/1", "type": "object",
  "properties": {{
    "krummi": {{"type": "string", "pattern": "^execution/1(\\.(0|[1-9][0-9]*))?$"}},
    "statement": {{"$ref": "#/$defs/query"}},
    "args": {{"type": "array"}},
    "limits": {{"type": "object", "properties": {{
      "memory_bytes": {{"$ref": "#/$defs/u64"}}, "spill_bytes": {{"$ref": "#/$defs/u64"}},
      "rows_examined": {{"$ref": "#/$defs/u64"}}, "deadline_ms": {{"$ref": "#/$defs/u64"}},
      "in_list": {{"$ref": "#/$defs/u64"}}}}, "additionalProperties": false}}
  }},
  "required": ["krummi", "statement", "args"], "additionalProperties": false,
  "$defs": {{"u64": {{"type": "string", "pattern": "^(0|[1-9][0-9]*)$"}}, {defs}}}}}"##
        ),
        DocumentKind::Store => r##"{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/store/1",
  "title": "store/1", "type": "object",
  "properties": {
    "krummi": {"const": "store/1"},
    "tables": {"type": "array", "items": {"$ref": "#/$defs/table"}}
  },
  "required": ["krummi", "tables"], "additionalProperties": false,
  "$defs": {
    "identity": {"type": "string", "pattern": "^[0-9a-f]{16}$"},
    "column_type": {
      "oneOf": [
        {"type": "object", "properties": {"type": {"enum": ["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32",
          "u64", "f32", "f64", "bytes", "date", "time", "timestamp", "duration", "ulid", "json"]}},
          "required": ["type"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "decimal"}, "precision": {"type": "integer"},
          "scale": {"type": "integer"}}, "required": ["type", "precision", "scale"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "uuid"}, "order": {"enum": ["rfc9562", "sql_server"]}},
          "required": ["type", "order"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "string"}, "collation": {"enum": ["binary", "ci",
          "ci_ai"]}}, "required": ["type", "collation"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "vector"}, "element": {"enum": ["f32", "f16", "i8",
          "bit"]}, "dim": {"type": "integer"}, "cosine": {"type": "boolean"}},
          "required": ["type", "element", "dim", "cosine"], "additionalProperties": false}
      ]
    },
    "table": {
      "type": "object",
      "properties": {
        "name": {"type": "string"}, "id": {"$ref": "#/$defs/identity"}, "schema_version": {"type": "integer"},
        "schema_state": {"$ref": "#/$defs/identity"}, "index_state": {"$ref": "#/$defs/identity"},
        "columns": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"},
          "id": {"$ref": "#/$defs/identity"}, "type": {"$ref": "#/$defs/column_type"}, "nullable": {"type": "boolean"}},
          "required": ["name", "id", "type", "nullable"], "additionalProperties": false}},
        "primary_key": {"type": "array", "items": {"type": "string"}},
        "indexes": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"},
          "id": {"$ref": "#/$defs/identity"}, "unique": {"type": "boolean"}, "keys": {"type": "array", "items": {
          "type": "object", "properties": {"col": {"type": "string"}, "desc": {"type": "boolean"},
          "nulls": {"enum": ["first", "last"]}}, "required": ["col", "desc", "nulls"], "additionalProperties": false}},
          "include": {"type": "array", "items": {"type": "string"}}},
          "required": ["name", "id", "unique", "keys", "include"], "additionalProperties": false}},
        "vector_indexes": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"},
          "id": {"$ref": "#/$defs/identity"}, "col": {"type": "string"}}, "required": ["name", "id", "col"],
          "additionalProperties": false}}
      },
      "required": ["name", "id", "schema_version", "schema_state", "index_state", "columns", "primary_key", "indexes",
        "vector_indexes"],
      "additionalProperties": false
    }
  }
}"##
        .to_owned(),
    }
}
