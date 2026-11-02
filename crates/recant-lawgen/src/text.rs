//! Text helpers: identifier-boundary substitution, top-level splitting and
//! Nat arithmetic on type indices.

use std::collections::BTreeMap;

pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Replace each whole identifier that is a key of `sub` (not preceded by a
/// word character or `.`, not followed by a word character), in one pass;
/// longer keys win.
pub fn subst(text: &str, sub: &BTreeMap<String, String>) -> String {
    if sub.is_empty() {
        return text.to_string();
    }
    let mut keys: Vec<&String> = sub.keys().collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < chars.len() {
        let prev_ok = i == 0 || !(is_word(chars[i - 1]) || chars[i - 1] == '.');
        if prev_ok {
            for k in &keys {
                let kc: Vec<char> = k.chars().collect();
                if chars[i..].starts_with(&kc) {
                    let next = i + kc.len();
                    if next >= chars.len() || !is_word(chars[next]) {
                        out.push_str(&sub[*k]);
                        i = next;
                        continue 'outer;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Prefix `alias.` to each identifier in `names` that is not local and is not
/// part of a dotted name.
pub fn qualify(
    text: &str,
    names: &std::collections::BTreeSet<String>,
    local: &std::collections::BTreeSet<String>,
    alias: &str,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start_ok = (c.is_ascii_alphabetic() || c == '_')
            && (i == 0 || !(is_word(chars[i - 1]) || chars[i - 1] == '.'));
        if start_ok {
            let mut j = i;
            while j < chars.len() && is_word(chars[j]) {
                j += 1;
            }
            let tok: String = chars[i..j].iter().collect();
            let next_dot = j < chars.len() && chars[j] == '.';
            if !next_dot && !local.contains(&tok) && names.contains(&tok) {
                out.push_str(alias);
                out.push('.');
            }
            out.push_str(&tok);
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Split at `sep` outside brackets `({[<`; parts are trimmed, and an empty
/// last part is dropped.
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut prev = ' ';
    for ch in s.chars() {
        if "({[<".contains(ch) {
            depth += 1;
        }
        // the `>` of a function arrow `->` closes nothing
        if ")}]".contains(ch) || (ch == '>' && prev != '-') {
            depth -= 1;
        }
        prev = ch;
        if ch == sep && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|x| x.trim().to_string()).collect()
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
    let e = e.trim();
    if let Some(k) = nat_lit(e) {
        return k.checked_sub(1).map(|k| format!("{k}n"));
    }
    if let Some((k, rest)) = nat_plus(e) {
        return Some(if k == 1 {
            rest.to_string()
        } else {
            format!("{}n+{}", k - 1, rest)
        });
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
pub fn norm_nat(e: &str) -> String {
    let mut e = e.trim().to_string();
    let mut k = 0u64;
    while let Some((n, rest)) = nat_plus(&e) {
        k += n;
        e = rest.trim().to_string();
    }
    if let Some(n) = nat_lit(&e) {
        return format!("{}n", k + n);
    }
    if k == 0 { e } else { format!("{k}n+{e}") }
}
