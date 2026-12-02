//! Loop rewriting for [`crate::clang_bound`] (#910): a preheader of the
//! loop's own, carried values selected in the latch while the counter is
//! below the run-time bound, the exit compare reading the clamp constant,
//! and the loop body's poison flags dropped.

use crate::clang_bound::Plan;
use crate::clang_fold::{Block, Line, is_phi, parse_phi};
use crate::clang_fold_loop::NaturalLoop;
use crate::trip_fold::{defines, locals};
use std::collections::{HashMap, HashSet};

/// Poison flags dropped from the loop body, by the opcodes that carry them.
const FLAGS: [(&str, &[&str]); 11] = [
    ("add", &["nuw", "nsw"]),
    ("sub", &["nuw", "nsw"]),
    ("mul", &["nuw", "nsw"]),
    ("shl", &["nuw", "nsw"]),
    ("trunc", &["nuw", "nsw"]),
    ("lshr", &["exact"]),
    ("ashr", &["exact"]),
    ("udiv", &["exact"]),
    ("sdiv", &["exact"]),
    ("or", &["disjoint"]),
    ("zext", &["nneg"]),
];

/// `ins` with the poison flags of [`FLAGS`] after its opcode dropped.
fn strip_flags(ins: &str) -> String {
    let Some((lhs, rhs)) = ins.split_once(" = ") else {
        return ins.to_string();
    };
    let mut toks = rhs.split(' ');
    let Some(op) = toks.next() else {
        return ins.to_string();
    };
    let drop: &[&str] = match FLAGS.iter().find(|(o, _)| *o == op) {
        Some((_, f)) => f,
        None if op == "icmp" => &["samesign"],
        None => return ins.to_string(),
    };
    let rest: Vec<&str> = toks.collect();
    let keep = rest.iter().position(|t| !drop.contains(t)).unwrap_or(0);
    let mut out = format!("{lhs} = {op}");
    for t in &rest[keep..] {
        out.push(' ');
        out.push_str(t);
    }
    out
}

pub(crate) fn fresh_prefix(head: &str, bs: &[Block], round: &mut usize) -> String {
    let mut taken: HashSet<String> = locals(head).into_iter().map(|x| x.2).collect();
    for b in bs {
        taken.insert(b.label.clone());
        for l in &b.body {
            taken.extend(locals(&l.ins).into_iter().map(|x| x.2));
        }
    }
    loop {
        let cand = format!("b{}_", *round);
        *round += 1;
        if !taken.iter().any(|t| t.starts_with(&cand)) {
            return cand;
        }
    }
}

/// Replace each local `%v` of `s` named in `map` by its value.
fn rename(s: &str, map: &HashMap<String, String>) -> String {
    let (mut out, mut last) = (String::new(), 0);
    for (start, end, v) in locals(s) {
        out.push_str(&s[last..start]);
        match map.get(&v) {
            Some(r) => out.push_str(r),
            None => out.push_str(&s[start..end]),
        }
        last = end;
    }
    out.push_str(&s[last..]);
    out
}

