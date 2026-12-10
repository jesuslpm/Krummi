//! The JSON Schemas of the kinds of documents (CU20 of the single-table queries PRD; U6 of design document 11; PE17;
//! TJ19 of the text and JSON conditions PRD; VQ14 of the vectors in queries PRD), each of its current version:
//! `query/1.2`, `plan/1.2`, `execution/1.3`, `explain/1.2`, `store/1.2`, `result/1.1` and `comparison/1.1`, draft 2020-12,
//! for generators and documentation. A document
//! of an earlier version is valid against the schema of its kind too. They describe the grammar and the members; Krummi's
//! validator stays the authority, and the rules that need the catalog (a column exists, a type matches) or the reading
//! order are not in them. Nor are most rules of versions: a schema takes any `1.N`, a later one too, which the reader
//! rejects, and takes the constructs of the current version in a document of an earlier one, such as a `prefix` in a
//! `query/1`, which the reader also rejects (TJ19). It ties to a version only what a document holds and a store's
//! multi-entry indexes: an `execution/1` holds a query of 17.1, an `execution/1.1` a query or a plan of 17.1 and 17.2,
//! an `execution/1.2` one of 17.1 to 17.3, an `explain/1` a plan and a query of 17.2, an `explain/1.1` those of 17.2 and
//! 17.3; only a `store/1.1` or later has an index with `elements`, and from `store/1.2` on every vector index has its
//! `metric`, which an earlier one has not; and a `result/1.1` has its `exact` or an `i8` vector column. They are not
//! distributed as files.

/// The kinds that have a JSON Schema. `Execution` describes `execution/1.3`, whose statement is a query or a plan; a
/// document of `execution/1` is valid against it too, with a query of 17.1, one of `execution/1.1` with a query or a
/// plan of 17.1 and 17.2, and one of `execution/1.2` with one of 17.1 to 17.3 (PE22, TJ19, VQ14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Query,
    Execution,
    Store,
    Plan,
    Explain,
    /// `result/1.1`, which only Krummi writes (PE15, PE22, VQ11); a `result/1` is valid against it too.
    Result,
    /// `comparison/1`, which only Krummi writes (PE16, PE22).
    Comparison,
}

