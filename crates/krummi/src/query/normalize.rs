//! The normalization of a predicate (CU7 of the single-table queries PRD, document 4 of the table design).
//!
//! Nested `and` and `or` are flattened; `not` goes inward by De Morgan's laws down to an order comparison, which it
//! inverts, or to an `eq`, an `in`, a `prefix`, a `like`, an `is_null` or an `exists`, over which it stays (TJ12 of the
//! text and JSON conditions PRD); double negations go; repeated arguments of an `and` or `or` go, and one left with a
//! single argument becomes it; and the arguments are sorted: first the comparisons, `in`, `prefix`, `like`, `is_null`
//! and `exists` (also under a `not`) by their operand (its column's name by its bytes; then its path step by step, a
//! position before a name, names by their bytes and positions by their value, a path that is a prefix of another first;
//! then its read, none first and the others by the bytes of their written descriptors), then by their operation in the
//! order `eq`, `lt`, `le`, `gt`, `ge`, `in`, `prefix`, `like`, `is_null`, `exists`, each followed by its `not`, then by
//! the parameter's number;
//! then the quantifiers (TJ12), `any` before `all`, by their operand (an element operand before a column's) and then by
//! their normalized `where`, each followed by its `not`;
//! then the nested `and` and `or`, `and` first, two of the same operation comparing their sorted arguments one by one
//! by these same rules up to the first that differs, the shorter first when one is a prefix of the other. The `where`
//! of a quantifier is normalized by these same rules, and `not` stays over a quantifier, never rewritten into the
//! other one. The predicate is never rewritten into a disjunctive or conjunctive normal form.

use std::cmp::Ordering;

use super::model::{CmpOp, Expr, Operand, Quantifier, TextOp};
use crate::table::json::JsonStep;

/// `expr` normalized.
pub fn normalize(expr: &Expr) -> Expr {
    norm(expr, false)
}

/// `expr`, or its negation when `negate`, normalized.
fn norm(expr: &Expr, negate: bool) -> Expr {
    match expr {
        Expr::Not { arg, .. } => norm(arg, !negate),
        Expr::And { args, at } | Expr::Or { args, at } => {
            // De Morgan: the negation of an `and` is the `or` of the negations, and the reverse.
            let and = matches!(expr, Expr::And { .. }) != negate;
            let mut flat = Vec::with_capacity(args.len());
            for arg in args {
                match norm(arg, negate) {
                    Expr::And { args, .. } if and => flat.extend(args),
                    Expr::Or { args, .. } if !and => flat.extend(args),
                    other => flat.push(other),
                }
            }
            flat.sort_by(compare);
            flat.dedup_by(|a, b| compare(a, b) == Ordering::Equal);
            if flat.len() == 1 {
                return flat.pop().expect("one argument");
            }
            let at = at.clone();
            if and {
                Expr::And { args: flat, at }
            } else {
                Expr::Or { args: flat, at }
            }
        }
        Expr::Cmp { op, col, value, at } if negate => match op.negated() {
            Some(op) => Expr::Cmp {
                op,
                col: col.clone(),
                value: value.clone(),
                at: at.clone(),
            },
            None => not(expr.clone()),
        },
        Expr::Quantified {
            quantifier,
            array,
            condition,
            at,
        } => {
            let quantified = Expr::Quantified {
                quantifier: *quantifier,
                array: array.clone(),
                condition: Box::new(norm(condition, false)),
                at: at.clone(),
            };
            if negate { not(quantified) } else { quantified }
        }
        Expr::In { .. }
        | Expr::Text { .. }
        | Expr::IsNull { .. }
        | Expr::Exists { .. }
        | Expr::Cmp { .. }
            if negate =>
        {
            not(expr.clone())
        }
        leaf => leaf.clone(),
    }
}

fn not(expr: Expr) -> Expr {
    let at = expr.at().clone();
    Expr::Not {
        arg: Box::new(expr),
        at,
    }
}

/// The rank of a leaf's operation in the order of CU7, its `not` right after it.
fn leaf_rank(op: CmpOrOther, negated: bool) -> u8 {
    let base = match op {
        CmpOrOther::Cmp(CmpOp::Eq) => 0,
        CmpOrOther::Cmp(CmpOp::Lt) => 2,
        CmpOrOther::Cmp(CmpOp::Le) => 4,
        CmpOrOther::Cmp(CmpOp::Gt) => 6,
        CmpOrOther::Cmp(CmpOp::Ge) => 8,
        CmpOrOther::In => 10,
        CmpOrOther::Text(TextOp::Prefix) => 12,
        CmpOrOther::Text(TextOp::Like) => 14,
        CmpOrOther::IsNull => 16,
        CmpOrOther::Exists => 18,
    };
    base + u8::from(negated)
}

#[derive(Clone, Copy)]
enum CmpOrOther {
    Cmp(CmpOp),
    In,
    Text(TextOp),
    IsNull,
    Exists,
}

