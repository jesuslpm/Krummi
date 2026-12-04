//! AC-CS9 (CS11 of the queries PRD; the annotation to D12 of the root PRD): beyond the engine's, the normal dependencies
//! of the queries crate are only those of the list of D12 (`serde`, `serde_core`, `serde_derive` and the crates it
//! uses to compile, `proc-macro2`, `quote`, `syn` and `unicode-ident`, and `serde_json` with `itoa`, `memchr` and
//! `zmij`); no crate of the engine depends on `serde` normally; and no crate of the engine or of the queries depends on
//! an MCP server, an asynchronous runtime or an AI SDK.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The names of the crates in the normal dependency tree of `package`, on every target. `--locked` and not `--offline`:
/// a machine that has only built for its own target lacks the crates of the others, which Cargo then downloads.
fn tree(package: &str) -> BTreeSet<String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("Cargo.toml");
    let output = Command::new(cargo)
        .args([
            "tree",
            "--locked",
            "--edges",
            "normal",
            "--target",
            "all",
            "--prefix",
            "none",
            "--format",
            "{p}",
            "--manifest-path",
        ])
        .arg(&manifest)
        .args(["-p", package])
        .output()
        .expect("cargo tree runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// The crates the queries crate may depend on beyond the engine's (the annotation to D12 of the root PRD).
const ALLOWED: [&str; 12] = [
    "krummi-query",
    "serde",
    "serde_core",
    "serde_derive",
    "proc-macro2",
    "quote",
    "syn",
    "unicode-ident",
    "serde_json",
    "itoa",
    "memchr",
    "zmij",
];

/// Names of crates of MCP servers, asynchronous runtimes and AI SDKs (U8 of design document 11).
const FORBIDDEN: [&str; 12] = [
    "tokio",
    "async-std",
    "smol",
    "async-executor",
    "rmcp",
    "mcp-sdk",
    "mcp-server",
    "anthropic",
    "anthropic-sdk",
    "async-openai",
    "openai",
    "llm",
];

#[test]
fn ac_cs9_the_queries_crate_depends_on_the_engine_and_the_list_of_d12_only() {
    let queries = tree("krummi-query");
    let engine = tree("krummi");
    let beyond: BTreeSet<&str> = queries
        .iter()
        .filter(|c| !engine.contains(*c))
        .map(String::as_str)
        .collect();
    let allowed: BTreeSet<&str> = ALLOWED.into_iter().collect();
    assert!(
        beyond.is_subset(&allowed),
        "{beyond:?} beyond the list of D12"
    );
    for needed in ["serde", "serde_json"] {
        assert!(queries.contains(needed), "{queries:?}");
    }
    for package in ["krummi", "krummi-pager", "krummi-tree", "krummi-tx"] {
        let normal = tree(package);
        assert!(
            !normal.iter().any(|c| c.starts_with("serde")),
            "{package} depends on serde: {normal:?}"
        );
    }
    for name in FORBIDDEN {
        assert!(!queries.contains(name), "{name} reaches the queries crate");
    }
}
