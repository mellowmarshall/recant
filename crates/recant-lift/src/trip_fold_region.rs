//! The lifter's fold of a loop of several blocks with a constant trip
//! count (#998, `crate::trip_fold`'s second shape): `poly1305::mul_mod`'s
//! `for i in 0..5`, whose unrolled `for j in 0..5` branches on `i + j <
//! 5` into one of two arms per term. recant-smt folds the same loops by
//! its own code (`llvm_trip_fold_region`, no code shared).
//!
//! **Which loops.** A header `H` with one predecessor `E` outside the
//! loop, which ends `br label %H`; a latch `T` (not `H`) that ends `br i1
//! %c, label %H, label %X` (either order); the loop's blocks are those `H`
//! reaches without passing `H` or `X`, at least two, each ending `br label`
//! or `br i1` into the loop, but `T`, and none entered from outside but
//! `H` from `E`; `X` has `T` as its one predecessor and no phi; only `H`
//! has phis; and the loop names a local array. The control is the
//! closure of every branch condition of the loop (`crate::trip_fold`'s,
//! a phi's loop value read from `T`), then each `add`, `sub`, `icmp` or
//! `zext` of the loop whose operands are all control (the term index `i +
//! j`). Each iteration runs the control from `H`'s phis along the one path
//! its branches take (a block met twice in one iteration is refused).
//!
//! **The text.** As the one-block fold's (`crate::trip_fold_text`), but
//! copy `j` holds the lines of the blocks iteration `j` runs, in order:
//! each other block's lines, which no run of that iteration executes,
//! are dropped. Only `H` has phis, so no value of a dropped arm is read
//! after its arm.

use crate::trip_fold::{closure, control_free, copy_name, defines, locals, phi};
use crate::trip_fold_eval::{evaluate, value};
use crate::trip_fold_text::{Block, Line, Plan};
use std::collections::{HashMap, HashSet};

/// The successors of block `b` (its terminator's labels), or `None` when it
/// ends other than `br`.
fn succ(b: &Block) -> Option<(Option<String>, Vec<String>)> {
    let last = b.1.last()?;
    if let Some(t) = last.ins.strip_prefix("br label %") {
        return Some((None, vec![t.trim().to_string()]));
    }
    let rest = last.ins.strip_prefix("br i1 %")?;
    let ps: Vec<&str> = rest.split(", label %").map(str::trim).collect();
    let [c, t, e] = ps.as_slice() else {
        return None;
    };
    Some((Some(c.to_string()), vec![t.to_string(), e.to_string()]))
}

