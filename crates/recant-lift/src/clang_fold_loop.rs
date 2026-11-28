//! Loop discovery, control-value closure, and constant-trip evaluation for
//! [`crate::clang_fold`] (#4, #51, #53).
//!
//! Identifies single-entry, single-latch, single-exit natural loops whose
//! control values depend only on constants and whose body indexes a
//! `getelementptr` by a control value or steps a `phi ptr`, then evaluates all
//! control iterations up to `crate::bound::MAX_TRIPS` and selects a clash-free
//! non-numeric rename prefix.

use crate::clang_fold::{Block, Line, Plan, Values, br_targets, is_phi, parse_phi};
use crate::trip_fold::{defines, locals};
use crate::trip_fold_eval::{evaluate, value, width};
use std::collections::{HashMap, HashSet};

/// A single-entry, single-latch, single-exit natural loop of [`Block`]s.
pub(crate) struct NaturalLoop {
    /// The loop's blocks (header included).
    pub(crate) in_loop: HashSet<usize>,
    /// The one block outside the loop that branches to the header.
    pub(crate) entry: usize,
    /// The one block inside the loop that branches back to the header.
    pub(crate) latch: usize,
    /// The block the latch leaves to.
    pub(crate) exit: usize,
    /// The latch's branch condition (without `%`).
    pub(crate) cond: String,
    /// Whether the latch branches back when `cond` is true.
    pub(crate) back: bool,
}

/// The natural loop headed by `hi`, its entry block's terminator any `br`
/// to the header, or `None` if `hi` does not head a single-entry,
/// single-latch, single-exit loop.
pub(crate) fn natural_loop(bs: &[Block], hi: usize) -> Option<NaturalLoop> {
    let h_lbl = &bs[hi].label;
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); bs.len()];
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); bs.len()];
    let index: HashMap<&str, usize> = bs
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    for (i, b) in bs.iter().enumerate() {
        let last = b.body.last()?;
        let tgts = br_targets(&last.ins);
        if tgts.is_empty()
            && last.ins != "unreachable"
            && last.ins != "ret void"
            && !last.ins.starts_with("ret ")
        {
            return None;
        }
        for tgt in tgts {
            let &j = index.get(tgt)?;
            succs[i].push(j);
            preds[j].push(i);
        }
    }
    for &ti in &preds[hi] {
        let Some(br) = bs[ti]
            .body
            .last()
            .and_then(|l| l.ins.strip_prefix("br i1 %"))
        else {
            continue;
        };
        let parts: Vec<&str> = br.split(", label %").map(str::trim).collect();
        let (cond, back, exit_lbl) = match parts.as_slice() {
            [c, t, f] if t == h_lbl && f != h_lbl => (c.to_string(), true, *f),
            [c, t, f] if f == h_lbl && t != h_lbl => (c.to_string(), false, *t),
            _ => continue,
        };
        let &xi = index.get(exit_lbl)?;
        let mut in_loop = HashSet::from([hi]);
        let mut stack = Vec::new();
        if ti != hi {
            in_loop.insert(ti);
            stack.push(ti);
        }
        while let Some(u) = stack.pop() {
            for &p in &preds[u] {
                if in_loop.insert(p) && p != hi {
                    stack.push(p);
                }
            }
        }
        if in_loop.contains(&0) || in_loop.contains(&xi) {
            continue;
        }
        let out_preds: Vec<usize> = preds[hi]
            .iter()
            .copied()
            .filter(|p| !in_loop.contains(p))
            .collect();
        let in_preds: Vec<usize> = preds[hi]
            .iter()
            .copied()
            .filter(|p| in_loop.contains(p))
            .collect();
        if out_preds.len() != 1 || in_preds != [ti] {
            continue;
        }
        let ei = out_preds[0];
        if ei == xi {
            continue;
        }
        let all_br = in_loop.iter().all(|&b| !succs[b].is_empty());
        let single_entry = in_loop
            .iter()
            .all(|&b| b == hi || preds[b].iter().all(|p| in_loop.contains(p)));
        let single_exit = in_loop.iter().all(|&b| {
            succs[b]
                .iter()
                .all(|&s| in_loop.contains(&s) || (b == ti && s == xi))
        });
        if all_br && single_entry && single_exit {
            return Some(NaturalLoop {
                in_loop,
                entry: ei,
                latch: ti,
                exit: xi,
                cond,
                back,
            });
        }
    }
    None
}

/// [`natural_loop`] entered by an unconditional `br` to the header, as
/// `(in_loop, entry, latch, exit, cond, back_on_true)`.
fn find_loop(
    bs: &[Block],
    hi: usize,
) -> Option<(HashSet<usize>, usize, usize, usize, String, bool)> {
    let l = natural_loop(bs, hi)?;
    let want_br = format!("br label %{}", bs[hi].label);
    (bs[l.entry].body.last().map(|x| x.ins.as_str()) == Some(want_br.as_str()))
        .then_some((l.in_loop, l.entry, l.latch, l.exit, l.cond, l.back))
}

