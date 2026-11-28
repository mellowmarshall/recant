//! Input-bounded loops over `[static restrict CAP]` arrays for the clang front
//! (`crate::clang`, #910, #51, #53).
//!
//! At `-O1`, clang turns `n = len < CAP ? len : CAP; for (i = 0; i < n; i++)`
//! and `for (i = 0; i < len && i < CAP; i++)` into one shape: a bound
//! `%B = call @llvm.umin(%n, CAP)`, an entry guard `icmp eq %n, 0` that skips
//! the loop, and a rotated loop whose counter `i` starts at 0, steps by 1 and
//! leaves at `icmp eq i + 1, %B`. The data memory has a fixed size, so this
//! pass reuses the static-capacity design of rustc's slices
//! (`crate::slice`, `crate::trips` `SliceLen`): the clamp constant is the
//! capacity, it must not exceed the `dereferenceable` size of any array the
//! counter indexes, and only reads are taken (a store into the run-time
//! prefix is refused by name, as for `&mut [T]`).
//!
//! The loop is rewritten into a loop of exactly `CAP` passes whose carried
//! values hold once the counter reaches `%B`: in the latch, each carried
//! header value `v` becomes `select (%B > i), v_next, v`, and the exit compare
//! reads `CAP` in place of `%B`. On entry the guard gives `%n != 0`, so
//! `1 <= %B <= CAP` and passes `0 .. %B` compute what clang's loop computes;
//! passes `%B .. CAP` read array elements below `CAP` (inside the
//! `dereferenceable` array) and change nothing the function returns. The
//! caller places all `CAP` elements (copy-in placement, as for rustc's
//! slices); elements past `%n` never reach a result. Poison flags of the loop
//! body (`nuw`, `nsw`, `exact`, `disjoint`, `nneg`, `samesign`) are dropped, a
//! refinement, so passes past `%B` define every value; a division by a
//! run-time value is refused there. `crate::clang_fold` then unrolls the
//! constant-trip loop into constant-offset accesses.
//!
//! Each loop that compares a counter with a run-time value and indexes a
//! pointer parameter is this pass's: any other shape is refused by name: a
//! bound not clamped to a constant (`a run-time index into an array`), a
//! clamp above the array's capacity, a counter that can wrap (narrower than
//! the bound, starting other than at 0, or stepping other than by 1), an
//! exit compare other than `eq`, no entry guard, a store, a pointer phi, or a
//! loop value read after the loop that is not a carried value.

use crate::clang_bound_emit::{apply, fresh_prefix};
use crate::clang_bound_read::{elem_bytes, gep, icmp, opcode, param_bytes, parse_blocks, umin};
use crate::clang_fold::{Block, parse_phi};
use crate::clang_fold_loop::{NaturalLoop, natural_loop};
use crate::trip_fold::{defines, locals};
use crate::trip_fold_eval::width;
use std::collections::{HashMap, HashSet};

type Refusal = (usize, String);

/// A loop bounded by a clamped run-time value, ready to rewrite.
pub(crate) struct Plan {
    /// The counter phi (without `%`).
    pub(crate) counter: String,
    /// The counter's type (`iW`).
    pub(crate) ty: String,
    /// The clamped bound `%B` (without `%`).
    pub(crate) bound: String,
    /// The clamp constant `CAP`.
    pub(crate) cap: u64,
    /// `(block, line)` of the exit compare.
    pub(crate) cond_at: (usize, usize),
    /// The carried header phis: `(phi, type, back-edge value)`.
    pub(crate) carried: Vec<(String, String, String)>,
}

/// Rewrite every loop of the function body `rows` (`define` line `head`)
/// bounded by a clamped run-time value into a constant-trip loop of `CAP`
/// predicated passes (module doc), or refuse it by name.
pub(crate) fn predicate(head: &str, rows: &mut Vec<(usize, String)>) -> Result<(), Refusal> {
    let Some(mut bs) = parse_blocks(rows) else {
        return Ok(());
    };
    let params = param_bytes(head);
    let mut round = 0usize;
    let mut any = false;
    'next: loop {
        for hi in 1..bs.len() {
            let Some(lp) = natural_loop(&bs, hi) else {
                continue;
            };
            if let Some(plan) = analyze(&params, &bs, hi, &lp)? {
                let prefix = fresh_prefix(head, &bs, &mut round);
                apply(&mut bs, hi, &lp, &plan, &prefix);
                any = true;
                continue 'next;
            }
        }
        break;
    }
    if any {
        let mut out = Vec::new();
        for b in bs {
            out.push((b.line, format!("{}:", b.label)));
            for l in b.body {
                out.push((l.n, format!("  {}", l.ins)));
            }
        }
        *rows = out;
    }
    Ok(())
}

