//! Text helpers: identifier-boundary substitution, top-level splitting and
//! Nat arithmetic on type indices.

use std::collections::{BTreeMap, BTreeSet};

pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replace each whole identifier that is a key of `sub` (not preceded by a
/// word character or `.`, not followed by a word character), in one pass,
/// skipping `skip` if given. Returns `None` when nothing changes.
pub fn subst_skip(
    text: &str,
    sub: &BTreeMap<String, String>,
    skip: Option<&str>,
) -> Option<String> {
    if sub.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_word_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && is_word_byte(bytes[i]) {
            i += 1;
        }
        if start > 0 && bytes[start - 1] == b'.' {
            continue;
        }
        let tok = &text[start..i];
        if skip == Some(tok) {
            continue;
        }
        let Some(rep) = sub.get(tok) else {
            continue;
        };
        if rep.as_str() == tok {
            continue;
        }
        let cap = text.len();
        let buf = out.get_or_insert_with(|| String::with_capacity(cap));
        buf.push_str(&text[last..start]);
        buf.push_str(rep);
        last = i;
    }
    out.map(|mut buf| {
        buf.push_str(&text[last..]);
        buf
    })
}

/// Replace each whole identifier that is a key of `sub` (not preceded by a
/// word character or `.`, not followed by a word character), in one pass.
pub fn subst(text: &str, sub: &BTreeMap<String, String>) -> String {
    if let Some(out) = subst_skip(text, sub, None) {
        return out;
    }
    text.to_string()
}

/// Prefix `alias.` to each identifier in `names` that is not local and is not
/// part of a dotted name.
pub fn qualify(
    text: &str,
    names: &BTreeSet<String>,
    local: &BTreeSet<String>,
    alias: &str,
) -> String {
    if names.is_empty() {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_word_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && is_word_byte(bytes[i]) {
            i += 1;
        }
        if !(bytes[start].is_ascii_alphabetic() || bytes[start] == b'_') {
            continue;
        }
        if start > 0 && bytes[start - 1] == b'.' {
            continue;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            continue;
        }
        let tok = &text[start..i];
        if !local.contains(tok) && names.contains(tok) {
            let cap = text.len() + alias.len() + 1;
            let buf = out.get_or_insert_with(|| String::with_capacity(cap));
            buf.push_str(&text[last..start]);
            buf.push_str(alias);
            buf.push('.');
            last = start;
        }
    }
    if let Some(mut buf) = out {
        buf.push_str(&text[last..]);
        return buf;
    }
    text.to_string()
}

