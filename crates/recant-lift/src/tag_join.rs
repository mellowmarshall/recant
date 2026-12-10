//! The join of a tagged return slot written by its arms (#1211): the form
//! of `q16::sqrt`, whose `Result<i32, Q16Error>` slot `%_0` is
//! `writable writeonly sret([8 x i8])` with no `initializes` attribute
//! (#1224: or with `initializes((0, 1))`, the tag byte, when the join has
//! three arms or more, `q16::div`'s, or two arms with an `i64` payload
//! store into the slot, `qmatrix::Fmt::fit`'s (#1329); the walk,
//! `crate::fixed`, takes two-arm narrow slots and refuses a branch that
//! joins at an outer branch's join or a 64-bit payload at a join, so it
//! leaves these to this pass, [`nested`]),
//! each arm writing its payload (`Err(NotPositiveDefinite)` byte 1 = 2,
//! `Err(Overflow)` byte 1 = 0, `Ok` bytes 4 to 7) and branching to the one
//! returning block, which stores the arms' tag:
//!
//! ```text
//! J:  %t = phi i8 [ 1, %P1 ], [ 0, %P2 ], [ 1, %P3 ]
//!     store i8 %t, ptr %_0, align A
//!     ret void
//! ```
//!
//! The reader takes result writes in the returning block only
//! (`crate::parse_ret`). This pass, before the four-word lines
//! (`crate::parse_body`), moves each arm's writes there: every arm's
//! `getelementptr inbounds nuw i8, ptr %_0, IX K` and the one `store iW V`
//! through it go, and `J` gets, after its tag phi, a phi per payload
//! field `(K, W)` of the arms, `%tj.K = phi iW [ V, %Pi ], ...` (`0` from
//! an arm that does not write the field: the inactive payload is 0), then
//! the tag's store and each field's store through its own pointer
//! `%tj.K.at`. The slot is then tagged (`crate::parse_ret::Shape::Slot`):
//! every run stores its byte 0 in `J`.
//!
//! **Which functions.** A first parameter `ptr ... writeonly sret([N x
//! i8]) ... %s` with `1 < N` and no `initializes` (or `initializes((0,
//! 1))` and a tag phi of three entries or more, or two entries with a
//! `store i64` into `%s` or a `getelementptr` of `%s`), one block that returns,
//! that block's first line a `phi i8` whose value its next line stores
//! into `%s`, and a pointer into `%s` defined in another block. Any other
//! function is not taken, and the reader's own refusals stand.
//!
//! **Refused, by name**, once taken: a return block with other lines; a
//! tag that is no constant, or fewer than two tag values ("lacks a
//! distinct branch tag"); a write into the slot outside the arms of the
//! join, at byte 0, or other than one `store` through a `getelementptr`
//! of a constant `K` in the same arm; a field past the slot ("an access of
//! B bytes at offset K of `%s`, past its N bytes"), misaligned, or wider
//! than 64 bits; two fields of one arm that overlap; an arm with no
//! payload, arms of one tag with other fields, or arms of two tags whose
//! fields share a byte ("a tagged return slot arm with no exclusive
//! payload"); and a name `%tj.*`. recant-smt joins apart
//! (`llvm_tag_join`), to the same text.

use crate::parse::{group, parts};
use crate::target::Target;
use std::collections::BTreeMap;

/// Numbered lines.
type Lines = Vec<(usize, String)>;

/// A payload write of an arm: byte offset, width, value text, and store alignment.
type Field = (u32, u32, String, u32);

/// The slot parameter of `head`: name (no `%`), bytes, alignment and
/// whether it is `initializes((0, 1))` (#1224), when it is a `writeonly
/// sret` with no other `initializes`.
fn slot(head: &str) -> Option<(String, u32, String, bool)> {
    let at = head.find('@')?;
    let open = at + head[at..].find('(')?;
    let (ps, _) = group(head, open)?;
    let p = parts(ps).into_iter().next()?;
    let ws: Vec<&str> = p.split_whitespace().collect();
    let bytes = p
        .split_once(" sret([")?
        .1
        .split_once(" x i8])")?
        .0
        .trim()
        .parse::<u32>()
        .ok()?;
    let align = ws
        .iter()
        .position(|w| *w == "align")
        .and_then(|i| ws.get(i + 1))?;
    let name = ws.last()?.strip_prefix('%')?;
    let init = p
        .split_once("initializes(")
        .map(|(_, r)| r.starts_with("(0, 1)) "));
    let taken = ws.first() == Some(&"ptr")
        && ws.contains(&"writeonly")
        && init != Some(false)
        && 1 < bytes
        && !name.starts_with('"');
    taken.then(|| (name.to_string(), bytes, align.to_string(), init.is_some()))
}

