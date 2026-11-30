//! The checker's fold of one-block loops with a constant trip count (#540,
//! #722), on the function's lines before the reading. It shares no code
//! with the lifter's fold (recant-lift `trip_fold`); a Tier 1 test checks
//! that both give the same text.
//!
//! **Why.** At `-C opt-level=1` LLVM unrolls `for i in 0..16` on x86-64
//! and keeps the loop on RV32IM (`huffman::count_lengths`). The host's
//! lines read each load of `%lengths` at a constant offset, which the
//! memory reading takes as an input word, and the stores of `counts` as
//! straight-line read-modify-writes. The fold gives RV32IM's lines that
//! shape, before [`crate::llvm_mem`] reads them, so the statement and the
//! certificates are the host's. The checker's unrolling
//! ([`crate::llvm_unroll`]) works on the read function, after the memory
//! reading has made those loads run-time loads, so it cannot give that.
//! `sha256::compress` (#722) keeps two loops over its local array `%w` (48
//! and 64 trips): folded, every access of `%w` is at a constant offset,
//! which the local arrays' reading (`crate::llvm_alloca`, after the fold)
//! forwards.
//!
//! **Which loops** (anything else is read as before, `Ok(None)`),
//! narrowly: the reading folds on a 32-bit target (RV32IM) only, where
//! LLVM keeps such loops (`crate::llvm_ir`); x86-64's reading is as it
//! was. A block `L` whose terminator is `br i1 %c, label %L, label %X`
//! (either order), whose one other predecessor `E` ends `br label %L`, and
//! whose exit block `X` has `L` as its one predecessor and no `phi`; and
//! either the function is exactly the labelled `E` holding only that
//! `br`, `L` holding a `store` and `X` holding only a `ret` (#540), or `L`
//! names a local array (an `alloca` of the function, #722). `L`'s
//! *control* is the smallest set of `L`'s values that holds `%c`, each `L`
//! value an operand of a member names, and the back-edge value of each
//! member `phi`; it must read only constants and itself (each member
//! `phi`'s value from `E` a constant). Each `phi` whose own such set reads
//! only constants and itself joins the control (with that set): a counter
//! that trails the exit's (any unsupported op or post-loop read on it is
//! safely refused as control). Every other `phi` of `L` is *data*: its value
//! from `E` is any operand, its value from `L` goes into the next
//! iteration. (`arrays::refused_loop_store`, whose exit compares with a
//! parameter, is so read as before.) The loops are folded one at a time,
//! the first in block order first, until none is left.
//!
//! **Refused by name** in such a loop: a `phi` with other edges than one
//! from `E` and one from `L`; a control instruction other than
//! `add`, `sub` (flags `nuw`, `nsw`), `icmp` (with `samesign`) or `zext`
//! (with `nneg`); a flag that the constants violate (the control value
//! would be poison, and the branch on it undefined behaviour); more than
//! [`MAX_TRIPS`] iterations; a quoted name in `L`; a copy's name that the
//! function already has; a control value read after the loop.
//!
//! **The fold** (`crate::llvm_trip_fold_text`). The control is run on the
//! constants: copy `j`'s phis are the constants from outside for `j = 0`,
//! else copy `j - 1`'s back-edge values; then each control instruction in
//! block order; the loop goes on while the branch goes to `L`. With `n`
//! the count, `E`, `L` and `X` become one block under `E`'s label, in
//! `E`'s place: `E`'s lines but its `br`, the `n` copies of `L`'s
//! instructions that are neither phis nor control, in order, then `X`'s
//! lines. In copy `j` each control value is the constant it is in
//! iteration `j`; each data `phi` is its value from `E` for `j = 0`, else
//! what copy `j - 1` reads for its value from `L`; each other value `%v` of
//! `L` is `%v` for `j = 0` and `%u<j>.v` after (the lifter's convention
//! too). A later line reads each value of `L` as the last copy reads it,
//! and a `phi` that names `X` as its predecessor names `E`. This is the
//! host's shape, which the stepped store proof (`crate::lift_store_steps`)
//! reads as one block. The branches dropped are unconditional, each into a
//! block whose one predecessor it is, so dropping them changes no run. The
//! folded lines are numbered as a text of their own, from the body's first
//! line: a store defines no value, and the readers name it by its line, so
//! each copy's store needs a number of its own. A refusal of the fold
//! names the line as rustc wrote it; a later refusal of the reading names
//! the folded text's line.
//!
//! **The claim.** For every run of the function as rustc wrote it, the
//! folded function has the same run: the same loads and stores in the
//! same order, the same result. The control reads no input, so every run
//! takes the same `n` iterations, and in iteration `j` each control value
//! is the constant the fold computed (each instruction by LLVM's
//! semantics: the result cut to its width, `nuw`/`nsw`/`samesign`/`nneg`
//! refused where the constants make poison). A data `phi` in iteration `j`
//! holds what the fold substitutes for it. Every other instruction of
//! iteration `j` is copy `j`'s, with the operands it has in that
//! iteration. The exit is taken after exactly `n` iterations on every
//! run, so the folded function has no block past the last iteration: no
//! `Beyond` block is made, and none is to be proved unreachable.