/// The names of the scalar types of parameters, in both the declarations and the elements of lists.
const SCALARS: &str = r#"["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "string", "bytes", "date", "time", "timestamp", "duration", "uuid", "ulid", "json"]"#;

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
          "name": {"type": "string"}}, "required": ["type", "element"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "vector"}, "element": {"enum": ["f32", "f16", "i8", "bit"]},
          "dim": {"type": "integer", "minimum": 1, "maximum": 4096}, "name": {"type": "string"}},
          "required": ["type", "element", "dim"], "additionalProperties": false}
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
    "path": {"type": "array", "minItems": 1, "maxItems": 128, "items": {"oneOf": [{"type": "string"},
      {"type": "integer", "minimum": 0, "maximum": 4294967295}]}},
    "elem": {"type": "array", "maxItems": 128, "items": {"oneOf": [{"type": "string"},
      {"type": "integer", "minimum": 0, "maximum": 4294967295}]}},
    "operand": {"oneOf": [{"required": ["col"], "not": {"required": ["elem"]}}, {"required": ["elem"],
      "not": {"anyOf": [{"required": ["col"]}, {"required": ["path"]}]}}]},
    "read": {
      "oneOf": [
        {"type": "object", "properties": {"type": {"const": "string"}, "collation": {"enum": ["binary", "ci", "ci_ai"]}},
          "required": ["type"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"enum": ["bool", "i64", "u64", "f64", "date", "timestamp"]}},
          "required": ["type"], "additionalProperties": false},
        {"type": "object", "properties": {"type": {"const": "decimal"}, "precision": {"type": "integer", "minimum": 1,
          "maximum": 38}, "scale": {"type": "integer", "minimum": 0, "maximum": 38}},
          "required": ["type", "precision", "scale"], "additionalProperties": false}
      ]
    },
    "ref": {"type": "object", "properties": {"param": {"type": "integer", "minimum": 0}}, "required": ["param"],
      "additionalProperties": false},
    "distance": {"type": "object", "properties": {"metric": {"enum": ["l2", "dot", "cosine", "hamming"]},
      "to": {"$ref": "#/$defs/ref"}}, "required": ["metric", "to"], "additionalProperties": false},
    "identity": {"type": "string", "pattern": "^[0-9a-f]{16}$"},
    "expr": {
      "oneOf": [
        {"type": "object", "properties": {"op": {"enum": ["eq", "lt", "le", "gt", "ge", "prefix", "like"]},
          "col": {"type": "string"}, "elem": {"$ref": "#/$defs/elem"}, "path": {"$ref": "#/$defs/path"},
          "read": {"$ref": "#/$defs/read"}, "distance": {"$ref": "#/$defs/distance"}, "value": {"$ref": "#/$defs/ref"}},
          "required": ["op", "value"],
          "allOf": [{"$ref": "#/$defs/operand"}], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "in"}, "col": {"type": "string"},
          "elem": {"$ref": "#/$defs/elem"}, "path": {"$ref": "#/$defs/path"}, "read": {"$ref": "#/$defs/read"},
          "distance": {"$ref": "#/$defs/distance"}, "values": {"$ref": "#/$defs/ref"}}, "required": ["op", "values"],
          "allOf": [{"$ref": "#/$defs/operand"}],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "is_null"}, "col": {"type": "string"},
          "elem": {"$ref": "#/$defs/elem"}, "path": {"$ref": "#/$defs/path"}, "read": {"$ref": "#/$defs/read"},
          "distance": {"$ref": "#/$defs/distance"}},
          "required": ["op"], "allOf": [{"$ref": "#/$defs/operand"}], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "exists"}, "col": {"type": "string"},
          "elem": {"$ref": "#/$defs/elem", "minItems": 1}, "path": {"$ref": "#/$defs/path"}}, "required": ["op"],
          "oneOf": [{"required": ["col", "path"], "not": {"required": ["elem"]}}, {"required": ["elem"],
            "not": {"anyOf": [{"required": ["col"]}, {"required": ["path"]}]}}],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"enum": ["any", "all"]}, "col": {"type": "string"},
          "elem": {"$ref": "#/$defs/elem"}, "path": {"$ref": "#/$defs/path"}, "where": {"$ref": "#/$defs/expr"}},
          "required": ["op", "where"], "allOf": [{"$ref": "#/$defs/operand"}], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"enum": ["and", "or"]}, "args": {"type": "array",
          "items": {"$ref": "#/$defs/expr"}, "minItems": 2}}, "required": ["op", "args"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "not"}, "arg": {"$ref": "#/$defs/expr"}},
          "required": ["op", "arg"], "additionalProperties": false}
      ]
    },
    "sort_keys": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
      "col": {"type": "string"}, "path": {"$ref": "#/$defs/path"}, "read": {"$ref": "#/$defs/read"},
      "distance": {"$ref": "#/$defs/distance"}, "desc": {"type": "boolean"}, "nulls": {"enum": ["first", "last"]}},
      "required": ["col"], "additionalProperties": false}},
    "aggregates": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
      "fn": {"enum": ["count", "min", "max", "sum", "avg"]}, "col": {"type": "string"},
      "path": {"$ref": "#/$defs/path"}, "read": {"$ref": "#/$defs/read"}, "distance": {"$ref": "#/$defs/distance"},
      "as": {"type": "string", "minLength": 1}}, "required": ["fn", "as"], "additionalProperties": false}},
    "columns": {"type": "array", "minItems": 1, "items": {"oneOf": [{"type": "string"},
      {"type": "object", "properties": {"col": {"type": "string"}, "path": {"$ref": "#/$defs/path"},
        "read": {"$ref": "#/$defs/read"}, "distance": {"$ref": "#/$defs/distance"},
        "as": {"type": "string", "minLength": 1}}, "required": ["col", "as"],
        "anyOf": [{"required": ["path"]}, {"required": ["read"]}, {"required": ["distance"]}],
        "additionalProperties": false}]}},
    "names": {"type": "array", "items": {"type": "string"}},
    "nonempty_names": {"type": "array", "minItems": 1, "items": {"type": "string"}},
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
        {"type": "object", "properties": {"op": {"const": "sort"}, "keys": {"$ref": "#/$defs/sort_keys"},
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
    "nearest": {"type": "object", "properties": {"op": {"const": "nearest"}, "col": {"type": "string"},
      "distance": {"$ref": "#/$defs/distance"}, "k": {"$ref": "#/$defs/ref"}, "approximate": {"type": "boolean"},
      "input": {"$ref": "#/$defs/below_output"}}, "required": ["op", "col", "distance", "k", "input"],
      "additionalProperties": false},
    "root": {
      "oneOf": [
        {"$ref": "#/$defs/below_project"},
        {"$ref": "#/$defs/nearest"},
        {"type": "object", "properties": {"op": {"const": "project"}, "columns": {"$ref": "#/$defs/columns"},
          "input": {"oneOf": [{"$ref": "#/$defs/below_project"}, {"$ref": "#/$defs/nearest"}]}},
          "required": ["op", "columns", "input"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "aggregate"}, "aggregates": {"$ref": "#/$defs/aggregates"}, "input": {"$ref": "#/$defs/below_output"}},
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

/// The definitions of `plan/1` that a query does not have: the pinned identities, the intervals and the twelve
/// operators. They use the shared definitions of [`QUERY_DEFS`].
const PLAN_DEFS: &str = r##""pinned": {"type": "object", "additionalProperties": {"$ref": "#/$defs/identity"}},
    "table_ref": {"type": "object", "properties": {"table": {"type": "string", "minLength": 1},
      "id": {"$ref": "#/$defs/identity"}, "schema_state": {"$ref": "#/$defs/identity"},
      "schema_version": {"type": "integer", "minimum": 0}, "columns": {"$ref": "#/$defs/pinned"},
      "indexes": {"$ref": "#/$defs/pinned"}},
      "required": ["table", "id", "schema_state", "schema_version", "columns", "indexes"],
      "additionalProperties": false},
    "eq_value": {
      "oneOf": [
        {"$ref": "#/$defs/ref"},
        {"type": "object", "properties": {"is_null": {"const": true}}, "required": ["is_null"],
          "additionalProperties": false}
      ]
    },
    "bounds": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
      "value": {"$ref": "#/$defs/ref"}, "inclusive": {"type": "boolean"}}, "required": ["value", "inclusive"],
      "additionalProperties": false}},
    "interval": {"type": "object", "properties": {
      "eq": {"type": "array", "minItems": 1, "items": {"$ref": "#/$defs/eq_value"}},
      "lower": {"$ref": "#/$defs/bounds"}, "upper": {"$ref": "#/$defs/bounds"},
      "prefix": {"$ref": "#/$defs/ref"}, "like_prefix": {"$ref": "#/$defs/ref"}}, "additionalProperties": false},
    "ranges": {"type": "array", "minItems": 1, "items": {"$ref": "#/$defs/interval"}},
    "dir": {"enum": ["forward", "backward"]},
    "operator": {
      "oneOf": [
        {"type": "object", "properties": {"op": {"const": "table_scan"}, "table": {"type": "string"},
          "ranges": {"$ref": "#/$defs/ranges"}, "dir": {"$ref": "#/$defs/dir"}, "cols": {"$ref": "#/$defs/names"}},
          "required": ["op", "table", "ranges", "dir", "cols"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "index_scan"}, "index": {"type": "string"},
          "ranges": {"$ref": "#/$defs/ranges"}, "dir": {"$ref": "#/$defs/dir"}, "cols": {"$ref": "#/$defs/names"}},
          "required": ["op", "index", "ranges", "dir", "cols"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "key_lookup"}, "table": {"type": "string"},
          "cols": {"$ref": "#/$defs/nonempty_names"}, "input": {"$ref": "#/$defs/operator"}},
          "required": ["op", "table", "cols", "input"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "filter"}, "predicate": {"$ref": "#/$defs/expr"},
          "input": {"$ref": "#/$defs/operator"}}, "required": ["op", "predicate", "input"],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "project"}, "columns": {"$ref": "#/$defs/columns"},
          "input": {"$ref": "#/$defs/operator"}}, "required": ["op", "columns", "input"],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "sort"}, "keys": {"$ref": "#/$defs/sort_keys"},
          "input": {"$ref": "#/$defs/operator"}}, "required": ["op", "keys", "input"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "limit"}, "count": {"$ref": "#/$defs/ref"},
          "offset": {"$ref": "#/$defs/ref"}, "input": {"$ref": "#/$defs/operator"}},
          "required": ["op", "input"], "anyOf": [{"required": ["count"]}, {"required": ["offset"]}],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "aggregate"}, "aggregates": {"$ref": "#/$defs/aggregates"},
          "input": {"$ref": "#/$defs/operator"}}, "required": ["op", "aggregates", "input"],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "top_k"}, "keys": {"$ref": "#/$defs/sort_keys"},
          "k": {"$ref": "#/$defs/ref"}, "offset": {"$ref": "#/$defs/ref"}, "input": {"$ref": "#/$defs/operator"}},
          "required": ["op", "keys", "k", "input"], "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "nearest"}, "col": {"type": "string"},
          "distance": {"$ref": "#/$defs/distance"}, "k": {"$ref": "#/$defs/ref"}, "index": {"type": "string"},
          "input": {"$ref": "#/$defs/operator"}}, "required": ["op", "col", "distance", "k", "input"],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "key_union"}, "inputs": {"type": "array",
          "minItems": 1, "items": {"$ref": "#/$defs/operator"}}}, "required": ["op", "inputs"],
          "additionalProperties": false},
        {"type": "object", "properties": {"op": {"const": "key_intersect"}, "inputs": {"type": "array",
          "minItems": 2, "items": {"$ref": "#/$defs/operator"}}}, "required": ["op", "inputs"],
          "additionalProperties": false}
      ]
    },
    "plan": {
      "type": "object",
      "properties": {
        "krummi": {"type": "string", "pattern": "^plan/1(\\.(0|[1-9][0-9]*))?$"},
        "refs": {"type": "array", "minItems": 1, "maxItems": 1, "items": {"$ref": "#/$defs/table_ref"}},
        "params": {"type": "array", "items": {"$ref": "#/$defs/param_type"}},
        "root": {"$ref": "#/$defs/operator"}
      },
      "required": ["krummi", "refs", "params", "root"],
      "additionalProperties": false
    }"##;