/// The plan for the loop `lp` headed by `bs[hi]`: `Ok(None)` when its exit
/// compare reads no run-time value or it indexes no pointer parameter (not
/// this pass's loop), `Err` when it is this pass's and not the clamped form.
fn analyze(
    params: &HashMap<String, Option<u64>>,
    bs: &[Block],
    hi: usize,
    lp: &NaturalLoop,
) -> Result<Option<Plan>, Refusal> {
    let mut defs: HashMap<&str, (usize, usize)> = HashMap::new();
    for (bi, b) in bs.iter().enumerate() {
        for (li, l) in b.body.iter().enumerate() {
            if let Some(v) = defines(&l.ins) {
                defs.insert(v, (bi, li));
            }
        }
    }
    let inside = |v: &str| defs.get(v).is_some_and(|(b, _)| lp.in_loop.contains(b));
    let line = |v: &str| defs.get(v).map(|&(b, l)| &bs[b].body[l]);
    let Some(&cond_at) = defs.get(lp.cond.as_str()) else {
        return Ok(None);
    };
    let cond_line = &bs[cond_at.0].body[cond_at.1];
    let Some((pred, ty, a, b)) = cond_line.ins.split_once(" = ").and_then(|(_, r)| icmp(r)) else {
        return Ok(None);
    };
    let run_time = |o: &str| o.strip_prefix('%').is_some_and(|v| !inside(v));
    let (x, bound) = match (a.strip_prefix('%'), b.strip_prefix('%')) {
        (Some(va), _) if inside(va) && run_time(b) => (va, &b[1..]),
        (_, Some(vb)) if inside(vb) && run_time(a) => (vb, &a[1..]),
        _ => return Ok(None),
    };
    // The loop must index a pointer parameter: the `[static restrict CAP]` arrays.
    let mut geps = Vec::new();
    let mut load_line = None;
    for &bi in sorted(&lp.in_loop).iter() {
        for l in &bs[bi].body {
            let Some((v, rhs)) = l.ins.split_once(" = ") else {
                continue;
            };
            if let Some((base, ety, idx)) = gep(rhs)
                && params.contains_key(base)
            {
                geps.push((v.trim_start_matches('%').to_string(), base, ety, idx, l.n));
            }
            if load_line.is_none()
                && rhs.starts_with("load ")
                && geps.iter().any(|g| rhs.contains(&format!("ptr %{},", g.0)))
            {
                load_line = Some(l.n);
            }
        }
    }
    if geps.is_empty() {
        return Ok(None);
    }
    let load_line = load_line.unwrap_or(geps[0].4);

    // The counter: `x = add iW %i, 1`, `%i = phi [ 0, entry ], [ x, latch ]`.
    let x_line = line(x).expect("in-loop value has a definition");
    let (op, rest) = opcode(&x_line.ins).unwrap_or_default();
    if op == "zext" {
        let from = rest.split_whitespace().next().unwrap_or("?");
        let src = rest
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.strip_prefix('%'))
            .unwrap_or(x);
        let phi = line(src)
            .and_then(|l| opcode(&l.ins))
            .and_then(|(_, r)| locals(r).into_iter().next())
            .map_or(src.to_string(), |t| t.2);
        return Err((
            x_line.n,
            format!(
                "clang C: loop counter `%{phi}` is `{from}`, narrower than the `{ty}` bound `%{bound}`: it can wrap before it reaches the bound"
            ),
        ));
    }
    let step = if op == "add" {
        let operands: Vec<&str> = rest
            .split_whitespace()
            .filter(|t| !matches!(*t, "nuw" | "nsw"))
            .collect();
        match operands.as_slice() {
            [t, c, k] if *t == ty => {
                let c = c.trim_end_matches(',');
                match (c.strip_prefix('%'), k.parse::<i64>()) {
                    (Some(c), Ok(k)) => Some((c.to_string(), k)),
                    _ => None,
                }
            }
            _ => None,
        }
    } else {
        None
    };
    let Some((counter, k)) = step else {
        return Err((
            cond_line.n,
            format!(
                "clang C: the exit compare of a loop bounded by run-time `%{bound}` reads `%{x}`, not a counter `i + 1`"
            ),
        ));
    };
    let counter_phi = line(&counter)
        .filter(|_| defs[counter.as_str()].0 == hi)
        .and_then(|l| parse_phi(&l.ins));
    let Some((_, phi_ty, edges)) = counter_phi else {
        return Err((
            x_line.n,
            format!(
                "clang C: `%{counter}` steps the exit compare of a loop bounded by run-time `%{bound}` and is not a header phi"
            ),
        ));
    };
    if k != 1 {
        return Err((
            x_line.n,
            format!(
                "clang C: loop counter `%{counter}` steps by {k}, not 1: it can step past the bound `%{bound}` and wrap"
            ),
        ));
    }
    let (e_lbl, t_lbl) = (&bs[lp.entry].label, &bs[lp.latch].label);
    let start = edges
        .iter()
        .find(|(_, f)| f == e_lbl)
        .map(|(v, _)| v.as_str());
    let back = edges
        .iter()
        .find(|(_, f)| f == t_lbl)
        .map(|(v, _)| v.as_str());
    if phi_ty != ty || back != Some(&format!("%{x}")) {
        return Err((
            x_line.n,
            format!("clang C: loop counter `%{counter}` is not `{ty}` stepped by `%{x}`"),
        ));
    }
    if start != Some("0") {
        return Err((
            x_line.n,
            format!(
                "clang C: loop counter `%{counter}` starts at `{}`, not 0: it can start past the bound `%{bound}` and wrap",
                start.unwrap_or("?")
            ),
        ));
    }
    if !matches!((pred, lp.back), ("eq", false) | ("ne", true)) {
        return Err((
            cond_line.n,
            format!(
                "clang C: the exit compare `{pred}` of loop counter `%{counter}` against run-time `%{bound}` is not `eq` (a counter from 0 by 1 to a clamped bound)"
            ),
        ));
    }

    // The bound: `%B = umin(%n, CAP)`, outside the loop.
    let Some((cap, n, b_n)) = line(bound).and_then(|l| umin(&l.ins, ty).map(|(c, n)| (c, n, l.n)))
    else {
        return Err((
            load_line,
            format!(
                "clang C: a run-time index into an array: loop bound `%{bound}` is not clamped to a constant capacity (`n < CAP ? n : CAP` or `i < n && i < CAP`)"
            ),
        ));
    };
    if cap == 0 || cap > crate::bound::MAX_TRIPS as u64 {
        return Err((
            b_n,
            format!(
                "clang C: loop bound `%{bound}` clamped to {cap}, outside 1 to {} passes",
                crate::bound::MAX_TRIPS
            ),
        ));
    }
    for (_, base, ety, idx, gn) in &geps {
        if *idx != counter {
            continue;
        }
        let Some(eb) = elem_bytes(ety) else {
            return Err((
                *gn,
                format!("clang C: an `{ety}` element in a loop bounded by run-time `%{bound}`"),
            ));
        };
        if let Some(Some(bytes)) = params.get(*base) {
            let elems = bytes / eb;
            if cap > elems {
                return Err((
                    b_n,
                    format!(
                        "clang C: loop bound `%{bound}` clamped to {cap}, above the capacity {elems} of `%{base}` (`[static restrict {elems}]`)"
                    ),
                ));
            }
        }
    }

    // The entry guard: `br i1 (icmp eq %n|%B, 0), label %skip, label %header`.
    let guard = bs[lp.entry].body.last().and_then(|l| {
        let rest = l.ins.strip_prefix("br i1 %")?;
        let [g, t, f] = crate::parse::parts(rest)[..] else {
            return None;
        };
        let (gp, gty, ga, gb) = icmp(line(g)?.ins.split_once(" = ")?.1)?;
        let h = format!("label %{}", bs[hi].label);
        let reads = [format!("%{n}"), format!("%{bound}")];
        let zero = (reads.iter().any(|r| r == ga) && gb == "0")
            || (reads.iter().any(|r| r == gb) && ga == "0");
        (gty == ty && zero && ((gp == "eq" && f == h) || (gp == "ne" && t == h))).then_some(())
    });
    if guard.is_none() {
        let at = bs[lp.entry].body.last().map_or(0, |l| l.n);
        return Err((
            at,
            format!(
                "clang C: a loop bounded by `%{bound}` entered without the guard `%{n} != 0` (its first pass would not be below the bound)"
            ),
        ));
    }

    // The body: reads only, no division by a run-time value, no pointer phi.
    let mut carried = Vec::new();
    for &bi in sorted(&lp.in_loop).iter() {
        for l in &bs[bi].body {
            let (op, rest) = opcode(&l.ins).unwrap_or_default();
            if op == "store" || op.starts_with("atomic") || op == "cmpxchg" {
                return Err((
                    l.n,
                    format!(
                        "clang C: a store in a loop bounded by run-time `%{bound}`: only reads are taken (as rustc's `&[T]` slices)"
                    ),
                ));
            }
            if matches!(op, "udiv" | "sdiv" | "urem" | "srem")
                && rest
                    .rsplit(", ")
                    .next()
                    .is_none_or(|d| d.trim().parse::<i64>().is_err())
            {
                return Err((
                    l.n,
                    format!(
                        "clang C: a division by a run-time value in a loop bounded by run-time `%{bound}`"
                    ),
                ));
            }
            if bi == hi
                && let Some((v, pty, pe)) = parse_phi(&l.ins)
                && v != counter
            {
                if width(&pty).is_none() {
                    return Err((
                        l.n,
                        format!(
                            "clang C: a `{pty}` phi `%{v}` in a loop bounded by run-time `%{bound}`"
                        ),
                    ));
                }
                let back = pe.iter().find(|(_, f)| f == t_lbl).map(|(v, _)| v.clone());
                carried.push((v, pty, back.unwrap_or_default()));
            }
        }
    }

    // Values read after the loop: only carried back-edge values.
    for (bi, b) in bs.iter().enumerate() {
        if lp.in_loop.contains(&bi) {
            continue;
        }
        for l in &b.body {
            for (_, _, v) in locals(&l.ins) {
                if inside(&v) && !carried.iter().any(|c| c.2 == format!("%{v}")) {
                    return Err((
                        l.n,
                        format!(
                            "clang C: loop value `%{v}` read after a loop bounded by run-time `%{bound}` (only carried values are)"
                        ),
                    ));
                }
            }
        }
    }
    Ok(Some(Plan {
        counter,
        ty: ty.to_string(),
        bound: bound.to_string(),
        cap,
        cond_at,
        carried,
    }))
}

