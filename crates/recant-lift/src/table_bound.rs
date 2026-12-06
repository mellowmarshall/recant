//! Acyclic CFG interval bounds for 32-bit constant-table indexes (#1308).
//!
//! Computes sound unsigned `[lo, hi]` intervals over an acyclic function body
//! starting from branch comparisons (`icmp ult`/`ule`/`ugt`/`uge` against a
//! constant), including entry panic guards and interior branch splits, and
//! propagates them through non-wrapping `sub`, `add`, `and`, `lshr`, and `phi`
//! instructions. The lifter uses the resulting upper bound only to decide
//! whether a constant-table load is statically below its array length; the
//! independent checker re-proves the bound from first principles with Z3
//! (`recant_smt::lift_load::cfg_bound`).

use crate::line;
use crate::parse::parts;
use crate::target::Target;
use std::collections::{HashMap, VecDeque};

type Interval = (u32, u32);
type Env = HashMap<String, Interval>;
type EdgeCond = Option<(String, bool)>;
type Edge = (EdgeCond, usize);

#[derive(Clone, Debug)]
struct Cmp {
    pred: String,
    var: String,
    bound: u32,
}

#[derive(Clone, Debug)]
struct Block {
    label: String,
    insts: Vec<String>,
}

fn clean_local(s: &str) -> Option<&str> {
    s.trim().strip_prefix('%').map(|v| v.trim_matches('"'))
}

fn intersect(a: Interval, b: Interval) -> Option<Interval> {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    (lo <= hi).then_some((lo, hi))
}

fn hull(a: Interval, b: Interval) -> Interval {
    (a.0.min(b.0), a.1.max(b.1))
}

fn merge_envs(a: &Env, b: &Env) -> Env {
    let mut out = HashMap::new();
    for (k, &iv_a) in a {
        if let Some(&iv_b) = b.get(k) {
            out.insert(k.clone(), hull(iv_a, iv_b));
        }
    }
    out
}

fn refine_interval(cur: Interval, pred: &str, bound: u32, taken: bool) -> Option<Interval> {
    let want = match (pred, taken) {
        ("ult", true) | ("uge", false) => (0, bound.checked_sub(1)?),
        ("uge", true) | ("ult", false) => (bound, u32::MAX),
        ("ule", true) | ("ugt", false) => (0, bound),
        ("ugt", true) | ("ule", false) => (bound.checked_add(1)?, u32::MAX),
        _ => return Some(cur),
    };
    intersect(cur, want)
}

fn parse_blocks(body: &str) -> Option<Vec<Block>> {
    let mut blocks: Vec<Block> = Vec::new();
    for raw in body.lines().skip(1) {
        let t = line::text(raw).ok()?;
        let t = t.trim_end();
        if t == "}" {
            break;
        }
        if t.trim().is_empty() || t.trim_start().starts_with("#dbg_") {
            continue;
        }
        if !t.starts_with(' ') {
            let label = t.strip_suffix(':')?.trim_matches('"').to_string();
            blocks.push(Block {
                label,
                insts: Vec::new(),
            });
        } else {
            if blocks.is_empty() {
                blocks.push(Block {
                    label: String::new(),
                    insts: Vec::new(),
                });
            }
            blocks.last_mut()?.insts.push(t.trim().to_string());
        }
    }
    (!blocks.is_empty()).then_some(blocks)
}

fn is_panic_block(b: &Block, noreturn: &[String]) -> bool {
    if b.insts.len() < 2 || b.insts[b.insts.len() - 1] != "unreachable" {
        return false;
    }
    let call = b.insts[b.insts.len() - 2]
        .strip_prefix("tail ")
        .unwrap_or(&b.insts[b.insts.len() - 2]);
    let Some(after) = call.strip_prefix("call void @") else {
        return false;
    };
    let callee = after
        .split('(')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    noreturn.iter().any(|n| n == callee)
}

