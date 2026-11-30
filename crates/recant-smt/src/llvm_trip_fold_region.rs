//! The checker's fold of a loop of several blocks with a constant trip
//! count (#998), written apart from the lifter's (recant-lift
//! `trip_fold_region`): `poly1305::mul_mod`'s `for i in 0..5`, whose
//! unrolled inner loop branches on `i + j < 5` into one arm per term.
//!
//! **Which loops** (anything else is `Ok(None)`, read as before): a header
//! `H` entered from outside by one block `E` ending `br label %H`; one
//! latch `T` other than `H`, ending `br i1 %c` to `H` and to an exit `X`;
//! the loop's blocks, those `H` reaches before `H` or `X` again, two or
//! more, each ending `br`, none of them but `T` branching to `H` or `X`,
//! and none entered from outside but `H`; `X` entered by `T` alone, with
//! no `phi`; `phi`s in `H` only; a local array named in the loop. The
//! control is every condition's closure (as the one-block fold's: an
//! operand, and a `phi`'s value from `T`), each `phi` of `H` whose closure
//! reads only constants, and each `add`, `sub`, `icmp` or `zext` of the
//! loop reading only control (the term index `i + j`).
//!
//! **The fold.** Iteration `j` runs from `H` along the arms its control's
//! constants choose, through each block once, to `T`; its copy is the
//! lines of those blocks that are neither phis, control nor terminators,
//! in order, read as `crate::llvm_trip_fold_text` reads copy `j`. An arm
//! iteration `j` does not run runs in no run of iteration `j` (the control
//! reads no input), and only `H` has phis, so no later line reads its
//! values: dropping it changes no run.

use crate::llvm_ir::{Arg, Term};
use crate::llvm_line::{Line, line_with};
use crate::llvm_trip_fold::{MAX_TRIPS, copy_name, defined, edges, is_phi, names};
use crate::llvm_trip_fold_eval::eval;
use crate::llvm_trip_fold_text::{Blk, Fold, Ln, copied};
use std::collections::{HashMap, HashSet, VecDeque};

/// A block's exit: its condition (none for `br label`) and its targets.
type Exit = (Option<String>, Vec<String>);

/// The exit of block `b`, `None` for a terminator other than `br`.
fn exit_of(b: &Blk, allow_64: bool) -> Option<Exit> {
    match line_with(&b.lines.last()?.text, allow_64).ok()? {
        Line::Term(Term::Br(t)) => Some((None, vec![t])),
        Line::Term(Term::CondBr(Arg::Local(c), t, f)) => Some((Some(c), vec![t, f])),
        _ => None,
    }
}