use crate::llvm_ir::{Arg, Term};
use crate::llvm_line::{Line, line_with};
use crate::llvm_trip_fold_eval::eval;
use crate::llvm_trip_fold_text::{Blk, Fold, Ln};
use std::collections::{HashMap, HashSet};

/// The most iterations the fold writes out: the lifter's rule 1
/// (recant-lift `bound::MAX_TRIPS`).
pub const MAX_TRIPS: usize = 64;

/// Numbered lines of a function, after its `define` line, to its `}`.
pub type Lines = Vec<(usize, String)>;

/// The value names a line names (`%x`), in order, with their byte spans.
pub(crate) fn names(s: &str) -> Vec<(usize, usize, &str)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let start = i + 1;
            let mut e = start;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b"._$-".contains(&b[e])) {
                e += 1;
            }
            out.push((i, e, &s[start..e]));
            i = e.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// The name copy `j` of loop value `v` has: `v`, then `u<j>.v`.
pub fn copy_name(v: &str, j: usize) -> String {
    match j {
        0 => v.to_string(),
        _ => format!("u{j}.{v}"),
    }
}

/// The blocks of `lines`, or `None` where a line's tail is not
/// attachments (the reading refuses it then) or a line comes before the
/// first label.
fn blocks(lines: &[(usize, String)]) -> Option<Vec<Blk>> {
    let mut out: Vec<Blk> = Vec::new();
    for (n, raw) in lines {
        let text = crate::llvm_tail::text(raw).ok()?.trim().to_string();
        if text.is_empty() || text == "}" {
            continue;
        }
        if !raw.starts_with(' ') {
            let label = text.strip_suffix(':')?.to_string();
            out.push(Blk {
                label,
                lines: Vec::new(),
            });
            continue;
        }
        let raw = raw.clone();
        out.last_mut()?.lines.push(Ln { n: *n, raw, text });
    }
    Some(out)
}

/// `lines` with the loops of the module documentation folded; `Ok(None)`
/// when no loop is of its shape; `Err` (a line and why) when one is and
/// the fold refuses it.
pub fn fold(
    head: &str,
    lines: &[(usize, String)],
    allow_64: bool,
) -> Result<Option<Lines>, String> {
    let Some(mut bs) = blocks(lines) else {
        return Ok(None);
    };
    let mut folded = false;
    let any = |bs: &[Blk], k: usize| match plan(head, bs, k, allow_64) {
        Ok(None) => crate::llvm_trip_fold_region::plan(head, bs, k, allow_64),
        other => other,
    };
    while let Some(f) = (0..bs.len()).find_map(|k| any(&bs, k).transpose()) {
        bs = crate::llvm_trip_fold_text::merge(bs, &f?)?;
        folded = true;
    }
    let from = lines.first().map_or(1, |l| l.0);
    Ok(folded.then(|| crate::llvm_trip_fold_text::lines(&bs, from)))
}

/// The value line `text` defines (`%v = ...`), if any.
pub(crate) fn defined(text: &str) -> Option<&str> {
    let (v, _) = text.split_once(" = ")?;
    v.trim().strip_prefix('%')
}

/// Is `text` a `phi`?
pub(crate) fn is_phi(text: &str) -> bool {
    text.split_once(" = ")
        .is_some_and(|(_, r)| r.starts_with("phi "))
}

/// The edges of `phi` line `text` as written: (value, label) pairs.
pub(crate) fn edges(text: &str) -> Vec<(String, String)> {
    let Some(at) = text.find('[') else {
        return Vec::new();
    };
    text[at..]
        .split(']')
        .filter_map(|e| {
            let e = e.trim_start_matches([',', ' ']).strip_prefix('[')?;
            let (v, l) = e.rsplit_once(',')?;
            Some((
                v.trim().to_string(),
                l.trim().strip_prefix('%')?.to_string(),
            ))
        })
        .collect()
}

