//! The lifter's fold of a one-block loop with a constant trip count that
//! holds a store (#540), on the function's lines before the reading.
//! recant-smt's checker folds the same loop by its own code
//! (`llvm_trip_fold`, no code shared); a Tier 1 test checks that both give
//! the same text.
//!
//! **Why.** At `-C opt-level=1` LLVM unrolls `for i in 0..16` on x86-64
//! but keeps the loop on RV32IM (`huffman::count_lengths`). On the host
//! each load of `%lengths` is at a constant offset, so `crate::memory`
//! reads it as an input word, and the stores of `counts` are straight-line
//! read-modify-writes (`crate::rmw`). The fold gives RV32IM's lines that
//! shape before `crate::memory` reads them. The unrolling of
//! `crate::unroll` comes after the memory reading and keeps a mark per
//! iteration, so it cannot give the host's statement.
//!
//! **Which loop**, narrowly (every other function is read as before): on
//! a 32-bit target (RV32IM) only, where LLVM keeps such loops; x86-64's
//! reading is as it was (its LLVM unrolls them, and the stores tests pin
//! the host's refusal of a 4-trip loop with a store). A
//! function of exactly three blocks, an entry block `E` holding only
//! `br label %L`, a block `L` that ends `br i1 %c, label %L, label %X`
//! (either order) and holds a `store`, and the exit block `X` holding only
//! a `ret`; and `L`'s control is a function of constants.
//! The control is the closure of `%c` and of `L`'s phis under "an operand
//! that `L` defines" and "a phi's value from `L`"; it is a function of
//! constants when each phi's value from outside `L` is a constant and no
//! member reads a value from outside `L` (a parameter, say). This is the
//! loop whose count `crate::bound`'s rule 1 states, run on its constants
//! (at most [`crate::bound::MAX_TRIPS`]). `arrays::refused_loop_store`,
//! whose exit compares with a parameter, is read as before.
//!
//! **Refused by name** inside that shape: a control instruction other
//! than `add`/`sub` (`nuw`, `nsw`), `icmp` (`samesign`) and `zext`
//! (`nneg`); a flag the constants violate (the control value would be
//! poison, and the branch on it undefined behaviour); more than
//! `MAX_TRIPS` iterations; a phi of `L` with other edges than one from
//! `E` and one from `L`; a value of `L` returned; a quoted name in `L`; a
//! copy's name that `L` or a parameter already has.
//!
//! **The text.** One block, under `E`'s label: `L`'s lines that are not
//! phis and define no control value, once per iteration `j`, in order,
//! each control value replaced by its constant in iteration `j` and each
//! other value `%v` of `L` named `%v` in copy 0 and `%u<j>.v` after; then
//! `X`'s `ret`. This is the host's shape, which the checker's stepped
//! store proof reads as one block; the branches dropped are
//! unconditional, each into a block whose one predecessor it is. Every run of the function takes the same `n` iterations
//! (the control reads no input), so the folded function has the same
//! loads and stores in the same order and the same result, and nothing
//! past the last iteration. The folded lines are numbered in order from
//! the body's first line, as a text of their own: `crate::memory` names
//! a store `store@<line>`, so no two copies may share a line. The fold's
//! own refusals name rustc's line.

use std::collections::{HashMap, HashSet};

/// A line of the loop block: its number, its text as written, and its
/// instruction text (no comment, no attachments).
#[derive(Clone)]
struct Line {
    n: usize,
    raw: String,
    ins: String,
}

/// The name copy `j` of loop value `v` gets.
pub fn copy_name(v: &str, j: usize) -> String {
    if j == 0 {
        v.to_string()
    } else {
        format!("u{j}.{v}")
    }
}

/// The `%name` operands of `s`: start, end and name.
fn locals(s: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut at = 0;
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        if c == '%' {
            let mut e = k + 1;
            let mut name = String::new();
            while e < chars.len()
                && (chars[e].is_ascii_alphanumeric() || matches!(chars[e], '.' | '_' | '$' | '-'))
            {
                name.push(chars[e]);
                e += 1;
            }
            let end = at + 1 + name.len();
            out.push((at, end, name));
            at = end;
            k = e;
            continue;
        }
        at += c.len_utf8();
        k += 1;
    }
    out
}

