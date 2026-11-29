//! The budgets of documents, planning and executions, their defaults and hard maxima (CU16 and the table of limits of
//! the single-table queries PRD), and the cancellation token.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use krummi_pager::{Detail, ErrorKind, QueryError};

use crate::{Error, Result};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// A budget: its name in documents and errors, its default and its hard maximum (`None` for the budgets that guard
/// time, which have no maximum and default to no limit).
struct Budget {
    name: &'static str,
    default: Option<u64>,
    max: Option<u64>,
}

const DOCUMENT_BYTES: Budget = Budget {
    name: "document_bytes",
    default: Some(MIB),
    max: Some(64 * MIB),
};
const DEPTH: Budget = Budget {
    name: "depth",
    default: Some(64),
    max: Some(128),
};
const NODES: Budget = Budget {
    name: "nodes",
    default: Some(4_096),
    max: Some(65_536),
};
const PARAMS: Budget = Budget {
    name: "params",
    default: Some(1_024),
    max: Some(65_536),
};
const PLANNING: Budget = Budget {
    name: "planning",
    default: Some(65_536),
    max: Some(1_048_576),
};
const PLAN_CACHE: Budget = Budget {
    name: "plan_cache",
    default: Some(256),
    max: Some(65_536),
};
const IN_LIST: Budget = Budget {
    name: "in_list",
    default: Some(10_000),
    max: Some(1_000_000),
};
const MEMORY_BYTES: Budget = Budget {
    name: "memory_bytes",
    default: Some(64 * MIB),
    max: Some(16 * GIB),
};
const SPILL_BYTES: Budget = Budget {
    name: "spill_bytes",
    default: Some(GIB),
    max: Some(1 << 40),
};
const ROWS_EXAMINED: Budget = Budget {
    name: "rows_examined",
    default: None,
    max: None,
};
const DEADLINE_MS: Budget = Budget {
    name: "deadline_ms",
    default: None,
    max: None,
};

/// The JSON nesting ceiling of a document: a ceiling, not a budget (the table of limits).
pub const JSON_NESTING: u32 = 128;
/// The rows of a cursor's batches by default, and their bounds (CU15).
pub const DEFAULT_BATCH_ROWS: u32 = 256;
pub const MAX_BATCH_ROWS: u32 = 65_536;

/// The budgets of reading and planning a document. A budget left `None` takes the store's, and the store's left
/// `None` takes its default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrepareLimits {
    pub document_bytes: Option<u64>,
    pub depth: Option<u64>,
    pub nodes: Option<u64>,
    pub params: Option<u64>,
    pub planning: Option<u64>,
}

/// The budgets of an execution (CU4, CU16): memory, spill, rows examined, time from the call that executes until the
/// cursor ends, and the elements of an `in` list. A budget left `None` takes the store's; `Some(0)` is zero, not "no
/// limit".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExecutionLimits {
    pub memory_bytes: Option<u64>,
    pub spill_bytes: Option<u64>,
    pub rows_examined: Option<u64>,
    pub deadline_ms: Option<u64>,
    pub in_list: Option<u64>,
}

/// The query budgets of a store, set when it opens (CU16): those of documents and planning, those of executions, and
/// the entries of its plan cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueryLimits {
    pub prepare: PrepareLimits,
    pub execution: ExecutionLimits,
    pub plan_cache: Option<u64>,
}

/// A budget above its hard maximum: fails with invalid options naming it and its maximum (CU16).
fn above(budget: &Budget, max: u64, requested: u64) -> Error {
    QueryError::new(
        ErrorKind::InvalidOptions,
        format!(
            "the budget {} of {requested} is above its maximum of {max}",
            budget.name
        ),
    )
    .expected(Detail::text(max.to_string()))
    .found(Detail::text(budget.name))
    .into()
}

/// `value` checked against the budget's maximum.
fn checked(budget: &Budget, value: Option<u64>) -> Result<Option<u64>> {
    match (value, budget.max) {
        (Some(v), Some(max)) if v > max => Err(above(budget, max, v)),
        _ => Ok(value),
    }
}

/// The value a call gives, else the store's, else the default.
fn resolve(budget: &Budget, call: Option<u64>, store: Option<u64>) -> Result<Option<u64>> {
    checked(budget, call)?;
    Ok(call.or(store).or(budget.default))
}

/// The resolved budgets of a document and its planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentBudgets {
    pub document_bytes: u64,
    pub depth: u64,
    pub nodes: u64,
    pub params: u64,
    pub planning: u64,
}

/// The resolved budgets of an execution; `None` is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionBudgets {
    pub memory_bytes: u64,
    pub spill_bytes: u64,
    pub rows_examined: Option<u64>,
    pub deadline_ms: Option<u64>,
    pub in_list: u64,
}

impl ExecutionBudgets {
    /// The deadline of an execution with these budgets that starts now, read from the clock only when they have one;
    /// one the clock cannot hold counts as none (CU16).
    pub(crate) fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline_ms.and_then(|ms| {
            std::time::Instant::now().checked_add(std::time::Duration::from_millis(ms))
        })
    }
}