/// The definitions of an explanation's `diagnostics` (PE11): the members of an execution in each entry of `nodes` only
/// when `execution` is there, and its `error` only when it failed.
const EXPLAIN_DEFS: &str = r##""u64": {"type": "string", "pattern": "^(0|[1-9][0-9]*)$"},
    "f64": {"oneOf": [{"type": "number"}, {"enum": ["NaN", "Infinity", "-Infinity"]}]},
    "node": {"type": "object", "properties": {"node": {"type": "string"}, "est_rows": {"$ref": "#/$defs/f64"},
      "confidence": {"enum": ["exact", "estimated", "average", "upper_bound"]}, "cost": {"$ref": "#/$defs/f64"}},
      "required": ["node", "est_rows", "confidence", "cost"], "additionalProperties": false},
    "measured_node": {"type": "object", "properties": {"node": {"type": "string"}, "est_rows": {"$ref": "#/$defs/f64"},
      "confidence": {"enum": ["exact", "estimated", "average", "upper_bound"]}, "cost": {"$ref": "#/$defs/f64"},
      "rows": {"$ref": "#/$defs/u64"}, "completed": {"type": "boolean"}, "time_us": {"$ref": "#/$defs/u64"},
      "memory_bytes": {"$ref": "#/$defs/u64"}, "spill_bytes": {"$ref": "#/$defs/u64"},
      "path": {"enum": ["approximate", "exact"]}},
      "required": ["node", "est_rows", "confidence", "cost", "rows", "completed", "time_us", "memory_bytes",
        "spill_bytes"], "additionalProperties": false},
    "execution": {"type": "object", "properties": {"outcome": {"enum": ["finished", "failed"]},
      "error": {"type": "object"}, "rows": {"$ref": "#/$defs/u64"}, "rows_examined": {"$ref": "#/$defs/u64"},
      "pages": {"$ref": "#/$defs/u64"}, "cpu_us": {"$ref": "#/$defs/u64"}, "duration_us": {"$ref": "#/$defs/u64"},
      "memory_bytes": {"$ref": "#/$defs/u64"}, "spill_bytes": {"$ref": "#/$defs/u64"}},
      "required": ["outcome", "rows", "rows_examined", "pages", "cpu_us", "duration_us", "memory_bytes",
        "spill_bytes"], "additionalProperties": false,
      "oneOf": [{"properties": {"outcome": {"const": "finished"}, "error": false}},
        {"properties": {"outcome": {"const": "failed"}}, "required": ["error"]}]},
    "diagnostics": {"oneOf": [
      {"type": "object", "properties": {"search_truncated": {"type": "boolean"},
        "nodes": {"type": "array", "minItems": 1, "items": {"$ref": "#/$defs/node"}}},
        "required": ["search_truncated", "nodes"], "additionalProperties": false},
      {"type": "object", "properties": {"search_truncated": {"type": "boolean"},
        "nodes": {"type": "array", "minItems": 1, "items": {"$ref": "#/$defs/measured_node"}},
        "execution": {"$ref": "#/$defs/execution"}},
        "required": ["search_truncated", "nodes", "execution"], "additionalProperties": false}
    ]}"##;