/// Closure of `seed` inside `defs_ht` (definitions in header `H` and latch `T`
/// only), rejecting non-constant outside phi edges, `poison`/`undef`, and
/// non-control operations.
fn closure(
    seed: &str,
    defs_ht: &HashMap<&str, (bool, &Line)>,
    e_lbl: &str,
    t_lbl: &str,
    known: &HashSet<String>,
) -> Option<HashSet<String>> {
    let mut out = HashSet::new();
    let mut todo = vec![seed.to_string()];
    while let Some(v) = todo.pop() {
        if known.contains(&v) || !out.insert(v.clone()) {
            continue;
        }
        let &(in_header, l) = defs_ht.get(v.as_str())?;
        if let Some((_, ty, edges)) = parse_phi(&l.ins) {
            width(&ty)?;
            if !in_header || edges.len() != 2 {
                return None;
            }
            let (mut saw_e, mut saw_t) = (false, false);
            for (val, from) in edges {
                if val == "poison" || val == "undef" {
                    return None;
                }
                if from == e_lbl && !saw_e {
                    if val.starts_with('%') {
                        return None;
                    }
                    saw_e = true;
                } else if from == t_lbl && !saw_t {
                    if let Some(n) = val.strip_prefix('%') {
                        todo.push(n.to_string());
                    }
                    saw_t = true;
                } else {
                    return None;
                }
            }
            if !(saw_e && saw_t) {
                return None;
            }
        } else {
            let rhs = l.ins.split_once(" = ")?.1;
            let op = rhs.split_whitespace().next()?;
            if !matches!(op, "add" | "sub" | "icmp" | "zext")
                || rhs.contains("poison")
                || rhs.contains("undef")
            {
                return None;
            }
            todo.extend(locals(rhs).into_iter().map(|x| x.2));
        }
    }
    Some(out)
}

/// Analyze candidate loop header `hi` of `bs` and build an unfolding [`Plan`]
/// when the loop has constant control and indexes memory via `getelementptr`
/// or a stepped `phi ptr`.
pub(crate) fn analyze(
    head: &str,
    bs: &[Block],
    hi: usize,
    round: &mut usize,
) -> Result<Option<Plan>, (usize, String)> {
    let Some((in_loop, ei, ti, xi, cond, back)) = find_loop(bs, hi) else {
        return Ok(None);
    };
    if in_loop
        .iter()
        .any(|&b| bs[b].body.iter().any(|l| l.ins.contains("%\"")))
    {
        return Ok(None);
    }
    let (e_lbl, t_lbl) = (bs[ei].label.as_str(), bs[ti].label.as_str());
    let mut defs_ht: HashMap<&str, (bool, &Line)> = HashMap::new();
    for l in &bs[hi].body {
        if let Some(v) = defines(&l.ins) {
            defs_ht.insert(v, (true, l));
        }
    }
    if ti != hi {
        for l in &bs[ti].body {
            if let Some(v) = defines(&l.ins) {
                defs_ht.insert(v, (false, l));
            }
        }
    }
    let Some(mut ctl) = closure(&cond, &defs_ht, e_lbl, t_lbl, &HashSet::new()) else {
        return Ok(None);
    };
    let mut header_phis = Vec::new();
    for l in &bs[hi].body {
        let Some((v, ty, edges)) = parse_phi(&l.ins) else {
            continue;
        };
        let from_e: Vec<_> = edges.iter().filter(|(_, f)| f == e_lbl).collect();
        let from_t: Vec<_> = edges.iter().filter(|(_, f)| f == t_lbl).collect();
        let ([o], [i], 2) = (from_e.as_slice(), from_t.as_slice(), edges.len()) else {
            return Ok(None);
        };
        header_phis.push((l, v, ty, o.0.clone(), i.0.clone()));
    }
    let mut grew = true;
    while grew {
        grew = false;
        for (_, v, ..) in &header_phis {
            if !ctl.contains(v)
                && let Some(more) = closure(v, &defs_ht, e_lbl, t_lbl, &ctl)
            {
                ctl.extend(more);
                grew = true;
            }
        }
        for (&v, &(_, l)) in &defs_ht {
            if ctl.contains(v) || is_phi(&l.ins) {
                continue;
            }
            let Some((_, rhs)) = l.ins.split_once(" = ") else {
                continue;
            };
            let op = rhs.split_whitespace().next().unwrap_or_default();
            if !matches!(op, "add" | "sub" | "icmp" | "zext")
                || rhs.contains("poison")
                || rhs.contains("undef")
            {
                continue;
            }
            let ops = locals(rhs);
            if !ops.is_empty() && ops.iter().all(|(_, _, u)| ctl.contains(u)) {
                ctl.insert(v.to_string());
                grew = true;
            }
        }
    }
    // Fold only loops that index a `getelementptr` by a control value or step a `phi ptr`.
    let indexes_mem = in_loop.iter().any(|&b| {
        bs[b].body.iter().any(|l| {
            l.ins
                .split_once(" = getelementptr ")
                .is_some_and(|(_, rhs)| {
                    let ops = locals(rhs);
                    ops.iter().any(|(_, _, v)| ctl.contains(v))
                        || header_phis.iter().any(|(_, p, ty, _, _)| {
                            ty == "ptr" && ops.iter().any(|(_, _, v)| v == p)
                        })
                })
        })
    });
    if !indexes_mem {
        return Ok(None);
    }
    let (mut vals, mut steps, mut data) = (Values::new(), Vec::new(), HashMap::new());
    for (l, v, ty, o, i) in header_phis {
        if !ctl.contains(&v) {
            data.insert(v, (o, i));
            continue;
        }
        let Some(w) = width(&ty) else {
            return Ok(None);
        };
        let Some(k0) = value(&o, w, &HashMap::new()) else {
            return Err((l.n, "clang C: non-constant control phi entry".into()));
        };
        vals.insert(v.clone(), (k0, w));
        steps.push((v, i));
    }
    let ctl_blocks: Vec<usize> = if ti == hi { vec![hi] } else { vec![hi, ti] };
    let mut ctl_insts: Vec<&Line> = Vec::new();
    for bi in ctl_blocks {
        for l in &bs[bi].body[..bs[bi].body.len() - 1] {
            if !is_phi(&l.ins) && defines(&l.ins).is_some_and(|v| ctl.contains(v)) {
                ctl_insts.push(l);
            }
        }
    }
    let term_line = bs[ti].body.last().map_or(0, |l| l.n);
    let iterations = eval_iterations(&ctl_insts, &steps, &cond, back, term_line, vals)?;
    let (mut own_vals, mut own_labels) = (HashSet::new(), HashSet::new());
    for &bi in &in_loop {
        own_labels.insert(bs[bi].label.clone());
        for l in &bs[bi].body {
            if let Some(v) = defines(&l.ins)
                && !ctl.contains(v)
                && !(bi == hi && data.contains_key(v))
            {
                own_vals.insert(v.to_string());
            }
        }
    }
    let prefix = fresh_prefix(head, bs, &own_vals, &own_labels, iterations.len(), round);
    Ok(Some(Plan {
        entry: ei,
        header: hi,
        latch: ti,
        exit: xi,
        in_loop,
        ctl,
        data,
        own_vals,
        own_labels,
        iterations,
        prefix,
    }))
}