/// The entries of the tag phi `t` (`%x = phi i8 [ .. ], ...`), or 0.
fn arm_count(t: &str) -> usize {
    t.split_once(" = phi i8 ")
        .map_or(0, |(_, r)| r.matches('[').count())
}

/// Whether any non-debug line stores an `i64` through `%s` or a
/// `getelementptr` of `%s` (#1329: `qmatrix::Fmt::fit`).
fn has_slot_store64(s: &str, lines: &[(usize, String)]) -> bool {
    let slot = format!("%{s}");
    let mut ptrs = vec![slot.clone()];
    for (_, raw) in lines {
        let t = crate::line::text(raw).unwrap_or_default();
        let t = t.trim();
        if t.is_empty() || t.starts_with("#dbg_") || t == "}" {
            continue;
        }
        if let Some((d, rhs)) = t.split_once(" = ") {
            let ws = toks(rhs);
            if ws.first() == Some(&"getelementptr")
                && ws
                    .iter()
                    .position(|w| *w == "ptr")
                    .and_then(|i| ws.get(i + 1))
                    == Some(&slot.as_str())
            {
                ptrs.push(d.trim().to_string());
            }
        }
    }
    lines.iter().any(|(_, raw)| {
        let t = crate::line::text(raw).unwrap_or_default();
        let t = t.trim();
        if t.is_empty() || t.starts_with("#dbg_") || t == "}" {
            return false;
        }
        let ws = toks(t);
        ws.first() == Some(&"store")
            && ws.get(1) == Some(&"i64")
            && ws.get(3) == Some(&"ptr")
            && ws.get(4).is_some_and(|p| ptrs.iter().any(|q| q == p))
    })
}

/// Whether this pass, not the walk, joins the function of `head` and
/// `lines`: its slot is `initializes((0, 1))` and its one returning
/// block's first line is the tag phi of three entries or more (#1224), or
/// two entries with an `i64` store into the slot (#1329).
pub(crate) fn nested(head: &str, lines: &[(usize, String)]) -> bool {
    let Some((s, _, _, true)) = slot(head) else {
        return false;
    };
    let (mut first, mut joins) = (None, Vec::new());
    for (_, raw) in lines {
        let t = crate::line::text(raw).unwrap_or_default();
        let t = t.trim_end();
        if t.trim().is_empty() || t.trim_start().starts_with("#dbg_") || t == "}" {
            continue;
        }
        if !t.starts_with(' ') && t.ends_with(':') {
            first = None;
        } else if first.is_none() {
            first = Some(t.trim().to_string());
        }
        if t.trim_start().starts_with("ret ") {
            joins.push(first.clone().unwrap_or_default());
        }
    }
    matches!(
        &joins[..],
        [j] if arm_count(j) >= 3 || (arm_count(j) >= 2 && has_slot_store64(&s, lines))
    )
}

/// The tokens of line text `t`, commas apart.
fn toks(t: &str) -> Vec<&str> {
    t.split_whitespace()
        .map(|w| w.trim_end_matches(','))
        .collect()
}

