//! Queries of one table (17.1, the single-table queries PRD): the typed query that the documents crate
//! `krummi-query` reads and writes, its binding, normalization, planning and execution.
//!
//! This module is the engine's side of the queries; applications use them through `krummi-query`, which holds the
//! JSON documents, the fluent API and the agent functions, so that only it depends on `serde` (CS11 of the queries
//! PRD).

mod access;
mod bind;
mod bind_plan;
mod compare;
mod cursor;
mod diagnose;
mod exact;
mod exec;
mod explain;
mod extract;
mod keyset;
mod limits;
mod lower;
mod metrics;
pub mod model;
mod nearest;
mod normalize;
mod operators;
mod plan;
mod plan_exec;
mod plan_of;
mod record;
mod sort;
mod spill;
mod statement;
mod text;
mod tree;

pub use access::{QueryTx, TableAccess};
pub use bind::{ResultColumn, normalized};
pub use bind_plan::validate_plan;
pub use cursor::{Cursor, Row};
pub use diagnose::Confidence;
#[cfg(feature = "test-hooks")]
pub use exec::testing;
pub use explain::{
    Diagnostics, ExecutionDiagnostics, Explain, ExplainCheck, Explanation, NodeDiagnostics,
    NodeMeasures,
};
pub use limits::{
    CancelToken, DocumentBudgets, EXECUTION_BUDGETS, ExecuteOptions, ExecutionBudgets,
    ExecutionLimits, JSON_NESTING, PrepareLimits, QueryLimits,
};
pub use model::*;
pub use nearest::NearestPath;
pub use operators::{
    EqValue, NameRef, Op, Operator, Pinned, Plan, Range, RangeBound, Scan, ScanDir, TableRef,
};
pub use plan::Considered;
pub use record::{
    ExecutionRecord, ExecutionSink, Origin, Outcome, RecordNode, RecordedStatement, Role,
};
pub use statement::{ArgRef, Args, PreparedColumn, QueryShared, Statement, check_value};

/// Not part of the interface: how many logical pages the transactions of this thread have read since it started, which
/// `krummi-query` counts across the executions of a comparison as their `pages` (PE16). It only grows, and wraps.
#[doc(hidden)]
pub fn thread_pages_read() -> u64 {
    krummi_tx::thread_pages_read()
}
