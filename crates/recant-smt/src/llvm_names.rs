//! The names a function defines in LLVM's local namespace, for the
//! checker's reading (#503, its review and re-check): its parameters, its
//! block labels and its values share one namespace, and a quoted name
//! `%"..."` may spell a byte as `\XX` (two hex digits) or `\\`, so that
//! `%"a\2Eb"` and `%a.b` are one name (LLVM Language Reference,
//! Identifiers). Trusted code, with [`crate::llvm_ir`]; written apart from
//! the lifter's `recant_lift::local`.
//!
//! - [`twice`] refuses a function that defines one name twice, its
//!   escapes decoded, as LLVM's verifier does; type names (`%T` in
//!   `byval(%T)`) are not local names and are left out.
//! - [`function_names`] is the set a name `crate::llvm_alloca` writes
//!   (`memcpy.<line>.<k>`) must avoid: every `%` name of the function and
//!   its labels, by `crate::llvm_tail::names` (LLVM's rule for quotes). It
//!   refuses a quoted string that is no name and a name written with an
//!   escape (#503's re-checks), so in a function the reading rewrites
//!   every name is plain text and no string hides one from a scan.
//!
//! Names are read by LLVM's rule for quotes everywhere here (a `"` opens a
//! name only after `%` or `@`): [`twice`] reads any function, so it skips a
//! string that is no name rather than refusing it.

use crate::llvm_tail::{assigned, names, names_skipping_strings};
use std::collections::HashSet;

/// The line as `crate::llvm_ir` reads it (`crate::llvm_tail`; a line it
/// refuses reads as nothing here, and the reading refuses it).
fn clean(raw: &str) -> &str {
    crate::llvm_tail::text(raw).unwrap_or_default().trim()
}

/// The name LLVM means by `name`: each `\XX` (hex) the byte, `\\` a `\`.
pub(crate) fn key(name: &str) -> String {
    let b = name.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (b[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'\\', Some(byte)) => (out.push(byte), i += 3),
            (b'\\', None) if b.get(i + 1) == Some(&b'\\') => (out.push(b'\\'), i += 2),
            (c, _) => (out.push(c), i += 1),
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The parameter names of the `define` line `def`: the last token of each
/// parameter in the parentheses after `@name` (no type name).
fn params(def: &str) -> Vec<String> {
    let open = def
        .find('@')
        .and_then(|at| def[at..].find('(').map(|o| at + o));
    let inner = open.and_then(|o| crate::llvm_ir::parens(def, o).ok());
    crate::llvm_ir::split_top(inner.unwrap_or_default())
        .into_iter()
        .filter_map(|p| match names_skipping_strings(p).pop()? {
            ('%', n) => Some(n),
            _ => None,
        })
        .collect()
}

/// The names of `def`'s parameters, of `body`'s block labels and of its
/// values, as written.
pub(crate) fn defined(def: &str, body: &[&str]) -> Vec<String> {
    let labels = body
        .iter()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .filter_map(|l| clean(l).strip_suffix(':'))
        .map(|l| l.trim_matches('"').to_string());
    let values = body
        .iter()
        .filter_map(|l| assigned(clean(l)).map(|(n, _)| n));
    params(def)
        .into_iter()
        .chain(labels)
        .chain(values)
        .collect()
}

/// A name that the function `def`, `body` defines twice (parameters,
/// labels and values together, escapes decoded), if any. LLVM's verifier
/// refuses such IR, and so does this reading.
pub(crate) fn twice(def: &str, body: &[&str]) -> Option<String> {
    let mut seen = HashSet::new();
    defined(def, body)
        .into_iter()
        .map(|n| key(&n))
        .find(|k| !seen.insert(k.clone()))
}

/// The `%` names of every line of the function (`def` its `define` line)
/// and its labels, by LLVM's rule for quotes: `Err` with the reason when a
/// line holds a quoted string that is no name or a name written with an
/// escape. A line whose tail the reading refuses reads as no text (the
/// reading refuses it).
pub(crate) fn function_names(def: &str, body: &[&str]) -> Result<HashSet<String>, String> {
    let mut found = HashSet::new();
    let lines = std::iter::once(def).chain(body.iter().copied());
    for raw in lines {
        for (sigil, n) in names(clean(raw))? {
            if n.contains('\\') {
                let x = format!("{sigil}\"{n}\"");
                return Err(format!(
                    "a name with an escape (`{x}`) beside a local array or a copy"
                ));
            }
            if sigil == '%' {
                found.insert(n);
            }
        }
        if !raw.starts_with(char::is_whitespace)
            && let Some(l) = clean(raw).strip_suffix(':')
        {
            found.insert(l.to_string());
        }
    }
    Ok(found)
}