/// Block `hi` of `bs` as the header of a loop of the module documentation:
/// its plan, `None` when it is not one, or the line and the reason of a
/// refusal.
pub(crate) fn analyze(
    head: &str,
    bs: &[Block],
    hi: usize,
) -> Result<Option<Plan>, (usize, String)> {
    let label = &bs[hi].0;
    let at = |l: &str| bs.iter().position(|b| b.0 == l);
    let into = |k: usize, to: &str| succ(&bs[k]).is_some_and(|(_, s)| s.iter().any(|x| x == to));
    // the latch: a block other than `H` branching back to `H` and out
    let mut latch = None;
    for (k, b) in bs.iter().enumerate() {
        if k == hi || !into(k, label) {
            continue;
        }
        match (succ(b), &latch) {
            (Some((None, _)), _) => {}
            (Some((Some(c), s)), None) if s.iter().filter(|x| *x == label).count() == 1 => {
                let exit = s.iter().find(|x| *x != label).cloned().unwrap_or_default();
                latch = Some((k, s[0] == *label, exit, c));
            }
            _ => return Ok(None),
        }
    }
    let Some((ti, back, exit, _)) = latch else {
        return Ok(None);
    };
    let Some(xi) = at(&exit) else {
        return Ok(None);
    };
    // the loop's blocks: those `H` reaches without passing `H` or `X`
    let mut region = vec![hi];
    let mut todo = vec![hi];
    while let Some(k) = todo.pop() {
        let Some((_, s)) = succ(&bs[k]) else {
            return Ok(None);
        };
        for t in s.iter().filter(|t| *t != label && **t != exit) {
            let Some(n) = at(t) else { return Ok(None) };
            if !region.contains(&n) {
                region.push(n);
                todo.push(n);
            }
        }
    }
    region.sort_unstable();
    let inside: HashSet<&str> = region.iter().map(|&k| bs[k].0.as_str()).collect();
    let outside: Vec<usize> = (0..bs.len()).filter(|k| !region.contains(k)).collect();
    let entries: Vec<usize> = outside
        .iter()
        .copied()
        .filter(|&k| into(k, label))
        .collect();
    let [ei] = entries.as_slice() else {
        return Ok(None);
    };
    let ei = *ei;
    let entered = outside
        .iter()
        .any(|&k| inside.iter().any(|t| *t != label.as_str() && into(k, t)));
    let x_preds = (0..bs.len()).filter(|&k| into(k, &exit)).count();
    let leaves = region
        .iter()
        .any(|&k| k != ti && (into(k, &exit) || (into(k, label) && k != ti)));
    let phis_off_h = region
        .iter()
        .any(|&k| k != hi && bs[k].1.iter().any(|l| phi(&l.ins).is_some()));
    let x_phi = bs[xi].1.iter().any(|l| phi(&l.ins).is_some());
    let entry_br = bs[ei]
        .1
        .last()
        .is_some_and(|l| l.ins == format!("br label %{label}"));
    if region.len() < 2 || !region.contains(&ti) || entered || leaves || phis_off_h {
        return Ok(None);
    }
    if !entry_br || x_preds != 1 || x_phi || xi == ei {
        return Ok(None);
    }
    let lines: Vec<&Line> = region.iter().flat_map(|&k| &bs[k].1).collect();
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
    let names_local = lines.iter().any(|l| {
        locals(&l.ins)
            .iter()
            .any(|x| allocas.contains(x.2.as_str()))
    });
    if !names_local {
        return Ok(None);
    }
    // the control: every condition's closure, then the values of it
    let defs: HashMap<&str, &Line> = lines
        .iter()
        .filter_map(|l| Some((defines(&l.ins)?, *l)))
        .collect();
    let t_label = &bs[ti].0;
    let mut ctl: HashSet<String> = HashSet::new();
    for &k in &region {
        if let Some((Some(cond), _)) = succ(&bs[k]) {
            let Some(more) = closure(&cond, &defs, t_label, &ctl) else {
                return Ok(None);
            };
            ctl.extend(more);
        }
    }
    let entry = &bs[ei].0;
    let mut edges_of: Vec<(&Line, String, u32, String, String)> = Vec::new();
    for l in &bs[hi].1 {
        let Some((v, w, edges)) = phi(&l.ins) else {
            continue;
        };
        let from_entry: Vec<_> = edges.iter().filter(|x| x.1 == *entry).collect();
        let from_loop: Vec<_> = edges.iter().filter(|x| x.1 == *t_label).collect();
        let ([o], [i], 2) = (from_entry.as_slice(), from_loop.as_slice(), edges.len()) else {
            return Err((
                l.n,
                "a `phi` of the loop with other than one edge from the entry block and one from the latch".into(),
            ));
        };
        edges_of.push((l, v, w, o.0.clone(), i.0.clone()));
    }
    let mut grew = true;
    while grew {
        grew = false;
        for (_, v, ..) in &edges_of {
            if let Some(more) = closure(v, &defs, t_label, &ctl).filter(|_| !ctl.contains(v)) {
                ctl.extend(more);
                grew = true;
            }
        }
        for l in &lines {
            let Some(v) = defines(&l.ins).filter(|v| !ctl.contains(*v)) else {
                continue;
            };
            let rhs = l.ins.split_once(" = ").map_or("", |x| x.1);
            let op = rhs.split_whitespace().next().unwrap_or_default();
            let ops = locals(rhs);
            let derived = matches!(op, "add" | "sub" | "icmp" | "zext")
                && !ops.is_empty()
                && ops.iter().all(|x| ctl.contains(&x.2));
            if derived {
                ctl.insert(v.to_string());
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
    let term = bs[ti].1.last().map(|l| l.n).unwrap_or_default();
    // run the loop on its constants, one path per iteration
    let mut iterations = Vec::new();
    let mut paths: Vec<Vec<Line>> = Vec::new();
    loop {
        let (mut k, mut seen, mut path) = (hi, HashSet::new(), Vec::new());
        let taken = loop {
            if !seen.insert(k) {
                return Err((
                    term,
                    "a block of the loop met twice in one iteration".into(),
                ));
            }
            let body = &bs[k].1;
            for l in &body[..body.len() - 1] {
                let Some(v) = defines(&l.ins).filter(|v| ctl.contains(*v)) else {
                    continue;
                };
                if phi(&l.ins).is_none() {
                    let r = evaluate(&l.ins, &vals).map_err(|e| (l.n, e))?;
                    vals.insert(v.to_string(), r);
                }
            }
            path.extend(control_free(&body[..body.len() - 1], &ctl));
            let (cond, s) = succ(&bs[k]).unwrap_or_default();
            let next = match cond {
                None => s[0].clone(),
                Some(cv) => {
                    let b = vals.get(&cv).map(|x| x.0 == 1);
                    let b = b.ok_or((term, "a branch condition".to_string()))?;
                    if k == ti {
                        break b;
                    }
                    s[usize::from(!b)].clone()
                }
            };
            k = at(&next).unwrap_or_default();
        };
        iterations.push(vals.clone());
        paths.push(path);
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
    if let Some(l) = lines.iter().find(|l| l.ins.contains("%\"")) {
        return Err((l.n, "a quoted name in the loop".into()));
    }
    let own: HashSet<String> = lines
        .iter()
        .filter_map(|l| defines(&l.ins).map(str::to_string))
        .collect();
    let mut taken: HashSet<String> = locals(head).into_iter().map(|x| x.2).collect();
    taken.extend(bs.iter().map(|b| b.0.clone()));
    for l in bs.iter().flat_map(|b| &b.1) {
        taken.extend(locals(&l.ins).into_iter().map(|x| x.2));
    }
    for v in own
        .iter()
        .filter(|v| !ctl.contains(*v) && !data.contains_key(*v))
    {
        let clash = (1..iterations.len())
            .map(|j| copy_name(v, j))
            .find(|u| taken.contains(u));
        if let Some(u) = clash {
            return Err((term, format!("the copy's name `%{u}` is taken")));
        }
    }
    Ok(Some(Plan {
        entry: ei,
        blocks: region,
        exit: xi,
        ctl,
        own,
        data,
        iterations,
        paths,
    }))
}