/// The lines of the function after its `define` line `head`, its arms'
/// slot writes joined (module doc); `Ok(None)` when the pass does not
/// take it, `Err` (a line and why) when it refuses it.
pub(crate) fn rewrite(
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Lines>, (usize, String)> {
    let Some((s, bytes, align, init)) = slot(head) else {
        return Ok(None);
    };
    let ptr = format!("%{s}");
    let text = |raw: &str| {
        crate::line::text(raw)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    // the blocks: label, its lines' indices
    let mut blocks: Vec<(String, Vec<usize>)> = Vec::new();
    for (k, (_, raw)) in lines.iter().enumerate() {
        let t = crate::line::text(raw).unwrap_or_default().trim_end();
        if t.trim().is_empty() || t.trim_start().starts_with("#dbg_") || t == "}" {
            continue;
        }
        match t.strip_suffix(':') {
            Some(l) if !t.starts_with(' ') => blocks.push((l.to_string(), Vec::new())),
            _ => match blocks.last_mut() {
                Some(b) => b.1.push(k),
                None => return Ok(None),
            },
        }
    }
    let rets: Vec<usize> = (0..blocks.len())
        .filter(|&b| {
            let last = blocks[b].1.last().map(|&k| text(&lines[k].1));
            last.is_some_and(|t| t.starts_with("ret "))
        })
        .collect();
    let [j] = rets[..] else {
        return Ok(None);
    };
    let (jl, jk) = (&blocks[j].0, &blocks[j].1);
    let (Some(&k_phi), Some(&k_store)) = (jk.first(), jk.get(1)) else {
        return Ok(None);
    };
    let phi = text(&lines[k_phi].1);
    let Some((tag, entries)) = phi
        .split_once(" = phi i8 ")
        .and_then(|(t, r)| Some((t.strip_prefix('%')?, r)))
    else {
        return Ok(None);
    };
    let count = arm_count(&phi);
    if init && count < 3 && !(count >= 2 && has_slot_store64(&s, lines)) {
        return Ok(None);
    }
    let store = text(&lines[k_store].1);
    if !store.starts_with(&format!("store i8 %{tag}, ptr {ptr},")) {
        return Ok(None);
    }
    let gep = format!(
        "getelementptr inbounds nuw i8, ptr {ptr}, {} ",
        target.index()
    );
    let outside = |b: usize| {
        b != j
            && blocks[b].1.iter().any(|&k| {
                let t = text(&lines[k].1);
                t.contains(&format!(" = {gep}"))
            })
    };
    if !(0..blocks.len()).any(outside) {
        return Ok(None);
    }
    let at = |k: usize| lines[k].0;
    let named = |k: usize, why: &str| Err((at(k), why.to_string()));
    let no_tag = "a tagged return slot that lacks a distinct branch tag";
    let no_payload = format!("a tagged return slot `%{s}` arm with no exclusive payload");
    if jk.len() != 3 {
        return named(
            jk[2],
            &format!("a tagged return join `%{jl}` with other lines"),
        );
    }
    // the tag phi's entries: (tag, arm label)
    let mut arms: Vec<(i64, String)> = Vec::new();
    for e in entries.split(']').map(str::trim).filter(|e| !e.is_empty()) {
        let e = e.trim_start_matches(',').trim().trim_start_matches('[');
        let (v, l) = e.split_once(',').ok_or((at(k_phi), no_tag.to_string()))?;
        let v = v
            .trim()
            .parse::<i64>()
            .map_err(|_| (at(k_phi), no_tag.to_string()))?;
        arms.push((v, l.trim().trim_start_matches('%').to_string()));
    }
    let mut tags: Vec<i64> = arms.iter().map(|a| a.0).collect();
    tags.sort_unstable();
    tags.dedup();
    if tags.len() < 2 || tags.iter().any(|v| !(0..256).contains(v)) {
        return named(k_phi, no_tag);
    }
    // each arm's fields, and the lines that go
    let mut gone = vec![false; lines.len()];
    let mut fields: BTreeMap<String, Vec<Field>> = BTreeMap::new();
    let into_j = format!("br label %{jl}");
    for (label, ks) in blocks
        .iter()
        .enumerate()
        .filter(|&(b, _)| b != j)
        .map(|(_, b)| b)
    {
        // an arm of the join: an entry of the tag phi that goes straight to it
        let arm = arms.iter().any(|(_, l)| l == label)
            && ks.last().is_some_and(|&k| text(&lines[k].1) == into_j);
        for &k in ks {
            let t = text(&lines[k].1);
            let ts = toks(&t);
            if !ts.contains(&ptr.as_str()) {
                continue;
            }
            let Some(rest) = t
                .strip_prefix('%')
                .and_then(|t| t.split_once(&format!(" = {gep}")))
            else {
                return named(k, &format!("a write into `%{s}` outside the join's arms"));
            };
            let (p, off) = (format!("%{}", rest.0), rest.1);
            let off = off
                .parse::<u32>()
                .map_err(|_| (at(k), format!("a pointer into `%{s}` at `{off}`")))?;
            let users: Vec<usize> = (0..lines.len())
                .filter(|&u| u != k && !text(&lines[u].1).starts_with("#dbg_"))
                .filter(|&u| toks(&text(&lines[u].1)).contains(&p.as_str()))
                .collect();
            let [u] = users[..] else {
                return named(
                    k,
                    &format!("a pointer `{p}` into `%{s}` used other than once"),
                );
            };
            let store = text(&lines[u].1);
            let st = toks(&store);
            let ok = st.len() >= 5 && st[0] == "store" && st[3] == "ptr" && st[4] == p;
            if !arm || !ok || !ks.contains(&u) || off == 0 {
                return named(u, &format!("a write into `%{s}` outside the join's arms"));
            }
            let w = st[1]
                .strip_prefix('i')
                .and_then(|w| w.parse::<u32>().ok())
                .filter(|w| [8, 16, 32, 64, 128].contains(w))
                .ok_or((at(u), format!("a payload of `%{s}` of type `{}`", st[1])))?;
            let size = w / 8;
            if off.checked_add(size).is_none_or(|end| end > bytes) {
                let why = format!(
                    "an access of {size} bytes at offset {off} of `%{s}`, past its {bytes} bytes"
                );
                return named(u, &why);
            }
            if off % size.min(8) != 0 {
                return named(u, &format!("a misaligned payload at byte {off} of `%{s}`"));
            }
            let store_align = st
                .get(5)
                .filter(|&&k| k == "align")
                .and_then(|_| st.get(6)?.parse::<u32>().ok())
                .unwrap_or(1);
            gone[k] = true;
            gone[u] = true;
            let fs = fields.entry(label.clone()).or_default();
            if fs
                .iter()
                .any(|(o, ww, _, _)| off < o + ww / 8 && *o < off + size)
            {
                return named(u, &no_payload);
            }
            fs.push((off, w, st[2].to_string(), store_align));
        }
    }
    // the tag-to-payload rule
    let layout = |l: &str| {
        let mut f: Vec<(u32, u32)> = fields.get(l).map_or(Vec::new(), |fs| {
            fs.iter().map(|(o, w, _, _)| (*o, *w)).collect()
        });
        f.sort_unstable();
        f
    };
    for (v, l) in &arms {
        let mine = layout(l);
        if mine.is_empty() {
            return named(k_phi, &no_payload);
        }
        for (u, m) in &arms {
            let theirs = layout(m);
            let clash = mine
                .iter()
                .any(|(o, w)| theirs.iter().any(|(p, x)| *o < p + x / 8 && *p < o + w / 8));
            if (u == v && theirs != mine) || (u != v && clash) {
                return named(k_phi, &no_payload);
            }
        }
    }
    let reserved = |t: &str| t.contains("%tj.");
    if let Some(k) = (0..lines.len()).find(|&k| reserved(&lines[k].1)) {
        return named(k, "a name `%tj.*` the join would make");
    }
    // the joined text
    let mut union: Vec<(u32, u32)> = arms.iter().flat_map(|(_, l)| layout(l)).collect();
    union.sort_unstable();
    union.dedup();
    let mut out = Vec::with_capacity(lines.len());
    for (k, (n, raw)) in lines.iter().enumerate() {
        if gone[k] {
            continue;
        }
        out.push((*n, raw.clone()));
        if k == k_phi {
            for (off, w) in &union {
                let es: Vec<String> = arms
                    .iter()
                    .map(|(_, l)| {
                        let v = fields.get(l).and_then(|fs| {
                            fs.iter().find(|(o, _, _, _)| o == off).map(|f| f.2.clone())
                        });
                        format!("[ {}, %{l} ]", v.unwrap_or_else(|| "0".into()))
                    })
                    .collect();
                out.push((*n, format!("  %tj.{off} = phi i{w} {}", es.join(", "))));
            }
        }
        if k == k_store {
            for (off, w) in &union {
                let sa = fields
                    .values()
                    .flatten()
                    .filter(|(o, _, _, _)| o == off)
                    .map(|(_, _, _, a)| *a)
                    .min()
                    .unwrap_or(1);
                let a = (w / 8).min(align.parse().unwrap_or(1)).min(sa);
                out.push((*n, format!("  %tj.{off}.at = {gep}{off}")));
                out.push((
                    *n,
                    format!("  store i{w} %tj.{off}, ptr %tj.{off}.at, align {a}"),
                ));
            }
        }
    }
    Ok(Some(out))
}