/// The descriptor of a column's type, in `store/1` and in the columns of `result/1` (CU20, PE15).
const COLUMN_TYPE: &str = r##""column_type": {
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
    },"##;

/// The definitions of `result/1` besides the column type (PE15): its columns, as the cursor describes them.
const RESULT_DEFS: &str = r##""columns": {"type": "array", "items": {"type": "object", "properties": {
      "name": {"type": "string"}, "type": {"$ref": "#/$defs/column_type"}, "nullable": {"type": "boolean"}},
      "required": ["name", "type", "nullable"], "additionalProperties": false}}"##;

/// The definitions of `comparison/1` (PE16): the work of an execution, the kinds of difference and the error object of
/// CU19.
const COMPARISON_DEFS: &str = r##""u64": {"type": "string", "pattern": "^(0|[1-9][0-9]*)$"},
    "work": {"type": "object", "properties": {"rows_examined": {"$ref": "#/$defs/u64"}, "pages": {"$ref": "#/$defs/u64"},
      "duration_us": {"$ref": "#/$defs/u64"}}, "required": ["rows_examined", "pages", "duration_us"],
      "additionalProperties": false},
    "error": {"type": "object", "properties": {"class": {"type": "string"}, "code": {"type": "string"},
      "path": {"type": "string"}, "line": {"type": "integer"}, "column": {"type": "integer"}, "expected": true,
      "found": true, "message": {"type": "string"}}, "required": ["class", "message"], "additionalProperties": false},
    "difference": {"oneOf": [
      {"type": "object", "properties": {"kind": {"const": "columns"}}, "required": ["kind"],
        "additionalProperties": false},
      {"type": "object", "properties": {"kind": {"const": "count"}, "expected": {"$ref": "#/$defs/u64"},
        "found": {"$ref": "#/$defs/u64"}}, "required": ["kind", "expected", "found"], "additionalProperties": false},
      {"type": "object", "properties": {"kind": {"const": "order"}, "position": {"$ref": "#/$defs/u64"}},
        "required": ["kind", "position"], "additionalProperties": false},
      {"type": "object", "properties": {"kind": {"const": "row"}, "row": {"type": "array"}},
        "required": ["kind", "row"], "additionalProperties": false},
      {"type": "object", "properties": {"kind": {"const": "error"}, "error": {"$ref": "#/$defs/error"}},
        "required": ["kind", "error"], "additionalProperties": false}
    ]}"##;

