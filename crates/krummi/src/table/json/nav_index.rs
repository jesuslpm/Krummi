//! The navigation index D1 of a stored JSON value (TJ24 of the text and JSON conditions PRD; document 13 of the table
//! design, *Index (D1)*): the entries of the containers whose text spans more than [`SPAN`] bytes, so that reading a
//! property or a position jumps to it instead of scanning the text before it.
//!
//! ```text
//! index  = width:u8 (2 or 4) root:width entries      root: the position of the root's entry in the index
//! entry  = end:width count:width items                end: the position after the container's closing bracket
//! object item = name:width value:width child:width    sorted by the name's bytes in the normalized text
//! array item  = value:width child:width               in order
//! ```
//!
//! `name` is the position of the opening quote of a property's name, `value` that of the first byte of a value, both in
//! the text; `child` is the position of the value's own entry in the index, or 0 when it has none (a container of at
//! most [`SPAN`] bytes, whose own containers are smaller still, or another value). Children are written before their
//! parents. `width` is 2 when the text and the index are both at most 65,535 bytes, else 4.
//!
//! The index is a function of the text (document 13, I8): [`build`] gives the same bytes for the same text, and
//! nothing that is read changes with it (TJ24). Reading does not check it (L1 of the JSON columns PRD): a jump checks
//! that each position it reads is inside the index and the text and has the bytes it must have there, and the
//! navigation scans the text instead when one does not; so a damaged index never panics, never loops, and a jump costs
//! O(log n) reads of the index, n the members of the object, plus the scan of the value it reaches when that value has
//! no entry.

use std::cmp::Ordering;

use krummi_pager::{Error, Result};

use super::nav::{JsonValue, string_end, value_end};
use super::normalize::escaped;

/// A container gets an entry when its text spans more than this many bytes: the threshold that document 13 measured
/// (X4) and TJ24 fixes.
pub(crate) const SPAN: usize = 256;

/// The position of a value without a name: the `name` of an element of an array, which the index does not store.
const NO_NAME: u32 = u32::MAX;

/// A member or element of a container, while [`build`] reads it: the positions of its name and value in the text, and
/// that of the value's entry in the index, 0 when it has none.
#[derive(Clone, Copy)]
struct Item {
    name: u32,
    value: u32,
    child: u32,
}

/// The most items a container can hold and still span at most [`SPAN`] bytes: `k` elements take at least `2k + 1`.
const SMALL_ITEMS: usize = (SPAN - 1) / 2;

/// Why [`build_with`] stops without an index: it cannot be built within its limit, or the system does not give the
/// memory of building it.
enum Stop {
    Over,
    Memory(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Stop {
        Stop::Memory(error)
    }
}

/// How a build takes its memory: through the reservation that fails with out of memory instead of ending the process
/// (P13), for a storage write that must fail with that class, or as the standard collections do.
#[derive(Clone, Copy)]
enum Memory {
    Fallible,
    Infallible,
}

impl Memory {
    /// Room for `additional` more items in `vec`; when it has none, room for at least as many as it holds, so that it
    /// doubles and reserves O(log n) times.
    fn room<T>(self, vec: &mut Vec<T>, additional: usize) -> Result<()> {
        if vec.capacity() - vec.len() >= additional {
            return Ok(());
        }
        let wanted = additional.max(vec.len()).max(8);
        match self {
            Memory::Fallible => krummi_tx::try_reserve(vec, wanted),
            Memory::Infallible => {
                vec.reserve(wanted);
                Ok(())
            }
        }
    }