fn eval_iterations(
    ctl_insts: &[&Line],
    steps: &[(String, String)],
    cond: &str,
    back: bool,
    term_line: usize,
    mut vals: Values,
) -> Result<Vec<Values>, (usize, String)> {
    let mut iterations = Vec::new();
    loop {
        for l in ctl_insts {
            let v = defines(&l.ins).unwrap_or_default().to_string();
            let r = evaluate(&l.ins, &vals).map_err(|e| (l.n, format!("clang C: {e}")))?;
            vals.insert(v, r);
        }
        let taken = vals
            .get(cond)
            .map(|x| x.0 == 1)
            .ok_or_else(|| (term_line, "clang C: control condition not evaluated".into()))?;
        iterations.push(vals.clone());
        if taken != back {
            return Ok(iterations);
        }
        if iterations.len() >= crate::bound::MAX_TRIPS {
            return Err((
                term_line,
                format!(
                    "clang C: a constant trip count above {}",
                    crate::bound::MAX_TRIPS
                ),
            ));
        }
        let mut next = HashMap::new();
        for (p, s) in steps {
            let w = vals[p].1;
            let v = value(s, w, &vals)
                .ok_or_else(|| (term_line, "clang C: non-constant control back edge".into()))?;
            next.insert(p.clone(), (v, w));
        }
        vals = next;
    }
}

fn fresh_prefix(
    head: &str,
    bs: &[Block],
    own_vals: &HashSet<String>,
    own_labels: &HashSet<String>,
    trips: usize,
    round: &mut usize,
) -> String {
    let mut taken: HashSet<String> = locals(head).into_iter().map(|x| x.2).collect();
    for b in bs {
        taken.insert(b.label.clone());
        for l in &b.body {
            taken.extend(locals(&l.ins).into_iter().map(|x| x.2));
        }
    }
    loop {
        let cand = format!("f{}_", *round);
        *round += 1;
        let clashes = (0..trips).any(|j| {
            own_vals
                .iter()
                .chain(own_labels)
                .any(|v| taken.contains(&format!("{cand}{j}_{v}")))
        });
        if !clashes {
            return cand;
        }
    }
}