/// The JSON Schema of `kind`, as a JSON text.
pub fn json_schema(kind: DocumentKind) -> String {
    let defs = QUERY_DEFS.replace("@SCALARS@", SCALARS);
    match kind {
        DocumentKind::Plan => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/plan/1.2",
  "title": "plan/1.2", "$ref": "#/$defs/plan", "$defs": {{{defs}, {PLAN_DEFS}}}}}"##
        ),
        DocumentKind::Explain => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/explain/1.2",
  "title": "explain/1.2", "type": "object",
  "properties": {{
    "krummi": {{"type": "string", "pattern": "^explain/1(\\.(0|[1-9][0-9]*))?$"}},
    "plan": {{"$ref": "#/$defs/plan"}},
    "query": {{"$ref": "#/$defs/query"}},
    "args": {{"type": "array"}},
    "diagnostics": {{"$ref": "#/$defs/diagnostics"}}
  }},
  "required": ["krummi", "plan", "diagnostics"], "additionalProperties": false,
  "allOf": [{{"anyOf": [{{"properties": {{"krummi": {{"pattern": "^explain/1\\.[1-9][0-9]*$"}}}}}},
      {{"properties": {{"plan": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.0)?$"}}}}}},
        "query": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.0)?$"}}}}}}}}}}]}},
    {{"anyOf": [{{"properties": {{"krummi": {{"pattern": "^explain/1\\.([2-9]|[1-9][0-9]+)$"}}}}}},
      {{"properties": {{"plan": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.[01])?$"}}}}}},
        "query": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.[01])?$"}}}}}}}}}}]}}],
  "$defs": {{{EXPLAIN_DEFS}, {defs}, {PLAN_DEFS}}}}}"##
        ),
        DocumentKind::Query => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/query/1.2",
  "title": "query/1.2", "$ref": "#/$defs/query", "$defs": {{{defs}}}}}"##
        ),
        DocumentKind::Execution => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/execution/1.3",
  "title": "execution/1.3", "type": "object",
  "properties": {{
    "krummi": {{"type": "string", "pattern": "^execution/1(\\.(0|[1-9][0-9]*))?$"}},
    "statement": {{"oneOf": [{{"$ref": "#/$defs/query"}}, {{"$ref": "#/$defs/plan"}}]}},
    "args": {{"type": "array"}},
    "limits": {{"type": "object", "properties": {{
      "memory_bytes": {{"$ref": "#/$defs/u64"}}, "spill_bytes": {{"$ref": "#/$defs/u64"}},
      "rows_examined": {{"$ref": "#/$defs/u64"}}, "deadline_ms": {{"$ref": "#/$defs/u64"}},
      "max_lookup_points": {{"$ref": "#/$defs/u64"}}}}, "additionalProperties": false}}
  }},
  "required": ["krummi", "statement", "args"], "additionalProperties": false,
  "allOf": [{{"anyOf": [{{"properties": {{"statement": {{"$ref": "#/$defs/query"}}}}}},
      {{"properties": {{"krummi": {{"pattern": "^execution/1\\.[1-9][0-9]*$"}}}}}}]}},
    {{"anyOf": [{{"properties": {{"statement": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.0)?$"}}}}}}}}}},
      {{"properties": {{"krummi": {{"pattern": "^execution/1\\.([2-9]|[1-9][0-9]+)$"}}}}}}]}},
    {{"anyOf": [{{"properties": {{"statement": {{"properties": {{"krummi": {{"pattern": "^(query|plan)/1(\\.[01])?$"}}}}}}}}}},
      {{"properties": {{"krummi": {{"pattern": "^execution/1\\.([3-9]|[1-9][0-9]+)$"}}}}}}]}}],
  "$defs": {{"u64": {{"type": "string", "pattern": "^(0|[1-9][0-9]*)$"}}, {defs}, {PLAN_DEFS}}}}}"##
        ),
        DocumentKind::Store => r##"{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/store/1.2",
  "title": "store/1.2", "type": "object",
  "properties": {
    "krummi": {"type": "string", "pattern": "^store/1(\\.(0|[1-9][0-9]*))?$"},
    "tables": {"type": "array", "items": {"$ref": "#/$defs/table"}}
  },
  "required": ["krummi", "tables"], "additionalProperties": false,
  "anyOf": [{"properties": {"krummi": {"pattern": "^store/1\\.[1-9][0-9]*$"}}},
    {"properties": {"tables": {"items": {"properties": {"indexes": {"items": {"not": {"required": ["elements"]}}}}}}}}],
  "allOf": [{"anyOf": [{"properties": {"krummi": {"pattern": "^store/1\\.([2-9]|[1-9][0-9]+)$"}}},
      {"properties": {"tables": {"items": {"properties": {"vector_indexes": {"items": {"not": {"required": ["metric"]}}}}}}}}]},
    {"anyOf": [{"properties": {"krummi": {"pattern": "^store/1(\\.[01])?$"}}},
      {"properties": {"tables": {"items": {"properties": {"vector_indexes": {"items": {"required": ["metric"]}}}}}}}]}],
  "$defs": {
    "identity": {"type": "string", "pattern": "^[0-9a-f]{16}$"},
    @COLUMN_TYPE@
    "path": {"type": "array", "maxItems": 128, "items": {"oneOf": [{"type": "string"},
      {"type": "integer", "minimum": 0, "maximum": 4294967295}]}},
    "elements": {
      "type": "object",
      "properties": {
        "col": {"type": "string"}, "path": {"$ref": "#/$defs/path"},
        "keys": {"type": "array", "minItems": 1, "maxItems": 32, "items": {"type": "object", "properties": {
          "elem": {"$ref": "#/$defs/path"}, "read": {"$ref": "#/$defs/column_type"}, "desc": {"type": "boolean"},
          "nulls": {"enum": ["first", "last"]}}, "required": ["elem", "read", "desc", "nulls"],
          "additionalProperties": false}}
      },
      "required": ["col", "path", "keys"], "additionalProperties": false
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
          "elements": {"$ref": "#/$defs/elements"},
          "include": {"type": "array", "items": {"type": "string"}}},
          "required": ["name", "id", "unique", "keys", "include"], "additionalProperties": false}},
        "vector_indexes": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"},
          "id": {"$ref": "#/$defs/identity"}, "col": {"type": "string"},
          "metric": {"enum": ["l2", "dot", "cosine", "hamming"]}}, "required": ["name", "id", "col"],
          "additionalProperties": false}}
      },
      "required": ["name", "id", "schema_version", "schema_state", "index_state", "columns", "primary_key", "indexes",
        "vector_indexes"],
      "additionalProperties": false
    }
  }
}"##
        .replace("@COLUMN_TYPE@", COLUMN_TYPE),
        // A `result/1` has no `exact`: the subschema `false`, which no value meets, forbids the member. A `result/1.1`
        // is written for a statement with a `nearest`, with `exact` (VQ11), or for a result with an `i8` vector column,
        // whose values have their scale (VQ14): one without `exact` has such a column. Whether the statement had a
        // `nearest`, which would require `exact`, the document does not say, so the schema cannot check it.
        DocumentKind::Result => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/result/1.1",
  "title": "result/1.1", "type": "object",
  "properties": {{
    "krummi": {{"enum": ["result/1", "result/1.1"]}},
    "columns": {{"$ref": "#/$defs/columns"}},
    "rows": {{"type": "array", "items": {{"type": "array"}}}},
    "truncated": {{"type": "boolean"}},
    "exact": {{"type": "boolean"}}
  }},
  "required": ["krummi", "columns", "rows", "truncated"], "additionalProperties": false,
  "allOf": [{{"anyOf": [{{"properties": {{"krummi": {{"const": "result/1.1"}}}}}}, {{"properties": {{"exact": false}}}}]}},
    {{"anyOf": [{{"properties": {{"krummi": {{"const": "result/1"}}}}}}, {{"required": ["exact"]}},
      {{"properties": {{"columns": {{"contains": {{"properties": {{"type": {{"properties": {{"element": {{"const": "i8"}}}},
        "required": ["element"]}}}}}}}}}}}}]}}],
  "$defs": {{{COLUMN_TYPE}
    {RESULT_DEFS}}}}}"##
        ),
        DocumentKind::Comparison => format!(
            r##"{{"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": "https://krummi.dev/schema/comparison/1.1",
  "title": "comparison/1.1", "type": "object",
  "properties": {{
    "krummi": {{"enum": ["comparison/1", "comparison/1.1"]}},
    "verdict": {{"enum": ["admissible", "not_admissible", "engine_defect"]}},
    "difference": {{"$ref": "#/$defs/difference"}},
    "candidate": {{"$ref": "#/$defs/work"}},
    "reference": {{"$ref": "#/$defs/work"}}
  }},
  "required": ["krummi", "verdict", "candidate", "reference"], "additionalProperties": false,
  "oneOf": [{{"properties": {{"verdict": {{"const": "admissible"}}, "difference": false}}}},
    {{"properties": {{"verdict": {{"enum": ["not_admissible", "engine_defect"]}}}}, "required": ["difference"]}}],
  "$defs": {{{COMPARISON_DEFS}}}}}"##
        ),
    }
}