    /// `item` pushed on `vec`, with [`room`](Self::room) for it.
    fn push<T>(self, vec: &mut Vec<T>, item: T) -> Result<()> {
        self.room(vec, 1)?;
        vec.push(item);
        Ok(())
    }
}

/// The navigation index of the normalized text `text`, or `None` when no container of it spans more than [`SPAN`]
/// bytes, or when the index would take more than `max` bytes: the room it has beside the text in its row (TJ24). Its
/// positions take 2 bytes when the text and the index are at most 65,535 bytes, else 4.
///
/// One pass over the text, without recursion, writing each entry when its container closes. The items of the open
/// containers wait on one stack; those of a container with more than [`SMALL_ITEMS`] will be written, so the build
/// stops as soon as they and the index written so far pass `max`: its memory is bounded by the text and `max`.
pub(crate) fn build(text: &str, max: usize) -> Option<Vec<u8>> {
    build_in(text, max, Memory::Infallible).expect("an infallible reservation does not fail")
}

/// [`build`] for a storage write: its memory is reserved in the fallible way, so that memory the system does not give
/// fails with out of memory instead of ending the process (IX2, P13).
pub(crate) fn try_build(text: &str, max: usize) -> Result<Option<Vec<u8>>> {
    build_in(text, max, Memory::Fallible)
}

/// [`build`], taking its memory as `memory` says.
fn build_in(text: &str, max: usize, memory: Memory) -> Result<Option<Vec<u8>>> {
    let narrow = usize::from(u16::MAX);
    if text.len() <= narrow {
        match build_with(text, 2, max.min(narrow), memory) {
            Ok(index) => return Ok(index),
            Err(Stop::Over) if max > narrow => {}
            Err(Stop::Over) => return Ok(None),
            Err(Stop::Memory(error)) => return Err(error),
        }
    }
    match build_with(text, 4, max, memory) {
        Ok(index) => Ok(index),
        Err(Stop::Over) => Ok(None),
        Err(Stop::Memory(error)) => Err(error),
    }
}

/// [`build`] with positions of `width` bytes, failing when the index passes `limit` bytes.
fn build_with(
    text: &str,
    width: usize,
    limit: usize,
    memory: Memory,
) -> std::result::Result<Option<Vec<u8>>, Stop> {
    let bytes = text.as_bytes();
    if bytes.len() <= SPAN || u32::try_from(bytes.len()).is_err() {
        return Ok(None);
    }
    // Writes within the room reserved for the entry.
    let put = |index: &mut Vec<u8>, n: u32| index.extend_from_slice(&n.to_le_bytes()[..width]);
    // The open containers: where each starts, whether it is an object and where its items start in `items`.
    let mut open: Vec<(usize, bool, usize)> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    // The width, then room for the root's position, written last.
    let mut index = Vec::new();
    memory.room(&mut index, 1 + width)?;
    index.resize(1 + width, 0);
    index[0] = width as u8;
    let mut root = 0;
    let mut name = NO_NAME;
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let value = i as u32 + 1;
        let item = match byte {
            b'"' => {
                // A name is the string that opens a member: right after the `{` or the `,` of an object.
                let in_object = open.last().is_some_and(|&(_, object, _)| object);
                if in_object && matches!(bytes[i - 1], b'{' | b',') {
                    name = i as u32;
                }
                i = string_end(bytes, i);
                continue;
            }
            b':' => Some(Item {
                name,
                value,
                child: 0,
            }),
            b',' if open.last().is_some_and(|&(_, object, _)| !object) => Some(Item {
                name: NO_NAME,
                value,
                child: 0,
            }),
            b'{' | b'[' => {
                memory.push(&mut open, (i, byte == b'{', items.len()))?;
                (byte == b'[' && bytes.get(i + 1) != Some(&b']')).then_some(Item {
                    name: NO_NAME,
                    value,
                    child: 0,
                })
            }
            b'}' | b']' => {
                // A text that closes what it did not open is not normalized: it gets no index.
                let Some((start, object, first)) = open.pop() else {
                    return Ok(None);
                };
                let end = i + 1;
                if end - start > SPAN {
                    let own = &mut items[first..];
                    if object {
                        own.sort_unstable_by(|a, b| name_bytes(bytes, a).cmp(name_bytes(bytes, b)));
                    }
                    let words = 2 + own.len() * if object { 3 } else { 2 };
                    memory.room(&mut index, words * width)?;
                    let at = index.len() as u32;
                    put(&mut index, end as u32);
                    put(&mut index, own.len() as u32);
                    for item in own.iter() {
                        if object {
                            put(&mut index, item.name);
                        }
                        put(&mut index, item.value);
                        put(&mut index, item.child);
                    }
                    if index.len() > limit {
                        return Err(Stop::Over);
                    }
                    // The item that holds this container is its parent's last, pushed right before it opened.
                    match first.checked_sub(1).and_then(|p| items.get_mut(p)) {
                        Some(parent) if !open.is_empty() => parent.child = at,
                        _ => root = at,
                    }
                }
                items.truncate(first);
                None
            }
            _ => None,
        };
        if let Some(item) = item {
            memory.push(&mut items, item)?;
            // A lower bound of the bytes the index must still write: an open container with more than SMALL_ITEMS items
            // spans more than SPAN bytes and gets an entry, so at most SMALL_ITEMS items of each open container can go
            // unwritten, and every written item costs at least two words (an array element's).
            let pending = items.len().saturating_sub(SMALL_ITEMS * open.len());
            if index.len() + pending * 2 * width > limit {
                return Err(Stop::Over);
            }
        }
        i += 1;
    }
    if root == 0 || !open.is_empty() {
        return Ok(None);
    }
    index[1..1 + width].copy_from_slice(&root.to_le_bytes()[..width]);
    Ok(Some(index))
}

/// The bytes of the name of `item` between its quotes, as the text writes them: the name ends 2 bytes before its value,
/// at its closing quote and the colon.
fn name_bytes<'t>(bytes: &'t [u8], item: &Item) -> &'t [u8] {
    // Empty for a text that is not normalized, whose index is then of no use but harmless.
    let name = (item.name as usize).wrapping_add(1)..(item.value as usize).wrapping_sub(2);
    bytes.get(name).unwrap_or_default()
}

