//! The text operations of a filter (TJ2–TJ4 of the text and JSON conditions PRD): `prefix` and `like`, which compare
//! the folded forms of a value and of its parameter under the collation of the operand (IC2 of the collation PRD);
//! `binary`, and `bytes`, compare them as they are.
//!
//! A `like` pattern matches the whole value: `%` any sequence of zero or more characters, `_` exactly one, and any other
//! character itself; `\` escapes `%`, `_` and `\`, and before anything else or at the end makes the pattern invalid,
//! which the admission of an execution checks (TJ18). A character is a Unicode scalar of the folded form: the value is
//! folded whole, and the pattern literal run by literal run (the text between two wildcards), so that in `ci` the
//! pattern `stra__e` matches `Straße`, folded `strasse`. The match is greedy and retries from the last `%` one character
//! further on a mismatch, which takes at most in proportion to the product of the lengths, whatever the pattern.

use crate::Result;
use crate::table::Collation;
use crate::table::collation::fold;
use crate::table::value::Value;

use super::exec::{Control, Held};

/// The character of a pattern that escapes the next one (TJ3).
const ESCAPE: char = '\\';

/// Whether `value` starts with `prefix`, both values of a `string` operand of `collation` or of a `bytes` one; `None`
/// when either is null (TJ2).
pub(crate) fn prefix(collation: Collation, value: &Value<'_>, prefix: &Value<'_>) -> Option<bool> {
    match (value, prefix) {
        (Value::String(v), Value::String(p)) => Some(
            fold(collation, v)
                .as_bytes()
                .starts_with(fold(collation, p).as_bytes()),
        ),
        (Value::Bytes(v), Value::Bytes(p)) => Some(v.starts_with(p)),
        _ => None,
    }
}

/// Whether every `\` of `pattern` is followed by `%`, `_` or `\` (TJ3).
pub(crate) fn valid_pattern(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == ESCAPE && !matches!(chars.next(), Some('%' | '_' | ESCAPE)) {
            return false;
        }
    }
    true
}

/// What follows the literal part of a pattern (TJ15 of the text and JSON conditions PRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rest {
    /// Nothing: the pattern has no unescaped wildcard, so it matches its literal part alone.
    None,
    /// Only a final `%`: it matches the values that start with its literal part.
    Any,
    /// Another wildcard, or more.
    Other,
}

/// The literal part of the pattern `pattern`, up to its first unescaped wildcard and unescaped, not folded (empty when
/// it starts with one), and what follows it (TJ14, TJ15). The pattern was admitted: a `\` at its end stands for
/// nothing.
pub(crate) fn literal_prefix(pattern: &str) -> (String, Rest) {
    let mut literal = String::new();
    let mut chars = pattern.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '%' | '_' => {
                let rest = if c == '%' && at + 1 == pattern.len() {
                    Rest::Any
                } else {
                    Rest::Other
                };
                return (literal, rest);
            }
            ESCAPE => literal.extend(chars.next().map(|(_, c)| c)),
            other => literal.push(other),
        }
    }
    (literal, Rest::None)
}

/// Whether `value` starts with the literal part of the `like` pattern `pattern` ([`literal_prefix`]), under
/// `collation`; `None` when either is null: what a `like_prefix` interval of a plan holds (TJ14).
pub(crate) fn like_prefix(
    collation: Collation,
    value: &Value<'_>,
    pattern: &Value<'_>,
) -> Option<bool> {
    let Value::String(p) = pattern else {
        return None;
    };
    let literal = Value::String(literal_prefix(p).0.into());
    prefix(collation, value, &literal)
}

/// What a pattern's character stands for once its literal runs are folded.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Token {
    /// A character of a literal run.
    Char(char),
    /// `_`: exactly one character.
    One,
    /// `%`: any sequence of characters.
    Many,
}

/// A `like` pattern tokenized for the collation of its operand: what an execution keeps of it while it compares its
/// rows, built once and kept in the execution's memory budget (CS8), so that comparing a row allocates nothing beyond
/// the folding of the value.
#[derive(Debug)]
pub(crate) struct Pattern {
    tokens: Vec<Token>,
}