/// Block `h` of `bs` as the header of a loop of the module documentation:
/// its fold, `Ok(None)` when it is none, `Err` when the fold refuses it.
pub(crate) fn plan(
    head: &str,
    bs: &[Blk],
    h: usize,
    allow_64: bool,
) -> Result<Option<Fold>, String> {
    let exits: Vec<Option<Exit>> = bs.iter().map(|b| exit_of(b, allow_64)).collect();
    let header = bs[h].label.as_str();
    let to = |k: usize, l: &str| {
        exits[k]
            .as_ref()
            .is_some_and(|e| e.1.iter().any(|t| t == l))
    };
    let index = |l: &str| bs.iter().position(|b| b.label == l);
    let latches: Vec<usize> = (0..bs.len())
        .filter(|&k| k != h && to(k, header) && exits[k].as_ref().is_some_and(|e| e.0.is_some()))
        .collect();
    let [t] = latches[..] else {
        return Ok(None);
    };
    let Some((Some(_), targets)) = exits[t].clone() else {
        return Ok(None);
    };
    if (targets[0] == header) == (targets[1] == header) {
        return Ok(None);
    }
    let back = targets[0] == header;
    let exit = targets[usize::from(back)].clone();
    let Some(x) = index(&exit) else {
        return Ok(None);
    };
    let mut blocks: Vec<usize> = vec![h];
    let mut queue = VecDeque::from([h]);
    while let Some(k) = queue.pop_front() {
        let Some((_, ts)) = &exits[k] else {
            return Ok(None);
        };
        for l in ts.iter().filter(|l| *l != header && **l != exit) {
            let Some(n) = index(l) else { return Ok(None) };
            if !blocks.contains(&n) {
                blocks.push(n);
                queue.push_back(n);
            }
        }
    }
    blocks.sort_unstable();
    let outer: Vec<usize> = (0..bs.len()).filter(|k| !blocks.contains(k)).collect();
    let into_h: Vec<usize> = outer.iter().copied().filter(|&k| to(k, header)).collect();
    let [e] = into_h[..] else {
        return Ok(None);
    };
    let side_door = outer
        .iter()
        .any(|&k| blocks.iter().any(|&b| b != h && to(k, &bs[b].label)));
    let stray = blocks
        .iter()
        .any(|&k| k != t && (to(k, header) || to(k, &exit)));
    let inner_phi = blocks
        .iter()
        .any(|&k| k != h && bs[k].lines.iter().any(|l| is_phi(&l.text)));
    let entered_x = (0..bs.len()).filter(|&k| to(k, &exit)).count();
    let only_br = bs[e]
        .lines
        .last()
        .is_some_and(|l| l.text == format!("br label %{header}"));
    let x_phi = bs[x].lines.iter().any(|l| is_phi(&l.text));
    if blocks.len() < 2 || !blocks.contains(&t) || side_door || stray || inner_phi {
        return Ok(None);
    }
    if !only_br || entered_x != 1 || x_phi || x == e {
        return Ok(None);
    }
    let lines: Vec<&Ln> = blocks.iter().flat_map(|&k| &bs[k].lines).collect();
    let arrays: HashSet<&str> = bs
        .iter()
        .flat_map(|b| &b.lines)
        .filter(|l| {
            l.text
                .split_once(" = ")
                .is_some_and(|(_, r)| r.starts_with("alloca "))
        })
        .filter_map(|l| defined(&l.text))
        .collect();
    if !lines
        .iter()
        .any(|l| names(&l.text).iter().any(|n| arrays.contains(n.2)))
    {
        return Ok(None);
    }
    // the control (the module documentation)
    let texts: HashMap<&str, &Ln> = lines
        .iter()
        .filter_map(|l| Some((defined(&l.text)?, *l)))
        .collect();
    let latch = bs[t].label.as_str();
    let reads = |v: &str| -> Option<HashSet<String>> {
        let (mut out, mut todo) = (HashSet::new(), vec![v.to_string()]);
        while let Some(v) = todo.pop() {
            if !out.insert(v.clone()) {
                continue;
            }
            let l = texts.get(v.as_str())?;
            if is_phi(&l.text) {
                for (a, from) in edges(&l.text) {
                    match a.strip_prefix('%') {
                        Some(n) if from == latch => todo.push(n.to_string()),
                        None if a != "poison" && a != "undef" => {}
                        _ => return None,
                    }
                }
                continue;
            }
            let rest = l.text.split_once(" = ").map_or("", |(_, r)| r);
            if rest.contains("poison") || rest.contains("undef") {
                return None;
            }
            todo.extend(names(rest).into_iter().map(|n| n.2.to_string()));
        }
        Some(out)
    };
    let mut ctl: HashSet<String> = HashSet::new();
    for k in &blocks {
        if let Some((Some(cond), _)) = &exits[*k] {
            let Some(set) = reads(cond) else {
                return Ok(None);
            };
            ctl.extend(set);
        }
    }
    let entry = bs[e].label.as_str();
    let mut sides: Vec<(&Ln, String, String, String)> = Vec::new();
    for l in bs[h].lines.iter().filter(|l| is_phi(&l.text)) {
        let es = edges(&l.text);
        let outside: Vec<_> = es.iter().filter(|x| x.1 == entry).collect();
        let around: Vec<_> = es.iter().filter(|x| x.1 == latch).collect();
        let ([o], [i], 2) = (&outside[..], &around[..], es.len()) else {
            return Err(format!(
                "line {}: a `phi` of the loop with other than one edge from the entry block and one from the latch",
                l.n
            ));
        };
        let v = defined(&l.text).unwrap_or_default().to_string();
        sides.push((l, v, o.0.clone(), i.0.clone()));
    }
    for (_, v, ..) in &sides {
        if let Some(set) = reads(v) {
            ctl.extend(set);
        }
    }
    loop {
        let more: Vec<String> = lines
            .iter()
            .filter_map(|l| {
                let v = defined(&l.text).filter(|v| !ctl.contains(*v))?;
                let rest = l.text.split_once(" = ")?.1;
                let op = rest.split(' ').next()?;
                let ns = names(rest);
                let pure = ["add", "sub", "icmp", "zext"].contains(&op)
                    && !ns.is_empty()
                    && ns.iter().all(|n| ctl.contains(n.2));
                pure.then(|| v.to_string())
            })
            .collect();
        if more.is_empty() {
            break;
        }
        ctl.extend(more);
    }
    let (mut data, mut env, mut next) = (HashMap::new(), HashMap::new(), Vec::new());
    for (l, v, o, i) in sides {
        if !ctl.contains(&v) {
            data.insert(v, (o, i));
            continue;
        }
        let Some(Line::Phi(p)) = line_with(&l.text, true).ok() else {
            return Err(format!("line {}: a `phi` the fold does not read", l.n));
        };
        let from = |want: &str| p.incoming.iter().find(|x| x.1 == want).map(|x| x.0.clone());
        let Some(Arg::Int(k)) = from(entry) else {
            return Err(format!(
                "line {}: a `phi` value from outside that is not a constant",
                l.n
            ));
        };
        env.insert(v.clone(), (k, p.width));
        next.push((v, from(latch).unwrap_or(Arg::Int(0))));
    }
    let term = bs[t].lines.last().map_or(0, |l| l.n);
    let at = |n: usize, why: &str| format!("line {n}: {why}");
    let (mut copies, mut runs) = (Vec::new(), Vec::new());
    loop {
        let (mut k, mut met, mut run) = (h, HashSet::new(), Vec::new());
        let goes_on = loop {
            if !met.insert(k) {
                return Err(at(term, "a block of the loop met twice in one iteration"));
            }
            let body = &bs[k].lines[..bs[k].lines.len() - 1];
            for l in body {
                let Some(name) = defined(&l.text).filter(|v| ctl.contains(*v) && !is_phi(&l.text))
                else {
                    continue;
                };
                let Some(Line::Ins(i)) = line_with(&l.text, allow_64).ok() else {
                    return Err(at(
                        l.n,
                        "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)",
                    ));
                };
                let ops = |a: &Arg| match a {
                    Arg::Int(k) => Some(*k),
                    Arg::Local(n) => env.get(n).map(|v: &(u64, u32)| v.0),
                    _ => None,
                };
                let v = eval(&i.kind, i.width, &ops).map_err(|e| at(l.n, &e))?;
                env.insert(name.to_string(), (v, i.width));
            }
            run.extend(copied(body, &ctl));
            let Some((cond, ts)) = &exits[k] else {
                return Err(at(term, "a block of the loop with no branch"));
            };
            let taken = match cond {
                None => &ts[0],
                Some(cv) => {
                    let b = env.get(cv).ok_or(at(term, "a branch condition"))?.0 == 1;
                    if k == t {
                        break b == back;
                    }
                    &ts[usize::from(!b)]
                }
            };
            k = index(taken).unwrap_or(h);
        };
        copies.push(env.clone());
        runs.push(run);
        if !goes_on {
            break;
        }
        if copies.len() == MAX_TRIPS {
            return Err(at(
                term,
                &format!("a constant trip count above {MAX_TRIPS}"),
            ));
        }
        let mut new = HashMap::new();
        for (p, a) in &next {
            let v = match a {
                Arg::Int(k) => Some(*k),
                Arg::Local(n) => env.get(n).map(|v| v.0),
                _ => None,
            };
            let v = v.ok_or(at(term, "a back-edge value that is not a constant"))?;
            new.insert(p.clone(), (v, env[p].1));
        }
        env = new;
    }
    if let Some(l) = lines.iter().find(|l| l.text.contains("%\"")) {
        return Err(at(l.n, "a quoted name in the loop"));
    }
    let mut had: HashSet<&str> = names(head).into_iter().map(|x| x.2).collect();
    had.extend(bs.iter().map(|b| b.label.as_str()));
    had.extend(
        bs.iter()
            .flat_map(|b| &b.lines)
            .flat_map(|l| names(&l.text))
            .map(|x| x.2),
    );
    let mine: HashSet<String> = lines
        .iter()
        .filter_map(|l| defined(&l.text))
        .map(String::from)
        .collect();
    for v in mine
        .iter()
        .filter(|v| !ctl.contains(*v) && !data.contains_key(*v))
    {
        if let Some(u) = (1..copies.len())
            .map(|j| copy_name(v, j))
            .find(|u| had.contains(u.as_str()))
        {
            return Err(at(term, &format!("the copy's name `%{u}` is taken")));
        }
    }
    Ok(Some(Fold {
        e,
        blocks,
        x,
        ctl,
        data,
        mine,
        copies,
        runs,
    }))
}