/// `v` defined by `ins` (`%v = ...`).
fn defines(ins: &str) -> Option<&str> {
    ins.trim().split_once(" = ")?.0.strip_prefix('%')
}

/// An integer type's width (`iN`).
fn width(t: &str) -> Option<u32> {
    t.strip_prefix('i')?
        .parse()
        .ok()
        .filter(|w| (1..=64).contains(w))
}

/// Operand `o` of width `w` on the values `vals`.
fn value(o: &str, w: u32, vals: &HashMap<String, (u64, u32)>) -> Option<u64> {
    let o = o.trim();
    let mask = if w == 64 { u64::MAX } else { (1u64 << w) - 1 };
    match o {
        "true" => Some(1),
        "false" => Some(0),
        _ => match o.strip_prefix('%') {
            Some(n) => vals.get(n).map(|v| v.0),
            None => o.parse::<i128>().ok().map(|k| (k as u64) & mask),
        },
    }
}

/// `x` (of `w` bits) as a signed number.
fn sx(x: u64, w: u32) -> i128 {
    let top = 1i128 << (w - 1);
    let v = i128::from(x);
    if v >= top { v - 2 * top } else { v }
}

/// The value and width of control instruction `ins`, or the refusal.
fn evaluate(ins: &str, vals: &HashMap<String, (u64, u32)>) -> Result<(u64, u32), String> {
    let (_, rhs) = ins.trim().split_once(" = ").ok_or("not a value")?;
    let mut words: Vec<&str> = rhs.split_whitespace().collect();
    let op = words.remove(0);
    let flag = |f: &str, words: &mut Vec<&str>| {
        let had = words.first() == Some(&f);
        if had {
            words.remove(0);
        }
        had
    };
    let not_constant = || "an operand that is not a constant".to_string();
    let poison = |f: &str| {
        Err(format!(
            "`{f}` that the constants violate (a poison control value)"
        ))
    };
    match op {
        "add" | "sub" => {
            let nuw = flag("nuw", &mut words);
            let nsw = flag("nsw", &mut words);
            let rest = words.join(" ");
            let (t, ops) = rest.split_once(' ').ok_or("operands")?;
            let w = width(t).ok_or("a type")?;
            let (a, b) = ops.split_once(',').ok_or("two operands")?;
            let a = value(a, w, vals).ok_or_else(not_constant)?;
            let b = value(b, w, vals).ok_or_else(not_constant)?;
            let m = if w == 64 {
                u128::from(u64::MAX)
            } else {
                (1u128 << w) - 1
            };
            let (wide, signed) = if op == "add" {
                (u128::from(a) + u128::from(b), sx(a, w) + sx(b, w))
            } else {
                (
                    u128::from(a).wrapping_sub(u128::from(b)),
                    sx(a, w) - sx(b, w),
                )
            };
            let r = (wide & m) as u64;
            let unsigned_ok = if op == "add" { wide <= m } else { a >= b };
            if nuw && !unsigned_ok {
                return poison("nuw");
            }
            if nsw && sx(r, w) != signed {
                return poison("nsw");
            }
            Ok((r, w))
        }
        "icmp" => {
            let same = flag("samesign", &mut words);
            let pred = words.first().copied().ok_or("a predicate")?;
            let t = words.get(1).copied().ok_or("a type")?;
            let w = width(t).ok_or("a type")?;
            let ops = words[2..].join(" ");
            let (a, b) = ops.split_once(',').ok_or("two operands")?;
            let a = value(a, w, vals).ok_or_else(not_constant)?;
            let b = value(b, w, vals).ok_or_else(not_constant)?;
            if same && (a >> (w - 1)) != (b >> (w - 1)) {
                return poison("samesign");
            }
            let c = match pred {
                "eq" => a == b,
                "ne" => a != b,
                "ult" => a < b,
                "ule" => a <= b,
                "ugt" => a > b,
                "uge" => a >= b,
                "slt" => sx(a, w) < sx(b, w),
                "sle" => sx(a, w) <= sx(b, w),
                "sgt" => sx(a, w) > sx(b, w),
                "sge" => sx(a, w) >= sx(b, w),
                _ => return Err(format!("`icmp {pred}` in the control")),
            };
            Ok((u64::from(c), 1))
        }
        "zext" => {
            let nneg = flag("nneg", &mut words);
            let [t, a, "to", u] = words.as_slice() else {
                return Err("a `zext` of another shape".into());
            };
            let (from, to) = (width(t).ok_or("a type")?, width(u).ok_or("a type")?);
            let a = value(a, from, vals).ok_or_else(not_constant)?;
            if nneg && a >> (from - 1) == 1 {
                return poison("nneg");
            }
            Ok((a, to))
        }
        _ => Err(
            "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)"
                .into(),
        ),
    }
}

