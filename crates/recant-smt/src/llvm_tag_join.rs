//! The join of a tagged return slot written by its arms (#1211), in the
//! checker's reading, written apart from `recant_lift::tag_join`: the form
//! of `q16::sqrt`, whose `writeonly sret([8 x i8])` slot has no
//! `initializes` attribute (#1224: or `q16::div`'s `initializes((0, 1))`,
//! the tag byte, with three arms or more, or `qmatrix::Fmt::fit`'s two
//! arms with a 64-bit payload store into the slot (#1329): [`nested`],
//! which the walk, `crate::llvm_fixed`, leaves to this join) and whose arms each write
//! their payload, then
//! branch to the one returning block `J`: `%t = phi i8 [ T1, %P1 ], ...`,
//! `store i8 %t, ptr %s`, `ret void`. Trusted code.
//!
//! **Taken** when the first parameter is `ptr ... writeonly sret([N x
//! i8]) ... %s` (`1 < N`, no `initializes`, or `initializes((0, 1))` and
//! a tag phi of three entries or more, or two entries with a `store i64`
//! into `%s` or a `getelementptr` of `%s`), one block returns, its first
//! line is a `phi i8` that its second line stores into `%s`, and a block
//! other than `J` defines a pointer into `%s`. Else the reading's own
//! refusal of a result written outside the returning block stands.
//!
//! **The rule**, else refused by name: `J` is those three lines; each tag
//! is a constant from 0 to 255, two of them distinct; the slot is written
//! only by arms of `J` (an entry of its tag phi that ends `br label %J`),
//! each write a `getelementptr inbounds nuw i8, ptr %s, IX K` (`K >= 1`)
//! read by exactly one `store iW V` of the same arm (W 8, 16, 32 or 64), at
//! a multiple of its size, inside the slot; an arm's fields do not
//! overlap; each arm has one; arms of one tag have the same fields, arms
//! of two tags no shared byte; no name is `%tj.*`. Then every run stores
//! byte 0 in `J`, and the active tag's fields on the arm it came from.
//!
//! **The text.** The arms' pointers and stores go; after the tag phi, one
//! phi per field `(K, W)` of the arms, in order of `K`: `%tj.K = phi iW [
//! V, %Pi ], ...` in the tag phi's order (`0` from an arm without it);
//! after the tag's store, per field, `%tj.K.at = getelementptr inbounds
//! nuw i8, ptr %s, IX K` and `store iW %tj.K, ptr %tj.K.at, align M` (`M`
//! the lesser of `W / 8` and the slot's alignment). The reading then
//! takes the slot as tagged (`crate::llvm_ret::Shape::Slot`).

use crate::llvm_target::Target;
use std::collections::BTreeSet;

/// Numbered lines.
type Lines = Vec<(usize, String)>;

/// An arm's payload writes: byte offset, width, value.
type Fields = Vec<(u32, u32, String, u32)>;

