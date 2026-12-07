//! A word of a parameter's array loaded again (#722), written apart from
//! the lifter's (`recant_lift::memory_layout`). Trusted code, with
//! [`crate::llvm_mem`]. After the trip fold (`crate::llvm_trip_fold`)
//! merges `sha256::compress` into one block, `%h`'s eight words are loaded
//! before the rounds and again after them, to add the rounds' state, and
//! stored only then. A `noalias` array changes only by the function's own
//! stores, and none of that word has come yet (`crate::llvm_mem` refuses a
//! load after its store first), so the second load reads the caller's word
//! as the first did: the same parameter. The line goes, and every later
//! line reads the first load's name in place of the second's. Outside a
//! folded function a second load is refused, as before; one of another
//! width is refused as before too.

use crate::llvm_mem::Reader;
use std::collections::BTreeMap;

impl Reader<'_> {
    /// The load `name` of the word `at` of width `w`: `true` when the
    /// function was folded and that word was loaded before at that width,
    /// so later lines read the first load's name for `name`.
    pub(crate) fn reload(&mut self, name: &str, at: (usize, u32), w: u32) -> bool {
        let first = self
            .loads
            .iter()
            .find(|(word, lw, _)| *word == at && *lw == w);
        let allow = self.folded
            || (self.copied && name.starts_with("memcpy.") && self.readonly_arrays.contains(&at.0));
        let Some(first) = first.filter(|_| allow).map(|l| l.2.clone()) else {
            return false;
        };
        let bare = first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._$-".contains(&b));
        let text = match bare {
            true => format!("%{first}"),
            false => format!("%\"{first}\""),
        };
        self.reloads.insert(name.to_string(), text);
        true
    }

    /// Line `text` as the reading reads it: each reloaded word's name read
    /// as its first load's.
    pub(crate) fn reread(&self, text: String) -> String {
        match self.reloads.is_empty() {
            true => text,
            false => renamed(&text, &self.reloads),
        }
    }
}

/// `line` with each `%` name that `map` holds (written `%x` or `%"x"`)
/// replaced by its text: a reloaded word (above) or a local array's
/// loaded word (`crate::llvm_alloca_word`).
pub(crate) fn renamed(line: &str, map: &BTreeMap<String, String>) -> String {
    if map.is_empty() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(['%', '@']) {
        out.push_str(&rest[..at]);
        let sigil = rest.as_bytes()[at];
        let after = &rest[at + 1..];
        let (name, len) = match after.strip_prefix('"') {
            Some(q) => match q.find('"') {
                Some(e) => (&q[..e], e + 2),
                None => (q, q.len() + 1),
            },
            None => {
                let e = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || "$._-".contains(c)))
                    .unwrap_or(after.len());
                (&after[..e], e)
            }
        };
        match map.get(name).filter(|_| sigil == b'%') {
            Some(to) => out.push_str(to),
            None => out.push_str(&rest[at..at + 1 + len]),
        }
        rest = &rest[at + 1 + len..];
    }
    out.push_str(rest);
    out
}
