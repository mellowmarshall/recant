//! The lifter's fold of one-block loops with a constant trip count (#540,
//! #722), on the function's lines before the reading. recant-smt's
//! checker folds the same loops by its own code (`llvm_trip_fold`, no
//! code shared); a Tier 1 test checks that both give the same text.
//!
//! **Why.** At `-C opt-level=1` LLVM unrolls `for i in 0..16` on x86-64
//! but keeps the loop on RV32IM (`huffman::count_lengths`). On the host
//! each load of `%lengths` is at a constant offset, so `crate::memory`
//! reads it as an input word, and the stores of `counts` are straight-line
//! read-modify-writes (`crate::rmw`). The fold gives RV32IM's lines that
//! shape before `crate::memory` reads them. The unrolling of
//! `crate::unroll` comes after the memory reading and keeps a mark per
//! iteration, so it cannot give the host's statement. `sha256::compress`
//! (#722) keeps two loops over its local array `%w` (48 and 64 trips):
//! folded, each access of `%w` is at a constant offset, which the local
//! arrays' pass (`crate::local`, after the fold) forwards.
//!
//! **Which loops**, narrowly (every other function is read as before): on
//! a 32-bit target (RV32IM) only, where LLVM keeps such loops; x86-64's
//! reading is as it was (its LLVM unrolls them, and the stores tests pin
//! the host's refusal of a 4-trip loop with a store). A block `L` that
//! ends `br i1 %c, label %L, label %X` (either order), whose one other
//! predecessor `E` ends `br label %L` and whose exit `X` has `L` as its
//! one predecessor and no phi; and either the function is exactly `E`
//! holding only that `br`, `L` holding a `store`, and `X` holding only a
//! `ret` (#540), or `L` names a local array (an `alloca` of the function,
//! #722). `L`'s control is a function of constants: the closure of `%c`
//! under "an operand that `L` defines" and "a phi's value from `L`", each
//! phi's value from `E` a constant, no member reading a value from outside
//! `L` (a parameter, say); and each phi whose own closure is of that kind
//! is control too (an index that trails the counter; any unsupported op or
//! post-loop read on it is safely refused as control). This is the loop whose count `crate::bound`'s rule
//! 1 states, run on its constants (at most [`crate::bound::MAX_TRIPS`]).
//! `arrays::refused_loop_store`, whose exit compares with a parameter, is
//! read as before. Every other phi of `L` is data: its value from `E` any
//! operand, its value from `L` carried into the next iteration. The loops
//! are folded one at a time, in block order, until none is left.
//!
//! **Refused by name** inside that shape: a control instruction other
//! than `add`/`sub` (`nuw`, `nsw`), `icmp` (`samesign`) and `zext`
//! (`nneg`); a flag the constants violate (the control value would be
//! poison, and the branch on it undefined behaviour); more than
//! `MAX_TRIPS` iterations; a phi of `L` with other edges than one from
//! `E` and one from `L`; a control value read after the loop; a quoted
//! name in `L`; a copy's name that the function already has.
//!
//! **The text** (`crate::trip_fold_text`). `E`'s lines but its `br`, then
//! `L`'s lines that are not phis and define no control value, once per
//! iteration `j`, in order, each control value replaced by its constant in
//! iteration `j`, each other value `%v` of `L` named `%v` in copy 0 and
//! `%u<j>.v` after, and each data phi by its value from `E` in copy 0 and
//! by copy `j - 1`'s value from `L` after; then `X`'s lines, under `E`'s
//! label. A later read of a value of `L` reads its last copy, and a phi
//! that named `X` as a predecessor names `E`. This is the host's shape,
//! which the checker's stepped store proof reads as one block; the
//! branches dropped are unconditional, each into a block whose one
//! predecessor it is. Every run of the function takes the same `n`
//! iterations (the control reads no input), so the folded function has
//! the same loads and stores in the same order and the same result, and
//! nothing past the last iteration. The folded lines are numbered in order
//! from the body's first line, as a text of their own: `crate::memory`
//! names a store `store@<line>`, so no two copies may share a line. The
//! fold's own refusals name rustc's line.