/// The lines of the function after its `define` line `head`, the arms'
/// slot writes joined; `Ok(None)` when not taken.
pub(crate) fn rewrite(
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Lines>, String> {
    let Some((s, bytes, align, init)) = slot(head) else {
        return Ok(None);
    };
    let body: Vec<(usize, String)> = lines
        .iter()
        .map(|(n, raw)| {
            (
                *n,
                crate::llvm_tail::text(raw).unwrap_or("").trim().to_string(),
            )
        })
        .collect();
    let code =
        |k: usize| !body[k].1.is_empty() && !body[k].1.starts_with("#dbg_") && body[k].1 != "}";
    // each block: its label and its code lines (indices)
    let mut blocks: Vec<(String, Vec<usize>)> = Vec::new();
    for k in (0..body.len()).filter(|&k| code(k)) {
        let raw = crate::llvm_tail::text(&lines[k].1).unwrap_or("");
        if !raw.starts_with(' ') && body[k].1.ends_with(':') {
            blocks.push((body[k].1.trim_end_matches(':').to_string(), Vec::new()));
        } else if let Some(b) = blocks.last_mut() {
            b.1.push(k);
        } else {
            return Ok(None);
        }
    }
    let returning: Vec<usize> = (0..blocks.len())
        .filter(|&b| {
            blocks[b]
                .1
                .last()
                .is_some_and(|&k| body[k].1.starts_with("ret "))
        })
        .collect();
    if returning.len() != 1 {
        return Ok(None);
    }
    let j = returning[0];
    let (jl, jk) = (blocks[j].0.clone(), blocks[j].1.clone());
    if jk.len() < 2 {
        return Ok(None);
    }
    let (kp, ks) = (jk[0], jk[1]);
    let Some((tag, entries)) = body[kp].1.split_once(" = phi i8 ") else {
        return Ok(None);
    };
    let count = entries.matches('[').count();
    if init && count < 3 && !(count >= 2 && slot_store64(&s, lines)) {
        return Ok(None);
    }
    let tag = tag.trim_start_matches('%').to_string();
    if !body[ks]
        .1
        .starts_with(&format!("store i8 %{tag}, ptr %{s},"))
    {
        return Ok(None);
    }
    let gep = format!(
        "getelementptr inbounds nuw i8, ptr %{s}, {} ",
        target.usize_type()
    );
    let def_gep = format!(" = {gep}");
    if !blocks
        .iter()
        .enumerate()
        .any(|(b, (_, ks))| b != j && ks.iter().any(|&k| body[k].1.contains(&def_gep)))
    {
        return Ok(None);
    }
    let line = |k: usize| body[k].0;
    let no_tag = |k: usize| {
        format!(
            "line {}: a tagged return slot that lacks a distinct branch tag",
            line(k)
        )
    };
    let no_payload = |k: usize| {
        format!(
            "line {}: a tagged return slot `%{s}` arm with no exclusive payload",
            line(k)
        )
    };
    let outside = |k: usize| {
        format!(
            "line {}: a write into `%{s}` outside the join's arms",
            line(k)
        )
    };
    if jk.len() != 3 {
        return Err(format!(
            "line {}: a tagged return join `%{jl}` with other lines",
            line(jk[2])
        ));
    }
    // the arms: (tag, label)
    let mut arms: Vec<(u32, String)> = Vec::new();
    for part in entries.split('[').skip(1) {
        let inner = part.split(']').next().unwrap_or("");
        let (v, l) = inner.split_once(',').ok_or_else(|| no_tag(kp))?;
        let v = v
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (0..256).contains(v))
            .ok_or_else(|| no_tag(kp))?;
        arms.push((v as u32, l.trim().trim_start_matches('%').to_string()));
    }
    if arms.iter().map(|a| a.0).collect::<BTreeSet<_>>().len() < 2 {
        return Err(no_tag(kp));
    }
    let word = |t: &str| t.trim_end_matches(',').to_string();
    let mentions = |k: usize, v: &str| body[k].1.split_whitespace().any(|t| word(t) == v);
    let slot_ref = format!("%{s}");
    let mut dropped = BTreeSet::new();
    // each arm's fields: (offset, width, value)
    let mut fields: Vec<(String, Fields)> = Vec::new();
    for (b, (label, ks)) in blocks.iter().enumerate() {
        if b == j {
            continue;
        }
        let is_arm = arms.iter().any(|(_, l)| l == label)
            && ks
                .last()
                .is_some_and(|&k| body[k].1 == format!("br label %{jl}"));
        let mut mine = Vec::new();
        for &k in ks.iter().filter(|&&k| mentions(k, &slot_ref)) {
            let t = &body[k].1;
            let (p, off) = match t.split_once(&def_gep) {
                Some((p, off)) if p.starts_with('%') => (p.to_string(), off.to_string()),
                _ => return Err(outside(k)),
            };
            let off: u32 = off
                .parse()
                .map_err(|_| format!("line {}: a pointer into `%{s}` at `{off}`", line(k)))?;
            let users: Vec<usize> = (0..body.len())
                .filter(|&u| u != k && code(u) && mentions(u, &p))
                .collect();
            if users.len() != 1 {
                return Err(format!(
                    "line {}: a pointer `{p}` into `%{s}` used other than once",
                    line(k)
                ));
            }
            let u = users[0];
            let st: Vec<String> = body[u].1.split_whitespace().map(word).collect();
            let stores = st.len() >= 5 && st[0] == "store" && st[3] == "ptr" && st[4] == p;
            if !(is_arm && stores && ks.contains(&u) && off >= 1) {
                return Err(outside(u));
            }
            let w: u32 = match st[1].as_str() {
                "i8" => 8,
                "i16" => 16,
                "i32" => 32,
                "i64" => 64,
                "i128" => 128,
                t => {
                    return Err(format!(
                        "line {}: a payload of `%{s}` of type `{t}`",
                        line(u)
                    ));
                }
            };
            let n = w / 8;
            if off.checked_add(n).is_none_or(|end| end > bytes) {
                return Err(format!(
                    "line {}: an access of {n} bytes at offset {off} of `%{s}`, past its {bytes} bytes",
                    line(u)
                ));
            }
            if !off.is_multiple_of(n.min(8)) {
                return Err(format!(
                    "line {}: a misaligned payload at byte {off} of `%{s}`",
                    line(u)
                ));
            }
            let sa: u32 = st
                .get(5)
                .filter(|k| *k == "align")
                .and_then(|_| st.get(6)?.parse::<u32>().ok())
                .unwrap_or(1);
            let overlaps = |&(o, x, _, _): &(u32, u32, String, u32)| off < o + x / 8 && o < off + n;
            if mine.iter().any(overlaps) {
                return Err(no_payload(u));
            }
            mine.push((off, w, st[2].clone(), sa));
            dropped.extend([k, u]);
        }
        if !mine.is_empty() {
            fields.push((label.clone(), mine));
        }
    }
    let layout = |l: &str| -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = fields
            .iter()
            .filter(|(f, _)| f == l)
            .flat_map(|(_, fs)| fs.iter().map(|(o, w, _, _)| (*o, *w)))
            .collect();
        v.sort_unstable();
        v
    };
    let share = |a: &[(u32, u32)], b: &[(u32, u32)]| {
        a.iter()
            .any(|(o, w)| b.iter().any(|(p, x)| o < &(p + x / 8) && p < &(o + w / 8)))
    };
    for (t, l) in &arms {
        let mine = layout(l);
        let bad = mine.is_empty()
            || arms.iter().any(|(u, m)| {
                let theirs = layout(m);
                if u == t {
                    theirs != mine
                } else {
                    share(&mine, &theirs)
                }
            });
        if bad {
            return Err(no_payload(kp));
        }
    }
    if let Some((n, _)) = lines.iter().find(|(_, raw)| raw.contains("%tj.")) {
        return Err(format!("line {n}: a name `%tj.*` the join would make"));
    }
    let all: BTreeSet<(u32, u32)> = arms.iter().flat_map(|(_, l)| layout(l)).collect();
    let value = |l: &str, off: u32| {
        fields
            .iter()
            .filter(|(f, _)| f == l)
            .flat_map(|(_, fs)| fs.iter())
            .find(|(o, _, _, _)| *o == off)
            .map_or("0".to_string(), |(_, _, v, _)| v.clone())
    };
    let mut out = Vec::new();
    for (k, (n, raw)) in lines.iter().enumerate() {
        if dropped.contains(&k) {
            continue;
        }
        out.push((*n, raw.clone()));
        if k == kp {
            for (off, w) in &all {
                let es: Vec<String> = arms
                    .iter()
                    .map(|(_, l)| format!("[ {}, %{l} ]", value(l, *off)))
                    .collect();
                out.push((*n, format!("  %tj.{off} = phi i{w} {}", es.join(", "))));
            }
        }
        if k == ks {
            for (off, w) in &all {
                let sa = fields
                    .iter()
                    .flat_map(|(_, fs)| fs.iter())
                    .filter(|(o, _, _, _)| o == off)
                    .map(|(_, _, _, a)| *a)
                    .min()
                    .unwrap_or(1);
                let m = (w / 8).min(align).min(sa);
                out.push((*n, format!("  %tj.{off}.at = {gep}{off}")));
                out.push((
                    *n,
                    format!("  store i{w} %tj.{off}, ptr %tj.{off}.at, align {m}"),
                ));
            }
        }
    }
    Ok(Some(out))
}