impl QueryLimits {
    /// Checks every budget against its maximum, when the store opens.
    pub fn check(&self) -> Result<()> {
        let p = &self.prepare;
        let e = &self.execution;
        checked(&DOCUMENT_BYTES, p.document_bytes)?;
        checked(&DEPTH, p.depth)?;
        checked(&NODES, p.nodes)?;
        checked(&PARAMS, p.params)?;
        checked(&PLANNING, p.planning)?;
        checked(&IN_LIST, e.in_list)?;
        checked(&MEMORY_BYTES, e.memory_bytes)?;
        checked(&SPILL_BYTES, e.spill_bytes)?;
        checked(&PLAN_CACHE, self.plan_cache)?;
        Ok(())
    }

    /// The entries of the plan cache.
    pub fn plan_cache_entries(&self) -> u64 {
        self.plan_cache.or(PLAN_CACHE.default).expect("a default")
    }

    /// The budgets of a document prepared with `call`, in the order of the table of limits; the first above its
    /// maximum fails.
    pub fn document(&self, call: &PrepareLimits) -> Result<DocumentBudgets> {
        let s = &self.prepare;
        let get = |b: &Budget, c, v| resolve(b, c, v).map(|v| v.expect("a default"));
        Ok(DocumentBudgets {
            document_bytes: get(&DOCUMENT_BYTES, call.document_bytes, s.document_bytes)?,
            depth: get(&DEPTH, call.depth, s.depth)?,
            nodes: get(&NODES, call.nodes, s.nodes)?,
            params: get(&PARAMS, call.params, s.params)?,
            planning: get(&PLANNING, call.planning, s.planning)?,
        })
    }

    /// The budgets of an execution with `call`, in the order of the table of limits.
    pub fn execution(&self, call: &ExecutionLimits) -> Result<ExecutionBudgets> {
        let s = &self.execution;
        let get = |b: &Budget, c, v| resolve(b, c, v).map(|v| v.expect("a default"));
        Ok(ExecutionBudgets {
            in_list: get(&IN_LIST, call.in_list, s.in_list)?,
            memory_bytes: get(&MEMORY_BYTES, call.memory_bytes, s.memory_bytes)?,
            spill_bytes: get(&SPILL_BYTES, call.spill_bytes, s.spill_bytes)?,
            rows_examined: resolve(&ROWS_EXAMINED, call.rows_examined, s.rows_examined)?,
            deadline_ms: resolve(&DEADLINE_MS, call.deadline_ms, s.deadline_ms)?,
        })
    }
}

/// A budget of an execution that ran out: fails with limit exceeded, naming it in `found` and its value in
/// `expected`, at the path of the node whose work used it (CU19).
pub(crate) fn exceeded(name: &'static str, limit: u64, path: Option<&str>) -> Error {
    let mut error = QueryError::new(
        ErrorKind::LimitExceeded,
        format!("the execution used up its budget {name} of {limit}"),
    )
    .expected(Detail::text(limit.to_string()))
    .found(Detail::text(name));
    error.path = path.map(Into::into);
    error.into()
}

/// The names of the budgets of executions, for errors: those of their [`Budget`]s.
pub(crate) mod names {
    pub const MEMORY_BYTES: &str = super::MEMORY_BYTES.name;
    pub const SPILL_BYTES: &str = super::SPILL_BYTES.name;
    pub const ROWS_EXAMINED: &str = super::ROWS_EXAMINED.name;
    pub const IN_LIST: &str = super::IN_LIST.name;
}

/// What sets one budget of [`ExecutionLimits`].
pub type BudgetSlot = fn(&mut ExecutionLimits) -> &mut Option<u64>;

/// The budgets of an execution by their names in documents, with what sets each one: one table for the members of
/// `limits` in `execution/1`, their reading and their writing.
pub const EXECUTION_BUDGETS: [(&str, BudgetSlot); 5] = [
    (MEMORY_BYTES.name, |l| &mut l.memory_bytes),
    (SPILL_BYTES.name, |l| &mut l.spill_bytes),
    (ROWS_EXAMINED.name, |l| &mut l.rows_examined),
    (DEADLINE_MS.name, |l| &mut l.deadline_ms),
    (IN_LIST.name, |l| &mut l.in_list),
];

/// A token that cancels the executions it was given to, from any thread (CU16). Cloning it gives the same token.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    /// Cancels every execution that has this token; cancelling one that ended does nothing.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether it was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The options of an execution: its budgets, its batches' rows and its cancellation token.
#[derive(Debug, Clone, Default)]
pub struct ExecuteOptions {
    pub limits: ExecutionLimits,
    /// The most rows of a batch, 1 to 65,536; 256 when `None` (CU15).
    pub batch_rows: Option<u32>,
    pub cancel: Option<CancelToken>,
}

impl ExecuteOptions {
    /// The rows of a batch, or invalid options naming the bounds.
    pub(crate) fn batch(&self) -> Result<u32> {
        let rows = self.batch_rows.unwrap_or(DEFAULT_BATCH_ROWS);
        if (1..=MAX_BATCH_ROWS).contains(&rows) {
            Ok(rows)
        } else {
            Err(QueryError::new(
                ErrorKind::InvalidOptions,
                format!("a batch of {rows} rows is outside 1 to {MAX_BATCH_ROWS}"),
            )
            .expected(Detail::text(format!("1 to {MAX_BATCH_ROWS}")))
            .found(Detail::text(rows.to_string()))
            .into())
        }
    }
}
