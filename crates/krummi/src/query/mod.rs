//! Queries of one table (17.1, the single-table queries PRD): the typed query that the documents crate
//! `krummi-query` reads and writes, its binding, normalization, planning and execution.
//!
//! This module is the engine's side of the queries; applications use them through `krummi-query`, which holds the
//! JSON documents, the fluent API and the agent functions, so that only it depends on `serde` (CS11 of the queries
//! PRD).

mod access;
mod bind;
mod compare;
mod cursor;
mod exact;
mod exec;
mod limits;
pub mod model;
mod normalize;
mod plan;
mod sort;
mod spill;
mod statement;

pub use access::{QueryTx, TableAccess};
pub use bind::{ResultColumn, normalized};
pub use cursor::{Batch, Cursor, Row};
#[cfg(feature = "test-hooks")]
pub use exec::testing;
pub use limits::{
    CancelToken, DEFAULT_BATCH_ROWS, DocumentBudgets, EXECUTION_BUDGETS, ExecuteOptions,
    ExecutionBudgets, ExecutionLimits, JSON_NESTING, MAX_BATCH_ROWS, PrepareLimits, QueryLimits,
};
pub use model::*;
pub use plan::Considered;
pub use statement::{Args, PreparedColumn, QueryShared, Statement, check_value};