/// The entry of a container of a document in its navigation index: where it is in the index, and where the container
/// starts in the document's text, the `base` its positions are taken from to find them in the container's text.
#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    index: &'a [u8],
    at: usize,
    base: usize,
}

/// The result of a jump that the index could make: the value, or `None` when the container has no such member or
/// element. A jump that the index cannot make, `None` in its place, makes the navigation scan.
type Jump<'a> = Option<Option<JsonValue<'a>>>;

impl<'a> Entry<'a> {
    /// The entry of the document whose text is `text` in its index `index`: its root's, when the index has a known width
    /// and its root's entry ends where the text does; `None` otherwise, so that the document is scanned.
    pub(super) fn root(text: &str, index: &'a [u8]) -> Option<Entry<'a>> {
        let (&width, _) = index.split_first()?;
        if width != 2 && width != 4 {
            return None;
        }
        let at = word(index, 1)?;
        let root = Entry { index, at, base: 0 };
        (at != 0 && root.end()? == text.len()).then_some(root)
    }

    fn width(&self) -> usize {
        usize::from(self.index[0])
    }

    /// The word at the position `at` of the index.
    fn word(&self, at: usize) -> Option<usize> {
        word(self.index, at)
    }

    /// The position after the container's closing bracket in the document.
    fn end(&self) -> Option<usize> {
        self.word(self.at)
    }

    /// The number of the container's items, after checking that they are all inside the index, each of `fields`
    /// words.
    fn count(&self, fields: usize) -> Option<usize> {
        let width = self.width();
        let count = self.word(self.at + width)?;
        let items = (count.checked_mul(fields * width)?).checked_add(self.at + 2 * width)?;
        (items <= self.index.len()).then_some(count)
    }

    /// The word `field` of the item `k` of `fields` words each.
    fn field(&self, k: usize, fields: usize, field: usize) -> Option<usize> {
        let width = self.width();
        self.word(self.at + 2 * width + (k * fields + field) * width)
    }

    /// The position in `text`, the container's text, of the position `position` of the document.
    fn local(&self, position: usize) -> Option<usize> {
        position.checked_sub(self.base)
    }

    /// The value of the property `name` of the object whose text is `text` and whose entry this is (JS2: compared with
    /// the decoded names, which the normalized text writes in one way only, so the name's normalized form is compared
    /// with the text's bytes).
    pub(super) fn member(&self, text: &'a str, name: &str) -> Jump<'a> {
        let key = escaped(name);
        let bytes = text.as_bytes();
        let (mut low, mut high) = (0, self.count(3)?);
        while low < high {
            let mid = low + (high - low) / 2;
            let at = self.local(self.field(mid, 3, 0)?)?;
            let value = self.local(self.field(mid, 3, 1)?)?;
            // The name: its quotes, then the colon before the value.
            if bytes.get(at) != Some(&b'"') || bytes.get(value.checked_sub(2)?..value)? != b"\":" {
                return None;
            }
            match bytes.get(at + 1..value - 2)?.cmp(key.as_bytes()) {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => {
                    return self.value(text, value, self.field(mid, 3, 2)?).map(Some);
                }
            }
        }
        Some(None)
    }

    /// The element at `position` of the array whose text is `text` and whose entry this is.
    pub(super) fn element(&self, text: &'a str, position: usize) -> Jump<'a> {
        if position >= self.count(2)? {
            return Some(None);
        }
        let value = self.local(self.field(position, 2, 0)?)?;
        // An element follows the array's opening bracket or a comma.
        if !matches!(
            text.as_bytes().get(value.checked_sub(1)?),
            Some(b'[' | b',')
        ) {
            return None;
        }
        self.value(text, value, self.field(position, 2, 1)?)
            .map(Some)
    }

    /// The value that starts at `value` in `text`, with its entry at `child` in the index, or scanned when `child` is 0.
    fn value(&self, text: &'a str, value: usize, child: usize) -> Option<JsonValue<'a>> {
        if child == 0 {
            let end = value_end(text.as_bytes(), value);
            return text
                .get(value..end)
                .filter(|v| !v.is_empty())
                .map(JsonValue::new);
        }
        let entry = Entry {
            index: self.index,
            at: child,
            base: self.base + value,
        };
        let end = self.local(entry.end()?)?;
        let fragment = text.get(value..end)?;
        let closes = matches!(fragment.as_bytes(), [b'{', .., b'}'] | [b'[', .., b']']);
        closes.then(|| JsonValue::indexed(fragment, entry))
    }
}

/// The little-endian word of the index's width at `at`, `None` past its end.
fn word(index: &[u8], at: usize) -> Option<usize> {
    let width = usize::from(*index.first()?);
    let bytes = index.get(at..at.checked_add(width)?)?;
    let mut le = [0u8; 4];
    le.get_mut(..width)?.copy_from_slice(bytes);
    Some(u32::from_le_bytes(le) as usize)
}

#[cfg(test)]
#[path = "nav_index_tests.rs"]
mod tests;