/// LLVM's text of constant `v` of width `w`.
fn literal(v: u64, w: u32) -> String {
    if w == 1 {
        return if v == 1 { "true" } else { "false" }.into();
    }
    sx(v, w).to_string()
}

/// A phi: its name, width and edges (value, label).
type Phi = (String, u32, Vec<(String, String)>);

/// A phi of the loop: its name, width and two edges (value, label).
fn phi(ins: &str) -> Option<Phi> {
    let (v, rhs) = ins.trim().split_once(" = ")?;
    let rest = rhs.strip_prefix("phi ")?;
    let (t, edges) = rest.split_once(' ')?;
    let mut out = Vec::new();
    for e in edges.split("],") {
        let e = e
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim();
        let (val, lbl) = e.split_once(',')?;
        out.push((
            val.trim().to_string(),
            lbl.trim().strip_prefix('%')?.to_string(),
        ));
    }
    Some((v.strip_prefix('%')?.to_string(), width(t)?, out))
}

/// `lines` (numbered, after the `define` line `head`, to the `}`) with the
/// loop of the module documentation folded; `Ok(None)` when the function
/// is not of its shape; the line and the reason when the fold refuses it.
pub fn fold(head: &str, lines: &[(usize, String)]) -> Folding {
    // the blocks: label and lines
    let mut blocks: Vec<(String, Vec<Line>)> = Vec::new();
    for (n, raw) in lines {
        let Ok(text) = crate::line::text(raw) else {
            return Ok(None);
        };
        let ins = text.trim().to_string();
        if ins.is_empty() || ins == "}" {
            continue;
        }
        if !text.starts_with(' ') {
            let Some(l) = ins.strip_suffix(':') else {
                return Ok(None);
            };
            blocks.push((l.to_string(), Vec::new()));
            continue;
        }
        match blocks.last_mut() {
            Some(b) => b.1.push(Line {
                n: *n,
                raw: raw.clone(),
                ins,
            }),
            None => return Ok(None),
        }
    }
    // three blocks: the entry, which only branches into the loop; the
    // loop; the exit, which only returns
    let [entry, b1, b2] = blocks.as_slice() else {
        return Ok(None);
    };
    let self_loop = |(label, body): &(String, Vec<Line>)| -> Option<(String, bool, String)> {
        let br = body.last()?.ins.strip_prefix("br i1 %")?;
        let parts: Vec<&str> = br.split(", label %").map(str::trim).collect();
        let [c, t, e] = parts.as_slice() else {
            return None;
        };
        match (t == label, e == label) {
            (true, false) => Some((c.to_string(), true, e.to_string())),
            (false, true) => Some((c.to_string(), false, t.to_string())),
            _ => None,
        }
    };
    let ((label, body), exit_block, (c, back, exit)) = match (self_loop(b1), self_loop(b2)) {
        (Some(l), None) => (b1, b2, l),
        (None, Some(l)) => (b2, b1, l),
        _ => return Ok(None),
    };
    let only = |b: &[Line]| match b {
        [l] => Some(l.ins.clone()),
        _ => None,
    };
    let enters = only(&entry.1) == Some(format!("br label %{label}"));
    let ret = only(&exit_block.1).filter(|r| r.starts_with("ret ") || r == "ret void");
    let has_store = body.iter().any(|l| {
        let rhs = l.ins.split_once(" = ").map_or(l.ins.as_str(), |x| x.1);
        rhs.starts_with("store ")
    });
    if !enters || ret.is_none() || exit_block.0 != exit {
        return Ok(None);
    }
    if !has_store {
        return Ok(None);
    }
    // the control: from `%c` and the phis, inside the loop only
    let defs: HashMap<&str, &Line> = body
        .iter()
        .filter_map(|l| Some((defines(&l.ins)?, l)))
        .collect();
    let mut ctl: HashSet<String> = HashSet::new();
    let mut todo: Vec<String> = body
        .iter()
        .filter_map(|l| phi(&l.ins).map(|p| p.0))
        .collect();
    todo.push(c.clone());
    while let Some(v) = todo.pop() {
        if !ctl.insert(v.clone()) {
            continue;
        }
        let Some(l) = defs.get(v.as_str()) else {
            return Ok(None);
        };
        if let Some((_, _, edges)) = phi(&l.ins) {
            for (val, from) in edges {
                match (val.strip_prefix('%'), from == *label) {
                    (Some(n), true) => todo.push(n.to_string()),
                    (None, _) if val != "poison" && val != "undef" => {}
                    _ => return Ok(None),
                }
            }
        } else {
            let rhs = l.ins.split_once(" = ").map_or("", |x| x.1);
            if rhs.contains("poison") || rhs.contains("undef") {
                return Ok(None);
            }
            todo.extend(locals(rhs).into_iter().map(|x| x.2));
        }
    }
    let term = body.last().map(|l| l.n).unwrap_or_default();
    // the phis: one edge from the entry block (a constant), one from the loop
    let mut vals: HashMap<String, (u64, u32)> = HashMap::new();
    let mut steps: Vec<(String, String)> = Vec::new();
    for l in body {
        let Some((v, w, edges)) = phi(&l.ins) else {
            continue;
        };
        let from_entry: Vec<_> = edges.iter().filter(|x| x.1 == entry.0).collect();
        let from_loop: Vec<_> = edges.iter().filter(|x| x.1 == *label).collect();
        let ([o], [i], 2) = (from_entry.as_slice(), from_loop.as_slice(), edges.len()) else {
            return Err((
                l.n,
                "a `phi` of the loop with other than one edge from the entry block and one from the loop".into(),
            ));
        };
        let k0 = value(&o.0, w, &HashMap::new()).ok_or((
            l.n,
            "a `phi` value from outside that is not a constant".to_string(),
        ))?;
        vals.insert(v.clone(), (k0, w));
        steps.push((v, i.0.clone()));
    }
    // the control's instructions, each one the fold evaluates
    let control: Vec<&Line> = body[..body.len() - 1]
        .iter()
        .filter(|l| phi(&l.ins).is_none() && defines(&l.ins).is_some_and(|v| ctl.contains(v)))
        .collect();
    // run the loop on its constants
    let mut iterations: Vec<HashMap<String, (u64, u32)>> = Vec::new();
    loop {
        for l in &control {
            let v = defines(&l.ins).unwrap_or_default().to_string();
            let r = evaluate(&l.ins, &vals).map_err(|e| (l.n, e))?;
            vals.insert(v, r);
        }
        let taken = vals
            .get(&c)
            .map(|x| x.0 == 1)
            .ok_or((term, "the exit condition".to_string()))?;
        iterations.push(vals.clone());
        if taken != back {
            break;
        }
        if iterations.len() >= crate::bound::MAX_TRIPS {
            return Err((
                term,
                format!("a constant trip count above {}", crate::bound::MAX_TRIPS),
            ));
        }
        let mut next = HashMap::new();
        for (p, s) in &steps {
            let w = vals[p].1;
            let v = value(s, w, &vals)
                .ok_or((term, "a back-edge value that is not a constant".to_string()))?;
            next.insert(p.clone(), (v, w));
        }
        vals = next;
    }
    // the loop's own values: not returned, copy names fresh
    let own: HashSet<String> = body
        .iter()
        .filter_map(|l| defines(&l.ins).map(str::to_string))
        .collect();
    let ret_line = &exit_block.1[0];
    if let Some((_, _, v)) = locals(&ret_line.ins)
        .into_iter()
        .find(|x| own.contains(&x.2))
    {
        return Err((
            ret_line.n,
            format!("a value of the loop read after it: `%{v}`"),
        ));
    }
    if let Some(l) = body.iter().find(|l| l.ins.contains("%\"")) {
        return Err((l.n, "a quoted name in the loop".into()));
    }
    let params: HashSet<String> = locals(head).into_iter().map(|x| x.2).collect();
    for v in own.iter().filter(|v| !ctl.contains(*v)) {
        let taken = (1..iterations.len())
            .map(|j| copy_name(v, j))
            .find(|u| own.contains(u) || params.contains(u));
        if let Some(u) = taken {
            return Err((term, format!("the copy's name `%{u}` is taken")));
        }
    }
    // the folded text: one block under the entry's label, the host's shape
    // (the checker's stepped store proof reads one block); the branches
    // dropped are unconditional, each into a block of that one predecessor
    let copied: Vec<&Line> = body[..body.len() - 1]
        .iter()
        .filter(|l| phi(&l.ins).is_none() && !defines(&l.ins).is_some_and(|v| ctl.contains(v)))
        .collect();
    let copy = |j: usize, it: &HashMap<String, (u64, u32)>, l: &Line| -> String {
        let src = l.raw.split(';').next().unwrap_or(&l.raw).trim_end();
        let mut text = String::new();
        let mut last = 0;
        for (s, e, v) in locals(src) {
            text.push_str(&src[last..s]);
            if let Some((k, w)) = it.get(&v).filter(|_| ctl.contains(&v)) {
                text.push_str(&literal(*k, *w));
            } else if own.contains(&v) {
                text.push('%');
                text.push_str(&copy_name(&v, j));
            } else {
                text.push_str(&src[s..e]);
            }
            last = e;
        }
        text.push_str(&src[last..]);
        text
    };
    let mut out = vec![format!("{}:", entry.0)];
    for (j, it) in iterations.iter().enumerate() {
        out.extend(copied.iter().map(|l| copy(j, it, l)));
    }
    out.push(ret_line.raw.clone());
    out.push("}".to_string());
    // the folded text's own line numbers: `crate::memory` names a store
    // by its line, so each copy's store gets one of its own
    let base = lines.first().map(|l| l.0).unwrap_or(1);
    Ok(Some((base..).zip(out).collect()))
}