/// The slot of `head`: its name, bytes, alignment and whether it is
/// `initializes((0, 1))` (#1224), when its parameter is the function's
/// first, a `writeonly sret([N x i8])` with `1 < N` and no other
/// `initializes`.
fn slot(head: &str) -> Option<(String, u32, u32, bool)> {
    let open = head
        .find('@')
        .and_then(|a| head[a..].find('(').map(|o| a + o))?;
    let params = crate::llvm_ir::parens(head, open).ok()?;
    let p = *crate::llvm_ir::split_top(params).first()?;
    let ws: Vec<&str> = p.split_whitespace().collect();
    let bytes: u32 = p
        .split(" sret([")
        .nth(1)?
        .split(" x i8])")
        .next()?
        .trim()
        .parse()
        .ok()?;
    let align: u32 = ws
        .iter()
        .skip_while(|w| **w != "align")
        .nth(1)?
        .parse()
        .ok()?;
    let name = ws
        .last()?
        .strip_prefix('%')
        .filter(|n| !n.starts_with('"'))?;
    let init = match p.find("initializes(") {
        None => Some(false),
        Some(i) => p[i..].starts_with("initializes((0, 1)) ").then_some(true),
    }?;
    (ws[0] == "ptr" && ws.contains(&"writeonly") && bytes > 1)
        .then(|| (name.to_string(), bytes, align, init))
}