/// Rewrite loop `lp` headed by `bs[hi]` by `plan` (module doc), naming new
/// labels and values with `prefix`.
pub(crate) fn apply(bs: &mut Vec<Block>, hi: usize, lp: &NaturalLoop, plan: &Plan, prefix: &str) {
    let pre = format!("{prefix}pre");
    let act = format!("%{prefix}act");
    let e_lbl = bs[lp.entry].label.clone();
    let h_lbl = bs[hi].label.clone();
    let t_lbl = bs[lp.latch].label.clone();
    let ctl_line = (plan.cond_at.0, plan.cond_at.1);
    let counter_next = bs[hi]
        .body
        .iter()
        .find_map(|l| parse_phi(&l.ins).filter(|p| p.0 == plan.counter))
        .and_then(|p| p.2.into_iter().find(|(_, f)| *f == t_lbl))
        .map(|(v, _)| v)
        .unwrap_or_default();
    // Out-of-loop reads of carried values take the selected values.
    let mut sel: HashMap<String, String> = HashMap::new();
    for (phi, _, back) in &plan.carried {
        if let Some(v) = back.strip_prefix('%') {
            sel.entry(v.to_string())
                .or_insert_with(|| format!("%{prefix}s{phi}"));
        }
    }
    let shared_cond = bs.iter().enumerate().any(|(bi, b)| {
        b.body.iter().enumerate().any(|(li, l)| {
            let is_def = (bi, li) == ctl_line;
            let is_latch_term = bi == lp.latch && li + 1 == b.body.len();
            !is_def && !is_latch_term && locals(&l.ins).into_iter().any(|(_, _, v)| v == lp.cond)
        })
    });
    for (bi, b) in bs.iter_mut().enumerate() {
        if lp.in_loop.contains(&bi) {
            for (li, l) in b.body.iter_mut().enumerate() {
                let ctl = (!shared_cond && (bi, li) == ctl_line)
                    || defines(&l.ins).is_some_and(|v| format!("%{v}") == counter_next)
                    || l.ins.contains(" = getelementptr ");
                if !ctl && !is_phi(&l.ins) {
                    l.ins = strip_flags(&l.ins);
                }
            }
        } else {
            for l in &mut b.body {
                l.ins = rename(&l.ins, &sel);
            }
        }
    }
    // The entry branches to a preheader of its own.
    if let Some(term) = bs[lp.entry].body.last_mut() {
        let rest = term.ins.strip_prefix("br ").unwrap_or_default();
        let parts: Vec<String> = crate::parse::parts(rest)
            .into_iter()
            .map(|p| match p.strip_prefix("label %") {
                Some(l) if l == h_lbl => format!("label %{pre}"),
                _ => p.to_string(),
            })
            .collect();
        term.ins = format!("br {}", parts.join(", "));
    }
    // Header phis: entry edges from the preheader, carried back edges selected.
    for l in &mut bs[hi].body {
        let Some((dst, ty, edges)) = parse_phi(&l.ins) else {
            continue;
        };
        let is_carried = dst != plan.counter;
        let entries: Vec<String> = edges
            .into_iter()
            .map(|(v, f)| {
                if f == e_lbl {
                    format!("[ {v}, %{pre} ]")
                } else if f == t_lbl && is_carried {
                    format!("[ %{prefix}s{dst}, %{f} ]")
                } else {
                    format!("[ {v}, %{f} ]")
                }
            })
            .collect();
        l.ins = format!("%{dst} = phi {ty} {}", entries.join(", "));
    }
    // The exit compare reads `CAP`; when data users share the original `icmp`,
    // keep the original intact and emit a fresh latch compare for the branch.
    let cap_map = HashMap::from([(plan.bound.clone(), plan.cap.to_string())]);
    let fresh_cmp = if shared_cond {
        let orig = bs[plan.cond_at.0].body[plan.cond_at.1].ins.clone();
        let cmp = format!("%{prefix}cmp");
        let ins = match orig.split_once(" = ") {
            Some((_, rhs)) => format!("{cmp} = {}", rename(rhs, &cap_map)),
            None => orig,
        };
        Some((cmp, ins))
    } else {
        let cond = &mut bs[plan.cond_at.0].body[plan.cond_at.1];
        cond.ins = match cond.ins.split_once(" = ") {
            Some((lhs, rhs)) => format!("{lhs} = {}", rename(rhs, &cap_map)),
            None => cond.ins.clone(),
        };
        None
    };
    // The latch selects each carried value while the counter is below `%B`.
    let latch = &mut bs[lp.latch];
    let mut term = latch.body.pop().expect("latch has a terminator");
    if let Some((cmp, ins)) = fresh_cmp {
        let cond_map = HashMap::from([(lp.cond.clone(), cmp)]);
        term.ins = rename(&term.ins, &cond_map);
        latch.body.push(Line { n: term.n, ins });
    }
    latch.body.push(Line {
        n: term.n,
        ins: format!(
            "{act} = icmp ugt {} %{}, %{}",
            plan.ty, plan.bound, plan.counter
        ),
    });
    for (phi, ty, back) in &plan.carried {
        latch.body.push(Line {
            n: term.n,
            ins: format!("%{prefix}s{phi} = select i1 {act}, {ty} {back}, {ty} %{phi}"),
        });
    }
    latch.body.push(term);
    let at = bs[lp.entry].body.last().map_or(bs[hi].line, |l| l.n);
    bs.insert(
        hi,
        Block {
            label: pre,
            line: at,
            body: vec![Line {
                n: at,
                ins: format!("br label %{h_lbl}"),
            }],
        },
    );
}

#[cfg(test)]
mod tests {
    use super::strip_flags;

    #[test]
    fn poison_flags_drop_after_the_opcode_only() {
        assert_eq!(
            strip_flags("%20 = add nuw nsw i32 %16, %19"),
            "%20 = add i32 %16, %19"
        );
        assert_eq!(
            strip_flags("%6 = shl nuw i32 %5, 16"),
            "%6 = shl i32 %5, 16"
        );
        assert_eq!(
            strip_flags("%7 = or disjoint i32 %6, %4"),
            "%7 = or i32 %6, %4"
        );
        assert_eq!(
            strip_flags("%9 = icmp samesign ult i32 %8, 7"),
            "%9 = icmp ult i32 %8, 7"
        );
        assert_eq!(strip_flags("%3 = xor i32 %1, %2"), "%3 = xor i32 %1, %2");
        assert_eq!(
            strip_flags("%4 = load i32, ptr %3, align 4"),
            "%4 = load i32, ptr %3, align 4"
        );
    }
}