impl Pattern {
    /// The tokens of `pattern`, each literal run folded whole under `collation`, kept in `held` for the work of the
    /// node at `path`: the text of a literal run while they are read, then the tokens, each counted before it is
    /// allocated, so that passing the memory budget fails there (CF4 of the one-row cursor PRD), and running out of
    /// memory fails with the out-of-memory class (P13). The pattern was admitted: a `\` at its end stands for nothing.
    pub(crate) fn new(
        collation: Collation,
        pattern: &str,
        held: &mut Held,
        control: &mut Control,
        path: &str,
    ) -> Result<Pattern> {
        let run_bytes = pattern.len() as u64;
        held.reserve(control, run_bytes, path)?;
        let mut run = Vec::new();
        krummi_tx::try_reserve(&mut run, pattern.len())?;
        let mut run = String::from_utf8(run).expect("an empty text");
        let mut count = 0;
        tokenize(collation, pattern, &mut run, |_| count += 1);
        let bytes = (count as u64).saturating_mul(size_of::<Token>() as u64);
        held.reserve(control, bytes, path)?;
        let mut tokens = Vec::new();
        krummi_tx::try_reserve(&mut tokens, count)?;
        tokenize(collation, pattern, &mut run, |t| tokens.push(t));
        drop(run);
        held.release(control, run_bytes, path);
        Ok(Pattern { tokens })
    }
}

/// Whether `value` matches the `like` pattern `pattern`, tokenized for `collation`, the collation of the `string`
/// operand `value`; `None` when the value is null (TJ3).
pub(crate) fn like(collation: Collation, value: &Value<'_>, pattern: &Pattern) -> Option<bool> {
    let Value::String(v) = value else {
        return None;
    };
    let value = fold(collation, v);
    let (matched, steps) = matches(&value, &pattern.tokens);
    #[cfg(feature = "test-hooks")]
    super::exec::testing::note_like_steps(steps);
    #[cfg(not(feature = "test-hooks"))]
    let _ = steps;
    Some(matched)
}

/// Each token of `pattern` to `token`, each literal run folded whole under `collation`, read in `run`, which has room
/// for the whole pattern.
fn tokenize(collation: Collation, pattern: &str, run: &mut String, mut token: impl FnMut(Token)) {
    let flush = |run: &mut String, token: &mut dyn FnMut(Token)| {
        fold(collation, run)
            .chars()
            .for_each(|c| token(Token::Char(c)));
        run.clear();
    };
    run.clear();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' | '_' => {
                flush(run, &mut token);
                token(if c == '%' { Token::Many } else { Token::One });
            }
            ESCAPE => run.extend(chars.next()),
            other => run.push(other),
        }
    }
    flush(run, &mut token);
}