fn sorted(s: &HashSet<usize>) -> Vec<usize> {
    let mut v: Vec<usize> = s.iter().copied().collect();
    v.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use crate::clang::lift_clang;

    const REFUSED_IR: &str = include_str!("../tests/data/clang_c99/loops_refused_rv32im.ll");

    /// `valid_neighbor` of the real clang fixture with `from` replaced by `to`.
    fn mutant(from: &str, to: &str) -> String {
        let at = REFUSED_IR.find("@valid_neighbor(").expect("valid_neighbor");
        let end = at + REFUSED_IR[at..].find("\n}\n").expect("function end");
        let body = &REFUSED_IR[at..end];
        assert!(body.contains(from), "`{from}` not in valid_neighbor");
        format!(
            "{}{}{}",
            &REFUSED_IR[..at],
            body.replacen(from, to, 1),
            &REFUSED_IR[end..]
        )
    }

    fn refuses(ir: &str, want: &str) {
        let err = lift_clang(ir, "valid_neighbor")
            .expect_err("mutant must be refused")
            .to_string();
        assert!(err.contains(want), "{err}");
    }

    #[test]
    fn the_valid_neighbor_takes_a_preheader_of_its_own() {
        let r = crate::clang::rewrite(REFUSED_IR, "valid_neighbor").expect("rewrites");
        assert!(r.text().contains("%f0_7_b0_s9"), "{}", r.text());
        assert!(lift_clang(REFUSED_IR, "valid_neighbor").is_ok());
    }

    #[test]
    fn mutants_of_the_clamped_form_fail_closed_by_name() {
        refuses(
            &mutant("%4 = icmp eq i32 %1, 0", "%4 = icmp eq i32 %1, 1"),
            "entered without the guard `%1 != 0`",
        );
        refuses(
            &mutant("icmp eq i32 %13, %3", "icmp ne i32 %13, %3"),
            "the exit compare `ne` of loop counter `%8`",
        );
        refuses(
            &mutant(
                "@llvm.umin.i32(i32 %1, i32 8)",
                "@llvm.umin.i32(i32 %1, i32 0)",
            ),
            "clamped to 0, outside 1 to 64 passes",
        );
        refuses(
            &mutant(
                "@llvm.umin.i32(i32 %1, i32 8)",
                "@llvm.umin.i32(i32 %1, i32 -1)",
            ),
            "loop bound `%3` is not clamped to a constant capacity",
        );
        refuses(
            &mutant("add nuw nsw i32 %8, 1", "add nuw nsw i32 %8, 2"),
            "loop counter `%8` steps by 2, not 1",
        );
        refuses(
            &mutant("[ %12, %7 ]", "[ %11, %7 ]"),
            "loop value `%11` read after a loop bounded by run-time `%3`",
        );
        refuses(
            &mutant("%12 = add i32 %11, %9", "%12 = udiv i32 %9, %11"),
            "a division by a run-time value in a loop bounded by run-time `%3`",
        );
    }
}
