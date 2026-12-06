//! The measures of an explained execution (PE11, PE13 of the plans and explain PRD): for each operator of its plan, the
//! rows it gave, whether it gave them all, its time and the memory and spill of its own structures.
//!
//! An ordinary execution measures nothing: only an explanation with execution, or an execution whose store has a sink
//! ([`record`](super::record)), gives its [`Control`] a [`Meter`], and only then do its sources go through [`Measured`]
//! and its reservations count by operator. The operators that a
//! query's stages run (`filter`, `sort`, `limit`, `project`, `aggregate`) are not sources: the cursor counts them where
//! its stages change ([`Tally`](super::cursor::Tally)), never per row.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::Result;

use super::exec::{Control, RawRow};
use super::plan::Source;

/// What one operator did, as far as it was measured.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct NodeMeasure {
    /// Whether a [`Measured`] source counted it.
    pub measured: bool,
    /// Whether it was asked for a row: an operator never asked did not start (PE11).
    pub started: bool,
    pub rows: u64,
    /// Whether its source said it had no more rows.
    pub ended: bool,
    /// The wall-clock time of its reads, its inputs' included.
    pub time: Duration,
    /// The memory its structures keep now, and the most they kept at once.
    pub memory: u64,
    pub peak: u64,
    /// The bytes it wrote to disk.
    pub spill: u64,
}

/// The measures of an execution, by operator in the preorder of its plan.
#[derive(Debug)]
pub(crate) struct Meter {
    /// The node of each operator's path, the one its work and its errors name.
    paths: HashMap<Box<str>, usize>,
    pub nodes: Vec<NodeMeasure>,
    /// The most memory the execution kept at once, and every byte it wrote to disk.
    pub peak: u64,
    pub spilled: u64,
}

impl Meter {
    /// A meter for the operators at `paths`, in preorder.
    pub(crate) fn new(paths: Vec<Box<str>>) -> Meter {
        let nodes = vec![NodeMeasure::default(); paths.len()];
        let paths = paths.into_iter().enumerate().map(|(i, p)| (p, i)).collect();
        Meter {
            paths,
            nodes,
            peak: 0,
            spilled: 0,
        }
    }

    /// The node of the operator at `path`.
    pub(crate) fn node(&self, path: &str) -> Option<usize> {
        self.paths.get(path).copied()
    }

    /// The node of `path`, added after the others when the meter does not have it yet.
    fn register(&mut self, path: String) -> usize {
        let next = self.nodes.len();
        let at = *self.paths.entry(path.into()).or_insert(next);
        if at == next {
            self.nodes.push(NodeMeasure::default());
        }
        at
    }

    /// `bytes` more kept by the operator at `path`, the execution keeping `total` with them.
    pub(crate) fn reserved(&mut self, bytes: u64, path: &str, total: u64) {
        self.peak = self.peak.max(total);
        if let Some(at) = self.node(path) {
            let node = &mut self.nodes[at];
            node.memory = node.memory.saturating_add(bytes);
            node.peak = node.peak.max(node.memory);
        }
    }

    /// `bytes` given back by the operator at `path`.
    pub(crate) fn released(&mut self, bytes: u64, path: &str) {
        if let Some(at) = self.node(path) {
            let node = &mut self.nodes[at];
            node.memory = node.memory.saturating_sub(bytes);
        }
    }

    /// `bytes` written to disk by the operator at `path`.
    pub(crate) fn spilled(&mut self, bytes: u64, path: &str) {
        self.spilled = self.spilled.saturating_add(bytes);
        if let Some(at) = self.node(path) {
            self.nodes[at].spill = self.nodes[at].spill.saturating_add(bytes);
        }
    }
}

/// A source whose rows, time and end count for the operator at `node` of its execution's [`Meter`].
pub(crate) struct Measured<'t> {
    inner: Box<dyn Source<'t> + 't>,
    node: usize,
}

/// `source`, the rows of the operator at `path`, measured when `control` has a meter that knows that path; as it is
/// otherwise, so that an ordinary execution pays nothing.
pub(crate) fn measured<'t>(
    source: Box<dyn Source<'t> + 't>,
    control: &mut Control,
    path: &str,
) -> Box<dyn Source<'t> + 't> {
    let Some(meter) = control.meter.as_deref_mut() else {
        return source;
    };
    match meter.node(path) {
        Some(node) => {
            meter.nodes[node].measured = true;
            Box::new(Measured {
                inner: source,
                node,
            })
        }
        None => source,
    }
}

/// The name a meter gives the input `at` of a query's union or intersection, which a recorded execution measures as the
/// scan at that place under its plan's key set ([`record`](super::record)): not a JSON Pointer, so that it names no
/// operator of a plan.
pub(crate) fn input_path(at: usize) -> String {
    format!("#{at}")
}

/// `source`, the input `at` of a query's union or intersection, measured when `control` has a meter.
pub(crate) fn measured_input<'t>(
    source: Box<dyn Source<'t> + 't>,
    control: &mut Control,
    at: usize,
) -> Box<dyn Source<'t> + 't> {
    let Some(meter) = control.meter.as_deref_mut() else {
        return source;
    };
    let node = meter.register(input_path(at));
    meter.nodes[node].measured = true;
    Box::new(Measured {
        inner: source,
        node,
    })
}

impl Measured<'_> {
    fn count(&self, control: &mut Control, gave: Option<bool>, start: Instant) {
        let time = start.elapsed();
        if let Some(meter) = control.meter.as_deref_mut() {
            let node = &mut meter.nodes[self.node];
            node.started = true;
            node.time += time;
            match gave {
                Some(true) => node.rows += 1,
                Some(false) => node.ended = true,
                None => {}
            }
        }
    }
}

impl<'t> Source<'t> for Measured<'t> {
    fn next(&mut self, control: &mut Control) -> Result<Option<RawRow<'t>>> {
        let start = Instant::now();
        let next = self.inner.next(control);
        let gave = next.as_ref().ok().map(Option::is_some);
        self.count(control, gave, start);
        next
    }

    fn next_into(&mut self, control: &mut Control, slot: &mut RawRow<'t>) -> Result<bool> {
        let start = Instant::now();
        let next = self.inner.next_into(control, slot);
        let gave = next.as_ref().ok().copied();
        self.count(control, gave, start);
        next
    }
}
