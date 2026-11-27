//! Constant-trip-count folding of array-indexing loops for the clang front
//! (`crate::clang`, #4, #51, #53).
//!
//! At `-O1` on RV32IM, clang keeps counted `for` loops over fixed-size
//! `[static restrict N]` arrays (`dot4`, `fir4_q15`, `sum8`, `crc32_buf4`,
//! `xor_mask4`). Folding any single-entry, single-latch, single-exit natural
//! loop whose control depends only on constants and whose body indexes a
//! `getelementptr` by a control value turns loop-indexed array loads and stores
//! into constant-offset accesses that `crate::memory` bounds and lifts
//! directly, while leaving scalar loops (and inner scalar loops such as
//! `crc32_buf4`'s inner bit loop) untouched.
//!
//! Every emitted label and value uses a fresh non-numeric name so surviving
//! numeric slots stay in LLVM's strictly increasing slot order
//! (`crate::gate_names`), and every emitted line retains its original 1-based
//! clang source line number for error reporting.

use crate::clang_fold_emit::apply;
use crate::gate_text::uncommented;
use crate::trip_fold::{defines, locals};
use crate::trip_fold_eval::{evaluate, value, width};
use std::collections::{HashMap, HashSet};

/// Upper bound on total unfolded lines produced for one function so deeply
/// nested crafted IR cannot blow up work or memory.
const MAX_FOLDED_LINES: usize = 4_096;

#[derive(Clone)]
pub(crate) struct Line {
    pub(crate) n: usize,
    pub(crate) ins: String,
}

#[derive(Clone)]
pub(crate) struct Block {
    pub(crate) label: String,
    pub(crate) line: usize,
    pub(crate) body: Vec<Line>,
}

pub(crate) type Values = HashMap<String, (u64, u32)>;

pub(crate) struct Plan {
    pub(crate) entry: usize,
    pub(crate) header: usize,
    pub(crate) latch: usize,
    pub(crate) exit: usize,
    pub(crate) in_loop: HashSet<usize>,
    pub(crate) ctl: HashSet<String>,
    pub(crate) data: HashMap<String, (String, String)>,
    pub(crate) own_vals: HashSet<String>,
    pub(crate) own_labels: HashSet<String>,
    pub(crate) iterations: Vec<Values>,
    pub(crate) prefix: String,
}

pub(crate) type ParsedPhi = (String, String, Vec<(String, String)>);
pub(crate) type Folded = Result<Option<Vec<(usize, String)>>, (usize, String)>;

/// Parse a `phi` of any type (`iK` or `ptr`): `(lhs, ty, [(val, pred), ...])`.
pub(crate) fn parse_phi(ins: &str) -> Option<ParsedPhi> {
    let (v, rhs) = ins.trim().split_once(" = ")?;
    let rest = rhs.strip_prefix("phi ")?;
    let open = rest.find('[')?;
    let ty = rest[..open].trim().to_string();
    let mut edges = Vec::new();
    for e in crate::parse::parts(&rest[open..]) {
        let inner = e.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
        let [val, lbl] = crate::parse::parts(inner)[..] else {
            return None;
        };
        edges.push((val.to_string(), lbl.strip_prefix('%')?.to_string()));
    }
    Some((v.strip_prefix('%')?.to_string(), ty, edges))
}

pub(crate) fn is_phi(ins: &str) -> bool {
    ins.split_once(" = ")
        .is_some_and(|(_, r)| r.starts_with("phi "))
}

/// Branch targets of terminator `term`, if it is a `br`.
pub(crate) fn br_targets(term: &str) -> Vec<&str> {
    let Some(rest) = term.strip_prefix("br ") else {
        return Vec::new();
    };
    crate::parse::parts(rest)
        .into_iter()
        .filter_map(|p| p.strip_prefix("label %"))
        .collect()
}

fn parse_blocks(lines: &[(usize, String)]) -> Option<Vec<Block>> {
    let mut out: Vec<Block> = Vec::new();
    for (n, raw) in lines {
        let text = uncommented(raw).trim_end();
        if text.is_empty() {
            continue;
        }
        if !text.starts_with(' ') {
            out.push(Block {
                label: text.strip_suffix(':')?.to_string(),
                line: *n,
                body: Vec::new(),
            });
            continue;
        }
        out.last_mut()?.body.push(Line {
            n: *n,
            ins: text.trim().to_string(),
        });
    }
    (!out.is_empty()).then_some(out)
}

/// Fold constant-trip array-indexing loops in `lines` (the rewritten lines
/// between `define ... {` and `}`, each paired with its 1-based clang line).
/// Returns `Ok(None)` when no loop qualifies.
pub(crate) fn fold(head: &str, lines: &[(usize, String)]) -> Folded {
    let Some(mut bs) = parse_blocks(lines) else {
        return Ok(None);
    };
    let (mut any, mut round) = (false, 0usize);
    'next: loop {
        for hi in 1..bs.len() {
            if let Some(plan) = analyze(head, &bs, hi, &mut round)? {
                bs = apply(bs, &plan);
                let total: usize = bs.iter().map(|b| b.body.len() + 1).sum();
                if total > MAX_FOLDED_LINES {
                    return Err((
                        bs[0].line,
                        format!("clang C: folded array loop exceeds {MAX_FOLDED_LINES} lines"),
                    ));
                }
                any = true;
                continue 'next;
            }
        }
        break;
    }
    if !any {
        return Ok(None);
    }
    let mut out = Vec::new();
    for b in bs {
        out.push((b.line, format!("{}:", b.label)));
        for l in b.body {
            out.push((l.n, format!("  {}", l.ins)));
        }
    }
    Ok(Some(out))
}

type LoopShape = (HashSet<usize>, usize, usize, usize, String, bool);

/// Natural loop `(in_loop, entry, latch, exit, cond, back_on_true)` with
/// header `hi`, or `None` if `hi` does not head a single-entry, single-latch,
/// single-exit loop.
fn find_loop(bs: &[Block], hi: usize) -> Option<LoopShape> {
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
        let want_br = format!("br label %{h_lbl}");
        if ei == xi || bs[ei].body.last().map(|l| l.ins.as_str()) != Some(want_br.as_str()) {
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
            return Some((in_loop, ei, ti, xi, cond, back));
        }
    }
    None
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

fn analyze(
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