fn parse_icmp(rhs: &str, idx_ty: &str) -> Option<Cmp> {
    let after = rhs.strip_prefix("icmp ")?;
    let after = after.strip_prefix("samesign ").unwrap_or(after);
    let (pred, ops) = after.split_once(' ')?;
    if !matches!(pred, "ult" | "ule" | "ugt" | "uge") {
        return None;
    }
    let ps = parts(ops);
    let [a, b] = ps.as_slice() else {
        return None;
    };
    let (ty, a_op) = a.split_once(' ')?;
    if ty != idx_ty {
        return None;
    }
    if let Some(var) = clean_local(a_op)
        && let Ok(bound) = b.trim().parse::<u32>()
    {
        return Some(Cmp {
            pred: pred.to_string(),
            var: var.to_string(),
            bound,
        });
    }
    if let Ok(bound) = a_op.trim().parse::<u32>()
        && let Some(var) = clean_local(b)
    {
        let flipped = match pred {
            "ult" => "ugt",
            "ule" => "uge",
            "ugt" => "ult",
            _ => "ule",
        };
        return Some(Cmp {
            pred: flipped.to_string(),
            var: var.to_string(),
            bound,
        });
    }
    None
}

fn parse_term(term: &str) -> Vec<(EdgeCond, String)> {
    if let Some(rest) = term.strip_prefix("br label %") {
        return vec![(None, rest.trim().trim_matches('"').to_string())];
    }
    let Some(rest) = term.strip_prefix("br ") else {
        return Vec::new();
    };
    let ps = parts(rest);
    let [c, t, f] = ps.as_slice() else {
        return Vec::new();
    };
    let Some(cond) = c.strip_prefix("i1 ").and_then(clean_local) else {
        return Vec::new();
    };
    let Some(t_lbl) = t.strip_prefix("label ").and_then(clean_local) else {
        return Vec::new();
    };
    let Some(f_lbl) = f.strip_prefix("label ").and_then(clean_local) else {
        return Vec::new();
    };
    vec![
        (Some((cond.to_string(), true)), t_lbl.to_string()),
        (Some((cond.to_string(), false)), f_lbl.to_string()),
    ]
}

fn eval_inst(
    rhs: &str,
    idx_ty: &str,
    env: &Env,
    incoming: &HashMap<String, Env>,
) -> Option<Interval> {
    if let Some(rest) = rhs.strip_prefix("phi ") {
        let body = rest.strip_prefix(idx_ty)?.trim();
        let mut acc: Option<Interval> = None;
        for chunk in body.split(']') {
            let chunk = chunk.trim().trim_start_matches(',').trim();
            if chunk.is_empty() {
                continue;
            }
            let inner = chunk.strip_prefix('[')?.trim();
            let (val, pred) = inner.split_once(',')?;
            let pred = clean_local(pred)?;
            let pred_env = incoming.get(pred)?;
            let iv = if let Ok(c) = val.trim().parse::<u32>() {
                (c, c)
            } else {
                *pred_env.get(clean_local(val)?)?
            };
            acc = Some(match acc {
                None => iv,
                Some(prev) => hull(prev, iv),
            });
        }
        return acc;
    }

    let (op, rest) = rhs.split_once(' ')?;
    let rest = rest
        .trim_start_matches("nuw ")
        .trim_start_matches("nsw ")
        .trim_start_matches("nuw ");
    let rest = rest.strip_prefix(idx_ty)?.trim();
    let ps = parts(rest);
    let [a, b] = ps.as_slice() else {
        return None;
    };
    let a = a.trim();
    let b = b.trim();
    match op {
        "sub" => {
            if let Ok(c) = a.parse::<u32>()
                && let Some(x) = clean_local(b)
                && let Some(&(lo, hi)) = env.get(x)
                && hi <= c
            {
                return Some((c - hi, c - lo));
            }
            if let Some(x) = clean_local(a)
                && let Ok(c) = b.parse::<u32>()
                && let Some(&(lo, hi)) = env.get(x)
                && lo >= c
            {
                return Some((lo - c, hi - c));
            }
            None
        }
        "add" => {
            let (x, c) = if let Some(x) = clean_local(a)
                && let Ok(c) = b.parse::<u32>()
            {
                (x, c)
            } else if let Ok(c) = a.parse::<u32>()
                && let Some(x) = clean_local(b)
            {
                (x, c)
            } else {
                return None;
            };
            let &(lo, hi) = env.get(x)?;
            Some((lo.checked_add(c)?, hi.checked_add(c)?))
        }
        "and" => {
            let (x, c) = if let Some(x) = clean_local(a)
                && let Ok(c) = b.parse::<u32>()
            {
                (x, c)
            } else if let Ok(c) = a.parse::<u32>()
                && let Some(x) = clean_local(b)
            {
                (x, c)
            } else {
                return None;
            };
            let hi = env.get(x).map_or(c, |&(_, h)| h.min(c));
            Some((0, hi))
        }
        "lshr" => {
            let x = clean_local(a)?;
            let c = b.parse::<u32>().ok().filter(|&k| k < 32)?;
            match env.get(x) {
                Some(&(lo, hi)) => Some((lo >> c, hi >> c)),
                None => Some((0, u32::MAX >> c)),
            }
        }
        _ => None,
    }
}