/// Block `k` of `bs` as a loop to fold (the module documentation): its
/// fold, `Ok(None)` when it is none, `Err` when the fold refuses it.
fn plan(head: &str, bs: &[Blk], k: usize, allow_64: bool) -> Result<Option<Fold>, String> {
    let read = |l: &Ln| line_with(&l.text, allow_64).ok();
    let blk = &bs[k];
    let label = blk.label.as_str();
    let Some(Line::Term(Term::CondBr(Arg::Local(c), t, f))) = blk.lines.last().and_then(read)
    else {
        return Ok(None);
    };
    if (t == label) == (f == label) {
        return Ok(None);
    }
    let back = t == label;
    let exit = if back { f } else { t };
    // `E`: the one other block that branches to `L`, by `br label %L`; `X`:
    // the exit, which only `L` enters, with no phi
    let goes_to = |b: &Blk, to: &str| {
        b.lines
            .last()
            .is_some_and(|l| l.text.starts_with("br ") && names(&l.text).iter().any(|x| x.2 == to))
    };
    let into: Vec<usize> = (0..bs.len())
        .filter(|&j| j != k && goes_to(&bs[j], label))
        .collect();
    let [e] = into[..] else {
        return Ok(None);
    };
    let Some(x) = bs.iter().position(|b| b.label == exit) else {
        return Ok(None);
    };
    let only_br = bs[e]
        .lines
        .last()
        .is_some_and(|l| l.text == format!("br label %{label}"));
    let enters_x = bs.iter().filter(|b| goes_to(b, &exit)).count();
    if !only_br || x == e || enters_x != 1 || bs[x].lines.iter().any(|l| is_phi(&l.text)) {
        return Ok(None);
    }
    // #540's loop with a store, or #722's over a local array
    let arrays: HashSet<&str> = bs
        .iter()
        .flat_map(|b| b.lines.iter())
        .filter(|l| {
            l.text
                .split_once(" = ")
                .is_some_and(|(_, r)| r.starts_with("alloca "))
        })
        .filter_map(|l| defined(&l.text))
        .collect();
    let local = blk
        .lines
        .iter()
        .any(|l| names(&l.text).iter().any(|x| arrays.contains(x.2)));
    let store = blk.lines.iter().any(|l| l.text.starts_with("store "));
    let returns = matches!(bs[x].lines.as_slice(), [r] if r.text.starts_with("ret "));
    let three = bs.len() == 3 && bs[e].lines.len() == 1 && returns && store;
    if !three && !local {
        return Ok(None);
    }
    let Some((ctl, data, first, next)) = control(blk, &c, &bs[e].label)? else {
        return Ok(None);
    };
    let at = |l: &Ln, why: String| format!("line {}: {why}", l.n);
    let term = blk.lines.last().ok_or("an empty block")?;
    // run the control on the constants
    let mut copies: Vec<HashMap<String, (u64, u32)>> = Vec::new();
    let mut env = first;
    loop {
        for l in &blk.lines[..blk.lines.len() - 1] {
            let Some(name) = defined(&l.text).filter(|v| ctl.contains(*v) && !is_phi(&l.text))
            else {
                continue;
            };
            let Some(Line::Ins(i)) = read(l) else {
                return Err(at(l, "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)".into()));
            };
            let ops = |a: &Arg| match a {
                Arg::Int(k) => Some(*k),
                Arg::Local(n) => env.get(n).map(|v| v.0),
                _ => None,
            };
            let v = eval(&i.kind, i.width, &ops).map_err(|e| at(l, e))?;
            env.insert(name.to_string(), (v, i.width));
        }
        let goes_on = (env.get(&c).ok_or(at(term, "the exit condition".into()))?.0 == 1) == back;
        copies.push(env.clone());
        if !goes_on {
            break;
        }
        if copies.len() == MAX_TRIPS {
            return Err(at(term, format!("a constant trip count above {MAX_TRIPS}")));
        }
        let mut new = HashMap::new();
        for (p, a) in &next {
            let v = match a {
                Arg::Int(k) => Some(*k),
                Arg::Local(n) => env.get(n).map(|v| v.0),
                _ => None,
            };
            let v = v.ok_or(at(term, "a back-edge value that is not a constant".into()))?;
            new.insert(p.clone(), (v, env[p].1));
        }
        env = new;
    }
    if let Some(l) = blk.lines.iter().find(|l| l.text.contains("%\"")) {
        return Err(at(l, "a quoted name in the loop".into()));
    }
    // the copies' names: none the function already has
    let mut had: HashSet<&str> = names(head).into_iter().map(|x| x.2).collect();
    had.extend(bs.iter().map(|b| b.label.as_str()));
    had.extend(
        bs.iter()
            .flat_map(|b| &b.lines)
            .flat_map(|l| names(&l.text))
            .map(|x| x.2),
    );
    let values = blk.lines.iter().filter_map(|l| defined(&l.text));
    for v in values.filter(|v| !ctl.contains(*v) && !data.contains_key(*v)) {
        if let Some(u) = (1..copies.len())
            .map(|j| copy_name(v, j))
            .find(|u| had.contains(u.as_str()))
        {
            return Err(at(term, format!("the copy's name `%{u}` is taken")));
        }
    }
    let mine = blk
        .lines
        .iter()
        .filter_map(|l| defined(&l.text))
        .map(String::from)
        .collect();
    let run = crate::llvm_trip_fold_text::copied(&blk.lines[..blk.lines.len() - 1], &ctl);
    Ok(Some(Fold {
        e,
        blocks: vec![k],
        x,
        runs: vec![run; copies.len()],
        ctl,
        data,
        mine,
        copies,
    }))
}