/// Split at `sep` outside brackets `({[<`; parts are trimmed, and an empty
/// last part is dropped.
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut prev = ' ';
    for (idx, ch) in s.char_indices() {
        if matches!(ch, '(' | '{' | '[' | '<') {
            depth += 1;
        }
        // the `>` of a function arrow `->` closes nothing
        if matches!(ch, ')' | '}' | ']') || (ch == '>' && prev != '-') {
            depth = depth.saturating_sub(1);
        }
        prev = ch;
        if ch == sep && depth == 0 {
            out.push(s[start..idx].trim().to_string());
            start = idx + ch.len_utf8();
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn nat_lit(e: &str) -> Option<u64> {
    e.strip_suffix('n')
        .filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
        .and_then(|d| d.parse().ok())
}

fn nat_plus(e: &str) -> Option<(u64, &str)> {
    let i = e.find("n+")?;
    let k = &e[..i];
    (!k.is_empty() && k.chars().all(|c| c.is_ascii_digit()))
        .then(|| (k.parse().ok(), &e[i + 2..]))
        .and_then(|(k, r)| k.map(|k| (k, r)))
}

/// The predecessor of a Nat type index: `Kn` → `(K−1)n`, `1n+p` → `p`,
/// `Nat.add(A, B)` → `Nat.add(pred A, B)`.
pub fn pred(e: &str) -> Option<String> {
    let mut e = e.trim();
    while let Some((k, rest)) = nat_plus(e) {
        let rest = rest.trim();
        if rest.is_empty() {
            return None;
        }
        match k {
            0 => e = rest,
            1 => return Some(rest.to_string()),
            _ => {
                let prev = k - 1;
                return Some(format!("{prev}n+{rest}"));
            }
        }
    }
    if let Some(k) = nat_lit(e) {
        return k.checked_sub(1).map(|k| format!("{k}n"));
    }
    if let Some(inner) = e.strip_prefix("Nat.add(").and_then(|x| x.strip_suffix(')')) {
        let parts = split_top(inner, ',');
        if parts.len() == 2
            && let Some(pa) = pred(&parts[0])
        {
            return Some(format!("Nat.add({}, {})", pa, parts[1]));
        }
    }
    None
}

/// `1n+1n+x` → `2n+x`, `1n+1n+0n` → `2n`.
pub fn norm_nat(e: &str) -> Result<String, String> {
    let mut cur = e.trim();
    let mut k = 0u64;
    while let Some((n, rest)) = nat_plus(cur) {
        let Some(next) = k.checked_add(n) else {
            return Err(format!("Nat literal overflow in {e}"));
        };
        k = next;
        cur = rest.trim();
    }
    if let Some(n) = nat_lit(cur) {
        let Some(total) = k.checked_add(n) else {
            return Err(format!("Nat literal overflow in {e}"));
        };
        return Ok(format!("{total}n"));
    }
    if k == 0 {
        Ok(cur.to_string())
    } else {
        Ok(format!("{k}n+{cur}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|&(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|&s| s.to_string()).collect()
    }

    #[test]
    fn subst_respects_boundaries_skip_and_utf8() {
        let sub = map(&[("n", "1n+p"), ("p", "q"), ("same", "same")]);
        assert_eq!(subst("Word(n)", &sub), "Word(1n+p)");
        let got = subst("1n+n + n1 + an + _n + n_1 + Nat.n", &sub);
        assert_eq!(got, "1n+1n+p + n1 + an + _n + n_1 + Nat.n");
        assert_eq!(subst("§n + n±", &sub), "§1n+p + 1n+p±");
        let skipped = subst_skip("n + p", &sub, Some("n"));
        assert_eq!(skipped.as_deref(), Some("n + q"));
        assert_eq!(subst_skip("n + same", &sub, Some("n")), None);
        assert_eq!(subst_skip("same", &sub, None), None);
        assert_eq!(subst_skip("n", &BTreeMap::new(), None), None);
    }

    #[test]
    fn qualify_respects_boundaries_locals_dots_and_utf8() {
        let names = set(&["foo", "_bar", "baz", "Nat"]);
        let local = set(&["baz"]);
        let src = "foo(baz, _bar, foo.bar, Nat.foo, 0foo, §foo)";
        let want = "I.foo(baz, I._bar, foo.bar, Nat.foo, 0foo, §I.foo)";
        assert_eq!(qualify(src, &names, &local, "I"), want);
        assert_eq!(qualify("foo", &BTreeSet::new(), &local, "I"), "foo");
    }

    #[test]
    fn pred_handles_zero_plus_and_valid_indices() {
        assert_eq!(pred("0n"), None);
        assert_eq!(pred("1n").as_deref(), Some("0n"));
        assert_eq!(pred("32n").as_deref(), Some("31n"));
        assert_eq!(pred("1n+p").as_deref(), Some("p"));
        assert_eq!(pred("1n+ p ").as_deref(), Some("p"));
        assert_eq!(pred("2n+p").as_deref(), Some("1n+p"));
        assert_eq!(pred("0n+p"), None);
        assert_eq!(pred("0n+0n+p"), None);
        assert_eq!(pred("0n+1n+p").as_deref(), Some("p"));
        assert_eq!(pred("0n+2n").as_deref(), Some("1n"));
        assert_eq!(pred("1n+"), None);
        let add_one = pred("Nat.add(1n+p, m)");
        assert_eq!(add_one.as_deref(), Some("Nat.add(p, m)"));
        assert_eq!(pred("Nat.add(0n+p, m)"), None);
        let add_zero = pred("Nat.add(0n+1n+p, m)");
        assert_eq!(add_zero.as_deref(), Some("Nat.add(p, m)"));
    }

    #[test]
    fn norm_nat_normalizes_and_rejects_overflow() {
        assert_eq!(norm_nat("1n+1n+x").as_deref(), Ok("2n+x"));
        assert_eq!(norm_nat("1n+1n+0n").as_deref(), Ok("2n"));
        assert_eq!(norm_nat("0n+x").as_deref(), Ok("x"));
        assert!(norm_nat("18446744073709551615n+1n").is_err());
        assert!(norm_nat("18446744073709551615n+1n+p").is_err());
    }

    #[test]
    fn split_top_guards_unmatched_closers_and_arrows() {
        assert_eq!(split_top("a, b, c", ','), ["a", "b", "c"]);
        assert_eq!(split_top("a -> b, c", ','), ["a -> b", "c"]);
        let nested = split_top("Word(Nat.add(a, b)), Bool", ',');
        assert_eq!(nested, ["Word(Nat.add(a, b))", "Bool"]);
        assert_eq!(split_top("a), b", ','), ["a)", "b"]);
        assert_eq!(split_top("a > b, c", ','), ["a > b", "c"]);
        assert_eq!(split_top("a, b,", ','), ["a", "b"]);
    }
}