/// A fold's answer: the folded lines, `None` (not the fold's shape), or
/// the line and the reason of a refusal.
pub type Folding = Result<Option<Vec<(usize, String)>>, (usize, String)>;

/// [`fold`] of `local`'s lines, after the `define` line `head`, on a
/// 32-bit target only (the module documentation).
pub(crate) fn of(
    local: &crate::local::Rewritten,
    head: &str,
    target: crate::target::Target,
) -> Folding {
    match (&local.refused, target.index_bits()) {
        (None, 32) => fold(head, &local.lines),
        _ => Ok(None),
    }
}

/// The folded function's text lines, the `define` line `head` first, if
/// `folding` folded it.
pub(crate) fn text<'a>(head: &'a str, folding: &'a Folding) -> Option<Vec<&'a str>> {
    let Ok(Some(f)) = folding else {
        return None;
    };
    Some(
        std::iter::once(head)
            .chain(f.iter().map(|(_, l)| l.as_str()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    /// Constants as LLVM writes them, and the names of the copies.
    #[test]
    fn literals_and_copy_names() {
        assert_eq!(super::literal(1, 1), "true");
        assert_eq!(super::literal(0, 1), "false");
        assert_eq!(super::literal(15, 32), "15");
        assert_eq!(super::literal(u64::from(u32::MAX), 32), "-1");
        assert_eq!(super::copy_name("_11", 0), "_11");
        assert_eq!(super::copy_name("_11", 3), "u3._11");
    }
}