/// A loop's control and data (the module documentation): the control's
/// names, each data `phi` (its value from `E` and from `L`, as written),
/// each control `phi`'s constant from `E` (and width) and its value from
/// `L`; `None` when `%c` reads more than constants and the control.
type Control = (
    HashSet<String>,
    HashMap<String, (String, String)>,
    HashMap<String, (u64, u32)>,
    Vec<(String, Arg)>,
);

/// The control of loop block `blk` with exit condition `%c`, entered from
/// the block labelled `entry`.
fn control(blk: &Blk, c: &str, entry: &str) -> Result<Option<Control>, String> {
    let label = blk.label.as_str();
    let texts: HashMap<&str, &Ln> = blk
        .lines
        .iter()
        .filter_map(|l| Some((defined(&l.text)?, l)))
        .collect();
    // the set `v` reads, closed; `None` when it reads more than constants
    let reads = |v: &str| -> Option<HashSet<String>> {
        let mut out: HashSet<String> = HashSet::new();
        let mut todo = vec![v.to_string()];
        while let Some(v) = todo.pop() {
            if !out.insert(v.clone()) {
                continue;
            }
            let l = texts.get(v.as_str())?;
            let rest = l.text.split_once(" = ").map_or("", |(_, r)| r);
            if is_phi(&l.text) {
                for (a, from) in edges(&l.text) {
                    match a.strip_prefix('%') {
                        Some(n) if from == label => todo.push(n.to_string()),
                        None if a != "poison" && a != "undef" => {}
                        _ => return None,
                    }
                }
                continue;
            }
            if rest.contains("poison") || rest.contains("undef") {
                return None;
            }
            todo.extend(names(rest).into_iter().map(|x| x.2.to_string()));
        }
        Some(out)
    };
    let Some(mut ctl) = reads(c) else {
        return Ok(None);
    };
    let phis: Vec<&Ln> = blk.lines.iter().filter(|l| is_phi(&l.text)).collect();
    // each phi: one edge from the entry block, one from the loop
    let mut sides: Vec<(&Ln, String, (String, String))> = Vec::new();
    for l in &phis {
        let es = edges(&l.text);
        let outer: Vec<&(String, String)> = es.iter().filter(|e| e.1 == entry).collect();
        let inner: Vec<&(String, String)> = es.iter().filter(|e| e.1 == label).collect();
        match (outer.as_slice(), inner.as_slice(), es.len()) {
            ([o], [i], 2) => {
                let v = defined(&l.text).unwrap_or_default().to_string();
                sides.push((l, v, (o.0.clone(), i.0.clone())));
            }
            _ => {
                return Err(format!(
                    "line {}: a `phi` of the loop with other than one edge from the entry block and one from the loop",
                    l.n
                ));
            }
        }
    }
    for (_, v, _) in &sides {
        if let Some(set) = reads(v) {
            ctl.extend(set);
        }
    }
    let (mut data, mut first, mut next) = (HashMap::new(), HashMap::new(), Vec::new());
    for (l, v, (o, i)) in sides {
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
        first.insert(v.clone(), (k, p.width));
        next.push((v, from(label).unwrap_or(Arg::Int(0))));
    }
    Ok(Some((ctl, data, first, next)))
}