/// Sound upper bound on `%ix` at the block defining `%gep_name = getelementptr ...`.
pub(crate) fn bound_at(
    body: &str,
    gep_name: &str,
    ix: &str,
    noreturn: &[String],
    target: Target,
) -> Option<u32> {
    if target.index_bits() != 32 {
        return None;
    }
    let idx_ty = target.index();
    let blocks = parse_blocks(body)?;
    if !blocks.iter().any(|b| is_panic_block(b, noreturn)) {
        return None;
    }
    let n = blocks.len();
    let label_to_idx: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();

    let mut cmps: HashMap<String, Cmp> = HashMap::new();
    let mut target_block = None;
    for (bi, b) in blocks.iter().enumerate() {
        for inst in &b.insts {
            let Some((lhs, rhs)) = inst.split_once(" = ") else {
                continue;
            };
            let Some(name) = clean_local(lhs) else {
                continue;
            };
            if name == gep_name && rhs.trim_start().starts_with("getelementptr ") {
                target_block = Some(bi);
            }
            if let Some(cmp) = parse_icmp(rhs.trim(), idx_ty) {
                cmps.insert(name.to_string(), cmp);
            }
        }
    }
    let target_bi = target_block?;

    let mut succs: Vec<Vec<Edge>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for (bi, b) in blocks.iter().enumerate() {
        if is_panic_block(b, noreturn) {
            continue;
        }
        let Some(term) = b.insts.last() else {
            continue;
        };
        for (cond, dst_lbl) in parse_term(term) {
            let &di = label_to_idx.get(dst_lbl.as_str())?;
            if is_panic_block(&blocks[di], noreturn) {
                continue;
            }
            succs[bi].push((cond, di));
            indeg[di] += 1;
        }
    }

    let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(u) = q.pop_front() {
        order.push(u);
        for &(_, v) in &succs[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                q.push_back(v);
            }
        }
    }
    if order.len() != n {
        return None;
    }

    let mut incoming: Vec<HashMap<String, Env>> = vec![HashMap::new(); n];
    let mut reachable = vec![false; n];
    reachable[0] = true;

    for bi in order {
        if !reachable[bi] {
            continue;
        }
        let mut env: Env = if bi == 0 {
            HashMap::new()
        } else {
            let preds: Vec<&Env> = incoming[bi].values().collect();
            if preds.is_empty() {
                continue;
            }
            let mut merged = preds[0].clone();
            for other in &preds[1..] {
                merged = merge_envs(&merged, other);
            }
            merged
        };

        for inst in &blocks[bi].insts {
            let Some((lhs, rhs)) = inst.split_once(" = ") else {
                continue;
            };
            let Some(name) = clean_local(lhs) else {
                continue;
            };
            if bi == target_bi && name == gep_name {
                return env.get(ix).map(|&(_, hi)| hi);
            }
            if let Some(iv) = eval_inst(rhs.trim(), idx_ty, &env, &incoming[bi]) {
                env.insert(name.to_string(), iv);
            }
        }

        if bi == target_bi {
            return env.get(ix).map(|&(_, hi)| hi);
        }

        for (cond, di) in &succs[bi] {
            let mut edge_env = env.clone();
            let mut feasible = true;
            if let Some((cname, taken)) = cond
                && let Some(cmp) = cmps.get(cname)
            {
                let cur = edge_env.get(&cmp.var).copied().unwrap_or((0, u32::MAX));
                match refine_interval(cur, &cmp.pred, cmp.bound, *taken) {
                    Some(iv) => {
                        edge_env.insert(cmp.var.clone(), iv);
                    }
                    None => feasible = false,
                }
            }
            if feasible {
                reachable[*di] = true;
                incoming[*di]
                    .entry(blocks[bi].label.clone())
                    .and_modify(|prev| *prev = merge_envs(prev, &edge_env))
                    .or_insert(edge_env);
            }
        }
    }

    None
}