/// A leaf as the order of CU7 compares it: its operand, its operation's rank and its parameter.
fn leaf_key(expr: &Expr) -> Option<(&Operand, u8, usize)> {
    let (inner, negated) = match expr {
        Expr::Not { arg, .. } => (&**arg, true),
        other => (other, false),
    };
    Some(match inner {
        Expr::Cmp { op, col, value, .. } => {
            (col, leaf_rank(CmpOrOther::Cmp(*op), negated), value.index)
        }
        Expr::In { col, values, .. } => (col, leaf_rank(CmpOrOther::In, negated), values.index),
        Expr::Text { op, col, value, .. } => {
            (col, leaf_rank(CmpOrOther::Text(*op), negated), value.index)
        }
        Expr::IsNull { col, .. } => (col, leaf_rank(CmpOrOther::IsNull, negated), 0),
        Expr::Exists { col, .. } => (col, leaf_rank(CmpOrOther::Exists, negated), 0),
        _ => return None,
    })
}

/// A quantifier as the order of TJ12 compares it: `any` first, then its operand, its `where`, and whether it is negated.
fn quantifier_key(expr: &Expr) -> Option<(Quantifier, &Operand, &Expr, bool)> {
    let (inner, negated) = match expr {
        Expr::Not { arg, .. } => (&**arg, true),
        other => (other, false),
    };
    match inner {
        Expr::Quantified {
            quantifier,
            array,
            condition,
            ..
        } => Some((*quantifier, array, condition, negated)),
        _ => None,
    }
}

/// The order of the operands of TJ12: an element operand first, then by the column's name, the path and the read.
pub(crate) fn compare_operands(a: &Operand, b: &Operand) -> Ordering {
    let steps = |o: &Operand| o.path.clone().unwrap_or_default();
    let step = |x: &JsonStep, y: &JsonStep| match (x, y) {
        (JsonStep::Position(x), JsonStep::Position(y)) => x.cmp(y),
        (JsonStep::Position(_), JsonStep::Name(_)) => Ordering::Less,
        (JsonStep::Name(_), JsonStep::Position(_)) => Ordering::Greater,
        (JsonStep::Name(x), JsonStep::Name(y)) => x.as_bytes().cmp(y.as_bytes()),
    };
    let (pa, pb) = (steps(a), steps(b));
    (b.elem.cmp(&a.elem))
        .then_with(|| a.col.name.as_bytes().cmp(b.col.name.as_bytes()))
        .then_with(|| {
            (pa.iter().zip(&pb))
                .map(|(x, y)| step(x, y))
                .find(|o| o.is_ne())
                .unwrap_or_else(|| pa.len().cmp(&pb.len()))
        })
        .then_with(|| match (&a.read, &b.read) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => x.descriptor().as_bytes().cmp(y.descriptor().as_bytes()),
        })
        // An operand with a distance after the same operand without one; then by metric, in the order `l2`, `dot`,
        // `cosine`, `hamming`, and by the number of the query vector's parameter (VQ12).
        .then_with(|| match (&a.distance, &b.distance) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => {
                (x.metric.code().cmp(&y.metric.code())).then(x.to.index.cmp(&y.to.index))
            }
        })
}

/// The order of the arguments of a normalized `and` or `or` (CU7, TJ12); `Equal` only for the same expression.
pub fn compare(a: &Expr, b: &Expr) -> Ordering {
    if let (Some((ca, ra, pa)), Some((cb, rb, pb))) = (leaf_key(a), leaf_key(b)) {
        return compare_operands(ca, cb).then(ra.cmp(&rb)).then(pa.cmp(&pb));
    }
    if let (Some((qa, oa, wa, na)), Some((qb, ob, wb, nb))) = (quantifier_key(a), quantifier_key(b))
    {
        // `any` before `all`; the `where` of each compares as a list of one argument.
        let all = |q: Quantifier| q == Quantifier::All;
        return (all(qa).cmp(&all(qb)))
            .then_with(|| compare_operands(oa, ob))
            .then_with(|| compare(wa, wb))
            .then(na.cmp(&nb));
    }
    // Leaves, then quantifiers, then groups.
    let class = |e: &Expr| match (leaf_key(e), quantifier_key(e)) {
        (Some(_), _) => 0,
        (None, Some(_)) => 1,
        (None, None) => 2,
    };
    class(a).cmp(&class(b)).then_with(|| {
        let (and_a, args_a) = group(a);
        let (and_b, args_b) = group(b);
        // `and` before `or`, then argument by argument; a prefix first.
        and_b.cmp(&and_a).then_with(|| {
            for (x, y) in args_a.iter().zip(args_b) {
                match compare(x, y) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            args_a.len().cmp(&args_b.len())
        })
    })
}

/// Whether a group is an `and`, and its arguments.
fn group(expr: &Expr) -> (bool, &[Expr]) {
    match expr {
        Expr::And { args, .. } => (true, args),
        Expr::Or { args, .. } => (false, args),
        _ => unreachable!("a normalized group is an `and` or an `or`"),
    }
}