/// Whether any code line stores an `i64` through `%s` or a `getelementptr`
/// of `%s` (#1329: `qmatrix::Fmt::fit`).
fn slot_store64(s: &str, lines: &[(usize, String)]) -> bool {
    let slot = format!("%{s}");
    let mut ptrs = BTreeSet::from([slot.clone()]);
    let texts: Vec<&str> = lines
        .iter()
        .filter_map(|(_, raw)| {
            let t = crate::llvm_tail::text(raw).ok()?.trim();
            (!t.is_empty() && !t.starts_with("#dbg_") && t != "}").then_some(t)
        })
        .collect();
    for &t in &texts {
        if let Some((d, rhs)) = t.split_once(" = ") {
            let ws: Vec<&str> = rhs
                .split_whitespace()
                .map(|w| w.trim_end_matches(','))
                .collect();
            if ws.first() == Some(&"getelementptr")
                && ws.iter().skip_while(|w| **w != "ptr").nth(1) == Some(&slot.as_str())
            {
                ptrs.insert(d.trim().to_string());
            }
        }
    }
    texts.iter().any(|&t| {
        let ws: Vec<&str> = t
            .split_whitespace()
            .map(|w| w.trim_end_matches(','))
            .collect();
        ws.first() == Some(&"store")
            && ws.get(1) == Some(&"i64")
            && ws.get(3) == Some(&"ptr")
            && ws.get(4).is_some_and(|p| ptrs.contains(*p))
    })
}

/// Whether the join, not the walk, takes the function of `head` and
/// `lines` (#1224, #1329): an `initializes((0, 1))` slot, and the one
/// block that returns opens with the tag phi of three entries or more, or
/// two entries with an `i64` store into the slot.
pub(crate) fn nested(head: &str, lines: &[(usize, String)]) -> bool {
    let Some((s, _, _, true)) = slot(head) else {
        return false;
    };
    let mut blocks: Vec<Vec<String>> = Vec::new();
    for (_, raw) in lines {
        let raw = crate::llvm_tail::text(raw).unwrap_or("");
        let t = raw.trim();
        if t.is_empty() || t.starts_with("#dbg_") || t == "}" {
            continue;
        }
        if !raw.starts_with(' ') && t.ends_with(':') {
            blocks.push(Vec::new());
        } else if let Some(b) = blocks.last_mut() {
            b.push(t.to_string());
        }
    }
    let returns: Vec<&Vec<String>> = blocks
        .iter()
        .filter(|b| b.last().is_some_and(|l| l.starts_with("ret ")))
        .collect();
    let [b] = returns[..] else {
        return false;
    };
    b.first()
        .and_then(|l| l.split_once(" = phi i8 "))
        .is_some_and(|(_, es)| {
            let n = es.matches('[').count();
            n >= 3 || (n >= 2 && slot_store64(&s, lines))
        })
}