/// Whether the folded `value` matches `tokens` from its start to its end, and the steps it took: each character
/// compared or skipped, and each `%` read. A mismatch goes back to the token after the last `%`, which then takes one
/// more character of the value; earlier `%` never need to take more, because the tokens after a `%` and before the
/// next match a fixed number of characters, whose first match is as good as any later one. Each retry starts one
/// character further, so the steps are at most about the product of the lengths.
fn matches(value: &str, tokens: &[Token]) -> (bool, u64) {
    let first = |at: usize| value[at..].chars().next();
    // The byte of the value and the token being compared, and, after a `%`, the token after it and the byte from which
    // the rest is being matched.
    let (mut at, mut token) = (0, 0);
    let mut retry: Option<(usize, usize)> = None;
    let mut steps = 0u64;
    loop {
        steps += 1;
        let Some(c) = first(at) else {
            // The value is consumed: only `%` may be left.
            let rest = &tokens[token.min(tokens.len())..];
            return (rest.iter().all(|t| *t == Token::Many), steps);
        };
        match tokens.get(token) {
            Some(Token::Many) => {
                token += 1;
                retry = Some((token, at));
                continue;
            }
            Some(Token::One) => {
                (at, token) = (at + c.len_utf8(), token + 1);
                continue;
            }
            Some(Token::Char(t)) if *t == c => {
                (at, token) = (at + c.len_utf8(), token + 1);
                continue;
            }
            _ => {}
        }
        let Some((after, from)) = retry else {
            return (false, steps);
        };
        let skipped = first(from).expect("the retry starts before the value's end");
        let from = from + skipped.len_utf8();
        retry = Some((after, from));
        (at, token) = (from, after);
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    fn text(t: &str) -> Value<'_> {
        Value::String(Cow::Borrowed(t))
    }

    /// The tokens of `pattern` under `collation`, without a budget.
    fn tokens(collation: Collation, pattern: &str) -> Vec<Token> {
        let mut tokens = Vec::new();
        tokenize(collation, pattern, &mut String::new(), |t| tokens.push(t));
        tokens
    }

    fn like_of(collation: Collation, value: &str, pattern: &str) -> bool {
        let pattern = Pattern {
            tokens: tokens(collation, pattern),
        };
        like(collation, &text(value), &pattern).expect("not null")
    }

    #[test]
    fn text_like_matches_wildcards_escapes_and_folded_characters() {
        let binary = Collation::Binary;
        for (value, pattern, expected) in [
            ("abc", "abc", true),
            ("abc", "a_c", true),
            ("abc", "a%", true),
            ("abc", "%c", true),
            ("abc", "%b%", true),
            ("abc", "%", true),
            ("", "%", true),
            ("", "", true),
            ("", "_", false),
            ("abc", "ab", false),
            ("abc", "abcd", false),
            ("a%c", "a\\%c", true),
            ("abc", "a\\%c", false),
            ("a_c", "a\\_c", true),
            ("abc", "a\\_c", false),
            ("a\\c", "a\\\\c", true),
            ("aXbXc", "%X%X%", true),
            ("aXb", "%X%X%", false),
            ("ñ", "_", true),
            ("añb", "a_b", true),
        ] {
            assert_eq!(
                like_of(binary, value, pattern),
                expected,
                "{value} {pattern}"
            );
        }
        assert!(!like_of(Collation::Ci, "Straße", "stra_e"));
        assert!(like_of(Collation::Ci, "Straße", "stra__e"));
        assert!(like_of(Collation::Ci, "Straße", "%SS%"));
        assert!(like_of(Collation::CiAi, "JOSÉ", "jose"));
        assert!(!like_of(Collation::Ci, "JOSÉ", "jose"));
        let any = Pattern {
            tokens: tokens(binary, "%"),
        };
        assert_eq!(like(binary, &Value::Null, &any), None);
    }

    #[test]
    fn text_literal_prefix_stops_at_the_first_unescaped_wildcard() {
        for (pattern, literal, rest) in [
            ("Jose", "Jose", Rest::None),
            ("Jose%", "Jose", Rest::Any),
            ("Jos_", "Jos", Rest::Other),
            ("%ose", "", Rest::Other),
            ("%", "", Rest::Any),
            ("a%b%", "a", Rest::Other),
            ("x\\%%", "x%", Rest::Any),
            ("a\\_b", "a_b", Rest::None),
            ("back\\\\%", "back\\", Rest::Any),
            ("", "", Rest::None),
        ] {
            assert_eq!(
                literal_prefix(pattern),
                (literal.to_owned(), rest),
                "{pattern}"
            );
        }
        let ci = Collation::Ci;
        assert_eq!(
            like_prefix(ci, &text("JOSEFA"), &text("jos_x%")),
            Some(true)
        );
        assert_eq!(like_prefix(ci, &text("JUAN"), &text("jos%")), Some(false));
        assert_eq!(like_prefix(ci, &Value::Null, &text("jos%")), None);
    }

    #[test]
    fn text_valid_pattern_wants_an_escaped_wildcard_or_escape() {
        for pattern in ["", "%", "a\\%", "\\_", "\\\\", "x\\\\\\%"] {
            assert!(valid_pattern(pattern), "{pattern}");
        }
        for pattern in ["\\", "a\\", "\\a", "%\\x%", "\\\\\\"] {
            assert!(!valid_pattern(pattern), "{pattern}");
        }
    }

    #[test]
    fn text_prefix_compares_folded_texts_and_bytes() {
        assert_eq!(
            prefix(Collation::Ci, &text("Josefa"), &text("JOSE")),
            Some(true)
        );
        assert_eq!(
            prefix(Collation::Binary, &text("Josefa"), &text("JOSE")),
            Some(false)
        );
        let bytes = |b: &'static [u8]| Value::Bytes(Cow::Borrowed(b));
        assert_eq!(
            prefix(Collation::Binary, &bytes(&[1, 2]), &bytes(&[1])),
            Some(true)
        );
        assert_eq!(
            prefix(Collation::Binary, &bytes(&[1]), &bytes(&[])),
            Some(true)
        );
        assert_eq!(prefix(Collation::Binary, &Value::Null, &bytes(&[])), None);
    }

    #[test]
    fn text_like_takes_at_most_the_product_of_the_lengths() {
        let value = "a".repeat(2_000);
        for pattern in ["%a%a%a%a%a%a%a%a%b", "%%%%%%%%b", "%_%_%_%_b", "a%a%a%a%"] {
            let tokens = tokens(Collation::Binary, pattern);
            let (_, steps) = matches(&value, &tokens);
            assert!(
                steps <= ((value.len() + 1) * (tokens.len() + 1)) as u64,
                "{pattern}: {steps}"
            );
        }
    }
}