use crate::trip_fold_eval::{evaluate, value, width};
use crate::trip_fold_text::{Block, Line, Plan};
use std::collections::{HashMap, HashSet};

/// The name copy `j` of loop value `v` gets.
pub fn copy_name(v: &str, j: usize) -> String {
    if j == 0 {
        v.to_string()
    } else {
        format!("u{j}.{v}")
    }
}

/// The `%name` operands of `s`: start, end and name.
pub(crate) fn locals(s: &str) -> Vec<(usize, usize, String)> {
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
pub(crate) fn defines(ins: &str) -> Option<&str> {
    ins.trim().split_once(" = ")?.0.strip_prefix('%')
}

/// A phi: its name, width and edges (value, label).
pub(crate) type Phi = (String, u32, Vec<(String, String)>);

/// A phi of the loop: its name, width and edges (value, label).
pub(crate) fn phi(ins: &str) -> Option<Phi> {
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

/// The blocks of `lines` (after the `define` line, to the `}`), or `None`
/// when a line is not read or an instruction comes before any label.
fn blocks(lines: &[(usize, String)]) -> Option<Vec<Block>> {
    let mut out: Vec<Block> = Vec::new();
    for (n, raw) in lines {
        let text = crate::line::text(raw).ok()?;
        let ins = text.trim().to_string();
        if ins.is_empty() || ins == "}" {
            continue;
        }
        if !text.starts_with(' ') {
            out.push((ins.strip_suffix(':')?.to_string(), Vec::new()));
            continue;
        }
        let line = Line {
            n: *n,
            raw: raw.clone(),
            ins,
        };
        out.last_mut()?.1.push(line);
    }
    Some(out)
}

/// `lines` (numbered, after the `define` line `head`, to the `}`) with the
/// loops of the module documentation folded; `Ok(None)` when no loop is of
/// its shape; the line and the reason when the fold refuses one.
pub fn fold(head: &str, lines: &[(usize, String)]) -> Folding {
    let Some(mut bs) = blocks(lines) else {
        return Ok(None);
    };
    let mut any = false;
    'next: loop {
        for li in 0..bs.len() {
            let plan = match analyze(head, &bs, li)? {
                Some(p) => Some(p),
                None => crate::trip_fold_region::analyze(head, &bs, li)?,
            };
            if let Some(plan) = plan {
                bs = crate::trip_fold_text::merge(bs, &plan)?;
                any = true;
                continue 'next;
            }
        }
        break;
    }
    let base = lines.first().map(|l| l.0).unwrap_or(1);
    Ok(any.then(|| crate::trip_fold_text::render(&bs, base)))
}

/// Block `li` of `bs` as a loop of the module documentation: its plan,
/// `None` when it is not one, or the line and the reason of a refusal.
fn analyze(head: &str, bs: &[Block], li: usize) -> Result<Option<Plan>, (usize, String)> {
    let (label, body) = &bs[li];
    let Some(br) = body.last().and_then(|l| l.ins.strip_prefix("br i1 %")) else {
        return Ok(None);
    };
    let parts: Vec<&str> = br.split(", label %").map(str::trim).collect();
    let (c, back, exit) = match parts.as_slice() {
        [c, t, e] if t == label && e != label => (c.to_string(), true, e.to_string()),
        [c, t, e] if e == label && t != label => (c.to_string(), false, t.to_string()),
        _ => return Ok(None),
    };
    // the one other predecessor `E`, ending `br label %L`; the exit `X`,
    // whose one predecessor is `L`, with no phi
    let enters = |b: &Block, to: &str| {
        let last = b.1.last().map_or("", |l| l.ins.as_str());
        last.starts_with("br ") && locals(last).iter().any(|x| x.2 == to)
    };
    let preds: Vec<usize> = (0..bs.len())
        .filter(|&k| k != li && enters(&bs[k], label))
        .collect();
    let [ei] = preds.as_slice() else {
        return Ok(None);
    };
    let ei = *ei;
    let Some(xi) = bs.iter().position(|b| b.0 == exit) else {
        return Ok(None);
    };
    let jumps = format!("br label %{label}");
    let into_x = (0..bs.len()).filter(|&k| enters(&bs[k], &exit)).count();
    let x_phi = bs[xi].1.iter().any(|l| phi(&l.ins).is_some());
    let entry_br = bs[ei].1.last().is_some_and(|l| l.ins == jumps);
    if !entry_br || xi == ei || into_x != 1 || x_phi {
        return Ok(None);
    }
    // the loops of #540 and #722
    let allocas: HashSet<&str> = bs
        .iter()
        .flat_map(|b| &b.1)
        .filter(|l| {
            l.ins
                .split_once(" = ")
                .is_some_and(|x| x.1.starts_with("alloca "))
        })
        .filter_map(|l| defines(&l.ins))
        .collect();
    let names_local = body.iter().any(|l| {
        locals(&l.ins)
            .iter()
            .any(|x| allocas.contains(x.2.as_str()))
    });
    let has_store = body.iter().any(|l| l.ins.starts_with("store "));
    let ret_only = matches!(bs[xi].1.as_slice(), [r] if r.ins.starts_with("ret "));
    let narrow = bs.len() == 3 && bs[ei].1.len() == 1 && ret_only && has_store;
    if !narrow && !names_local {
        return Ok(None);
    }
    // the control: from `%c`, inside the loop only
    let defs: HashMap<&str, &Line> = body
        .iter()
        .filter_map(|l| Some((defines(&l.ins)?, l)))
        .collect();
    let Some(mut ctl) = closure(&c, &defs, label, &HashSet::new()) else {
        return Ok(None);
    };
    let term = body.last().map(|l| l.n).unwrap_or_default();
    let entry = &bs[ei].0;
    // the phis: one edge from `E`, one from the loop
    let mut edges_of: Vec<(&Line, String, u32, String, String)> = Vec::new();
    for l in body {
        let Some((v, w, edges)) = phi(&l.ins) else {
            continue;
        };
        let from_entry: Vec<_> = edges.iter().filter(|x| x.1 == *entry).collect();
        let from_loop: Vec<_> = edges.iter().filter(|x| x.1 == *label).collect();
        let ([o], [i], 2) = (from_entry.as_slice(), from_loop.as_slice(), edges.len()) else {
            return Err((
                l.n,
                "a `phi` of the loop with other than one edge from the entry block and one from the loop".into(),
            ));
        };
        edges_of.push((l, v, w, o.0.clone(), i.0.clone()));
    }
    // a phi whose closure is inside the loop and of constants joins it
    let mut grew = true;
    while grew {
        grew = false;
        for (_, v, ..) in &edges_of {
            if let Some(more) = closure(v, &defs, label, &ctl).filter(|_| !ctl.contains(v)) {
                ctl.extend(more);
                grew = true;
            }
        }
    }
    let mut vals: HashMap<String, (u64, u32)> = HashMap::new();
    let mut steps: Vec<(String, String)> = Vec::new();
    let mut data: HashMap<String, (String, String)> = HashMap::new();
    for (l, v, w, o, i) in edges_of {
        if !ctl.contains(&v) {
            data.insert(v, (o, i));
            continue;
        }
        let k0 = value(&o, w, &HashMap::new()).ok_or((
            l.n,
            "a `phi` value from outside that is not a constant".to_string(),
        ))?;
        vals.insert(v.clone(), (k0, w));
        steps.push((v, i));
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
    if let Some(l) = body.iter().find(|l| l.ins.contains("%\"")) {
        return Err((l.n, "a quoted name in the loop".into()));
    }
    // the copies' names: none the function already has
    let own: HashSet<String> = body
        .iter()
        .filter_map(|l| defines(&l.ins).map(str::to_string))
        .collect();
    let mut taken: HashSet<String> = locals(head).into_iter().map(|x| x.2).collect();
    taken.extend(bs.iter().map(|b| b.0.clone()));
    for l in bs.iter().flat_map(|b| &b.1) {
        taken.extend(locals(&l.ins).into_iter().map(|x| x.2));
    }
    let in_order = body.iter().filter_map(|l| defines(&l.ins));
    for v in in_order.filter(|v| !ctl.contains(*v) && !data.contains_key(*v)) {
        let clash = (1..iterations.len())
            .map(|j| copy_name(v, j))
            .find(|u| taken.contains(u));
        if let Some(u) = clash {
            return Err((term, format!("the copy's name `%{u}` is taken")));
        }
    }
    let copied: Vec<Line> = control_free(&body[..body.len() - 1], &ctl);
    Ok(Some(Plan {
        entry: ei,
        blocks: vec![li],
        exit: xi,
        paths: vec![copied; iterations.len()],
        ctl,
        own,
        data,
        iterations,
    }))
}

/// The lines of `lines` an iteration copies: neither phis nor control.
pub(crate) fn control_free(lines: &[Line], ctl: &HashSet<String>) -> Vec<Line> {
    let copied = lines
        .iter()
        .filter(|l| phi(&l.ins).is_none() && !defines(&l.ins).is_some_and(|v| ctl.contains(v)));
    copied.cloned().collect()
}

/// The values the control value `seed` reads, closed under "an operand
/// that the loop `label` defines" and "a phi's value from the loop", past
/// those of `known`; `None` when one is defined outside the loop, is
/// `poison` or `undef`, or is a phi with a value from outside that is no
/// constant.
pub(crate) fn closure(
    seed: &str,
    defs: &HashMap<&str, &Line>,
    label: &str,
    known: &HashSet<String>,
) -> Option<HashSet<String>> {
    let mut out: HashSet<String> = HashSet::new();
    let mut todo = vec![seed.to_string()];
    while let Some(v) = todo.pop() {
        if known.contains(&v) || !out.insert(v.clone()) {
            continue;
        }
        let l = defs.get(v.as_str())?;
        if let Some((_, _, edges)) = phi(&l.ins) {
            for (val, from) in edges {
                match (val.strip_prefix('%'), from == label) {
                    (Some(n), true) => todo.push(n.to_string()),
                    (None, _) if val != "poison" && val != "undef" => {}
                    _ => return None,
                }
            }
        } else {
            let rhs = l.ins.split_once(" = ").map_or("", |x| x.1);
            if rhs.contains("poison") || rhs.contains("undef") {
                return None;
            }
            todo.extend(locals(rhs).into_iter().map(|x| x.2));
        }
    }
    Some(out)
}

/// A fold's answer: the folded lines, `None` (not the fold's shape), or
/// the line and the reason of a refusal.
pub type Folding = Result<Option<Vec<(usize, String)>>, (usize, String)>;

/// [`fold`] of the function's numbered lines `lines`, after the `define`
/// line `head`, on a 32-bit target only (the module documentation).
pub(crate) fn of(lines: &[(usize, String)], head: &str, target: crate::target::Target) -> Folding {
    match target.index_bits() {
        32 => fold(head, lines),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    /// Constants as LLVM writes them, and the names of the copies.
    #[test]
    fn literals_and_copy_names() {
        assert_eq!(crate::trip_fold_eval::literal(1, 1), "true");
        assert_eq!(crate::trip_fold_eval::literal(0, 1), "false");
        assert_eq!(crate::trip_fold_eval::literal(15, 32), "15");
        assert_eq!(
            crate::trip_fold_eval::literal(u64::from(u32::MAX), 32),
            "-1"
        );
        assert_eq!(super::copy_name("_11", 0), "_11");
        assert_eq!(super::copy_name("_11", 3), "u3._11");
    }
}
