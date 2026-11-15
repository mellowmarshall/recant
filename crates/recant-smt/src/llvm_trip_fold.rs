//! The checker's fold of a one-block loop with a constant trip count that
//! holds a store (#540), on the function's lines before the reading.
//! It shares no code with the lifter's fold (recant-lift `trip_fold`); a
//! Tier 1 test checks that both give the same text.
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
//!
//! **Which loop** (anything else is read as before, `Ok(None)`), narrowly:
//! the reading folds on a 32-bit target (RV32IM) only, where LLVM keeps
//! such loops (`crate::llvm_ir`); x86-64's reading is as it was. Then
//! a function of exactly three blocks, its entry block `E` (labelled) holding only
//! `br label %L`, a block `L` whose terminator is `br i1 %c, label %L,
//! label %X` (either order) and which holds a `store`, and the exit block
//! `X` holding only a `ret`; and `L`'s *control* is a function of
//! constants only. The control is the smallest set of `L`'s values that holds `%c`
//! and every `phi` of `L`, each `L` value an operand of a member names,
//! and the back-edge value of each member `phi`. It is a function of constants when every operand of
//! a member is a constant or a member, and each member `phi`'s value from
//! outside `L` is a constant. (`arrays::refused_loop_store`, whose exit
//! compares with a parameter, is so read as before.)
//!
//! (A loop that carries data in a `phi`, a sum of its loads say, has a
//! control that reads more than constants, and is read as before.)
//!
//! **Refused by name** in such a loop: a `phi` with other edges than one
//! from `E` and one from `L`; a control instruction other than
//! `add`, `sub` (flags `nuw`, `nsw`), `icmp` (with `samesign`) or `zext`
//! (with `nneg`); a flag that the constants violate (the control value
//! would be poison, and the branch on it undefined behaviour); more than
//! [`MAX_TRIPS`] iterations; a value of `L` read outside `L`; a quoted
//! name in `L`; a copy's name that the function already defines; two
//! such loops.
//!
//! **The fold.** The control is run on the constants: copy `j`'s phis are
//! the constants from outside for `j = 0`, else copy `j - 1`'s back-edge
//! values; then each control instruction in block order; the loop goes on
//! while the branch goes to `L`. With `n` the count, the function becomes
//! one block under `E`'s label: the `n` copies of `L`'s instructions that
//! are not control, in order, then `X`'s `ret`. This is the host's shape,
//! which the stepped store proof (`crate::lift_store_steps`) reads as one
//! block. `L`'s phis go. The branches dropped are unconditional, each into
//! a block whose one predecessor it is, so dropping them changes no run. In copy `j` each control value is the
//! constant it is in iteration `j`, and each other value `%v` of `L` is
//! `%v` for `j = 0` and `%u<j>.v` after (the lifter's convention too).
//! The folded lines are numbered as a text of their own, from the body's
//! first line: a store defines no value, and the readers name it by its
//! line, so each copy's store needs a number of its own. A refusal of the
//! fold names the line as rustc wrote it; a later refusal of the reading
//! names the folded text's line.
//!
//! **The claim.** For every run of the function as rustc wrote it, the
//! folded function has the same run: the same loads and stores in the
//! same order, the same result. The control reads no input, so every run
//! takes the same `n` iterations, and in iteration `j` each control value
//! is the constant the fold computed (each instruction by LLVM's
//! semantics: the result cut to its width, `nuw`/`nsw`/`samesign`/`nneg`
//! refused where the constants make poison). Every other instruction of
//! iteration `j` is copy `j`'s, with the operands it has in that
//! iteration. The exit is taken after exactly `n` iterations on every
//! run, so the folded function has no block past the last iteration: no
//! `Beyond` block is made, and none is to be proved unreachable.

use crate::llvm_ir::{Arg, Kind, Term};
use crate::llvm_line::{Line, line_with};
use std::collections::{HashMap, HashSet};

/// The most iterations the fold writes out: the lifter's rule 1
/// (recant-lift `bound::MAX_TRIPS`).
pub const MAX_TRIPS: usize = 64;

/// Numbered lines of a function, after its `define` line, to its `}`.
pub type Lines = Vec<(usize, String)>;

/// One line of the body: its number, its text as written, and its text
/// as an instruction (no comment, no attachments).
struct Ln<'a> {
    n: usize,
    raw: &'a str,
    text: String,
}

/// A block: its label (none before the first label) and its lines.
struct Blk<'a> {
    label: Option<String>,
    lines: Vec<Ln<'a>>,
}

/// The value names a line names (`%x`), in order, with their byte spans.
fn names(s: &str) -> Vec<(usize, usize, &str)> {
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

/// Constant `v` of width `w` as LLVM writes it.
fn constant(v: u64, w: u32) -> String {
    match w {
        1 => (v == 1).to_string(),
        64 => (v as i64).to_string(),
        _ if v >> (w - 1) == 1 => (v as i64 - (1i64 << w)).to_string(),
        _ => v.to_string(),
    }
}

/// `x` cut to `w` bits.
fn cut(x: u128, w: u32) -> u64 {
    (x & ((1u128 << w) - 1)) as u64
}

/// `x` of width `w` as a signed number.
fn signed(x: u64, w: u32) -> i128 {
    match x >> (w - 1) == 1 {
        true => i128::from(x) - (1i128 << w),
        false => i128::from(x),
    }
}

/// The value of control instruction `k` (width `w`) on `ops`, or why the
/// fold refuses it.
fn eval(k: &Kind, w: u32, ops: &dyn Fn(&Arg) -> Option<u64>) -> Result<u64, String> {
    let get = |a: &Arg| ops(a).ok_or("an operand that is not a constant".to_string());
    let poison = |what: &str| {
        Err(format!(
            "`{what}` that the constants violate (a poison control value)"
        ))
    };
    match k {
        Kind::Bin { op, flags, a, b } if op == "add" || op == "sub" => {
            let (x, y) = (get(a)?, get(b)?);
            let (u, s) = match op.as_str() {
                "add" => (u128::from(x) + u128::from(y), signed(x, w) + signed(y, w)),
                _ => (
                    u128::from(x).wrapping_sub(u128::from(y)),
                    signed(x, w) - signed(y, w),
                ),
            };
            let r = cut(u, w);
            for f in flags {
                let ok = match f.as_str() {
                    "nuw" if op == "add" => u >> w == 0,
                    "nuw" => x >= y,
                    "nsw" => signed(r, w) == s,
                    _ => return Err(format!("`{op} {f}` in the control")),
                };
                if !ok {
                    return poison(f);
                }
            }
            Ok(r)
        }
        Kind::Icmp {
            pred,
            samesign,
            w: aw,
            a,
            b,
        } => {
            let (x, y) = (get(a)?, get(b)?);
            if *samesign && (x >> (aw - 1)) != (y >> (aw - 1)) {
                return poison("samesign");
            }
            let (sx, sy) = (signed(x, *aw), signed(y, *aw));
            let c = match pred.as_str() {
                "eq" => x == y,
                "ne" => x != y,
                "ult" => x < y,
                "ule" => x <= y,
                "ugt" => x > y,
                "uge" => x >= y,
                "slt" => sx < sy,
                "sle" => sx <= sy,
                "sgt" => sx > sy,
                "sge" => sx >= sy,
                _ => return Err(format!("`icmp {pred}` in the control")),
            };
            Ok(u64::from(c))
        }
        Kind::Cast { op, flags, from, a } if op == "zext" => {
            let x = get(a)?;
            for f in flags {
                match f.as_str() {
                    "nneg" if x >> (from - 1) == 1 => return poison("nneg"),
                    "nneg" => {}
                    _ => return Err(format!("`zext {f}` in the control")),
                }
            }
            Ok(x)
        }
        _ => Err(
            "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)"
                .into(),
        ),
    }
}

/// The blocks of `lines`, or `None` where a line's tail is not
/// attachments (the reading refuses it then).
fn blocks(lines: &[(usize, String)]) -> Option<Vec<Blk<'_>>> {
    let mut out = vec![Blk {
        label: None,
        lines: Vec::new(),
    }];
    for (n, raw) in lines {
        let text = crate::llvm_tail::text(raw).ok()?.trim().to_string();
        if text.is_empty() || text == "}" {
            continue;
        }
        if !raw.starts_with(char::is_whitespace) {
            let label = text.strip_suffix(':')?.to_string();
            out.push(Blk {
                label: Some(label),
                lines: Vec::new(),
            });
            continue;
        }
        out.last_mut()?.lines.push(Ln { n: *n, raw, text });
    }
    Some(out)
}

/// `lines` with the loop of the module documentation folded; `Ok(None)`
/// when the function is not of its shape; `Err` (a line and why) when it
/// is and the fold refuses it.
pub fn fold(
    head: &str,
    lines: &[(usize, String)],
    allow_64: bool,
) -> Result<Option<Lines>, String> {
    let Some(bs) = blocks(lines) else {
        return Ok(None);
    };
    let read = |l: &Ln| line_with(&l.text, allow_64).ok();
    // three blocks: the entry block, which only branches to the loop; the
    // loop; the exit block, which only returns
    let real: Vec<&Blk> = bs
        .iter()
        .filter(|k| k.label.is_some() || !k.lines.is_empty())
        .collect();
    let [e, rest @ ..] = real.as_slice() else {
        return Ok(None);
    };
    let [one, two] = rest else {
        return Ok(None);
    };
    let is_loop = |k: &Blk| {
        let label = k.label.as_deref()?;
        match read(k.lines.last()?)? {
            Line::Term(Term::CondBr(Arg::Local(c), t, f)) if (t == label) != (f == label) => {
                let back = t == label;
                Some((c, back, if back { f } else { t }))
            }
            _ => None,
        }
    };
    let (blk, x, (c, back, exit)) = match (is_loop(one), is_loop(two)) {
        (Some(l), None) => (*one, *two, l),
        (None, Some(l)) => (*two, *one, l),
        _ => return Ok(None),
    };
    let label = blk.label.clone().unwrap_or_default();
    let falls = [format!("br label %{label}")];
    let enters = e
        .lines
        .iter()
        .map(|l| l.text.clone())
        .eq(falls.iter().cloned());
    let returns =
        matches!(x.lines.as_slice(), [r] if r.text == "ret void" || r.text.starts_with("ret "));
    let stores = blk.lines.iter().any(|l| {
        let rest = l.text.split_once(" = ").map_or(l.text.as_str(), |(_, r)| r);
        rest.starts_with("store ")
    });
    let labelled = e.label.is_some();
    if !labelled || !enters || !returns || x.label.as_deref() != Some(exit.as_str()) || !stores {
        return Ok(None);
    }
    let Some((phis, defs, ctl)) = control(blk, &c, read)? else {
        return Ok(None);
    };
    let at = |l: &Ln, why: String| format!("line {}: {why}", l.n);
    let term = blk.lines.last().ok_or("an empty block")?;
    // each phi: one edge from the entry block, one from the loop
    let entry = e.label.clone().unwrap_or_default();
    let mut first: HashMap<String, (u64, u32)> = HashMap::new();
    let mut next: Vec<(String, Arg)> = Vec::new();
    for (l, p) in &phis {
        let [(a, fa), (b2, fb)] = p.incoming.as_slice() else {
            return Err(at(
                l,
                "a `phi` of the loop with other than two edges".into(),
            ));
        };
        let (o, inner) = match (fa == &label, fb == &label) {
            (false, true) if *fa == entry => (a, b2),
            (true, false) if *fb == entry => (b2, a),
            _ => return Err(at(l, "a `phi` of the loop with other than one edge from the entry block and one from the loop".into())),
        };
        let Arg::Int(k) = o else {
            return Ok(None);
        };
        first.insert(p.name.clone(), (*k, p.width));
        next.push((p.name.clone(), inner.clone()));
    }
    // every control value is a phi or an instruction the fold reads
    for l in &blk.lines[..blk.lines.len() - 1] {
        let Some(v) = defined(&l.text) else { continue };
        let read_here = phis.iter().any(|(_, p)| p.name == v)
            || defs.iter().any(|(_, i)| i.name.as_deref() == Some(v));
        if ctl.contains(v) && !read_here {
            return Err(at(l, "a control instruction the fold does not evaluate (only `add`, `sub`, `icmp`, `zext`)".into()));
        }
    }
    // run the control on the constants
    let mut copies: Vec<HashMap<String, (u64, u32)>> = Vec::new();
    let mut env = first;
    loop {
        for (l, i) in &defs {
            let Some(name) = i.name.clone() else { continue };
            if !ctl.contains(name.as_str()) {
                continue;
            }
            let ops = |a: &Arg| match a {
                Arg::Int(k) => Some(*k),
                Arg::Local(n) => env.get(n).map(|v| v.0),
                _ => None,
            };
            let v = eval(&i.kind, i.width, &ops).map_err(|e| at(l, e))?;
            env.insert(name, (v, i.width));
        }
        let goes_on = (env.get(&c).ok_or("the exit condition")?.0 == 1) == back;
        copies.push(env.clone());
        if !goes_on {
            break;
        }
        if copies.len() == MAX_TRIPS {
            return Err(at(term, format!("a constant trip count above {MAX_TRIPS}")));
        }
        let mut new = HashMap::new();
        for (p, a) in &next {
            let (w, v) = (
                env[p].1,
                match a {
                    Arg::Int(k) => *k,
                    Arg::Local(n) => env.get(n).ok_or("a back-edge value")?.0,
                    _ => return Err(at(term, "a back-edge value that is not a constant".into())),
                },
            );
            new.insert(p.clone(), (v, w));
        }
        env = new;
    }
    // the loop's values: not returned, and the copies' names fresh
    let mine: HashSet<&str> = phis
        .iter()
        .map(|(_, p)| p.name.as_str())
        .chain(blk.lines.iter().filter_map(|l| defined(&l.text)))
        .collect();
    let ret = &x.lines[0];
    if let Some((_, _, v)) = names(&ret.text)
        .into_iter()
        .find(|(_, _, v)| mine.contains(v))
    {
        return Err(at(
            ret,
            format!("a value of the loop read after it: `%{v}`"),
        ));
    }
    if let Some(l) = blk.lines.iter().find(|l| l.text.contains("%\"")) {
        return Err(at(l, "a quoted name in the loop".into()));
    }
    let params: HashSet<&str> = names(head).into_iter().map(|(_, _, v)| v).collect();
    for v in mine.iter().filter(|v| !ctl.contains(**v)) {
        let taken = |u: &String| mine.contains(u.as_str()) || params.contains(u.as_str());
        if let Some(u) = (1..copies.len()).map(|j| copy_name(v, j)).find(taken) {
            return Err(format!("the copy's name `%{u}` is taken"));
        }
    }
    // one block, as the host's: under the entry block's label, the copies,
    // then the return; each branch dropped is unconditional into a block
    // of that one predecessor, so dropping it changes no run
    let width: HashMap<&str, u32> = copies[0].iter().map(|(k, v)| (k.as_str(), v.1)).collect();
    let body: Vec<&Ln> = blk.lines[..blk.lines.len() - 1]
        .iter()
        .filter(|l| !matches!(read(l), Some(Line::Phi(_))))
        .filter(|l| defined(&l.text).is_none_or(|v| !ctl.contains(v)))
        .collect();
    let mut out: Vec<String> = e.label.iter().map(|l| format!("{l}:")).collect();
    for (j, env) in copies.iter().enumerate() {
        out.extend(body.iter().map(|l| renamed(l.raw, j, env, &mine, &width)));
    }
    out.push(ret.raw.to_string());
    out.push("}".to_string());
    // numbered as the folded text's own lines: a store has no name, and
    // the readers name it by its line, so no two copies share a number
    let from = lines.first().map_or(1, |l| l.0);
    Ok(Some((from..).zip(out).collect()))
}

/// The value line `text` defines (`%v = ...`), if any.
fn defined(text: &str) -> Option<&str> {
    let (v, _) = text.split_once(" = ")?;
    v.trim().strip_prefix('%')
}

/// Raw line `raw` of the loop as copy `j` (its comment cut): each control
/// value its constant in `env`, each other loop value its copy's name.
fn renamed(
    raw: &str,
    j: usize,
    env: &HashMap<String, (u64, u32)>,
    mine: &HashSet<&str>,
    width: &HashMap<&str, u32>,
) -> String {
    let line = raw.split(';').next().unwrap_or(raw).trim_end();
    let mut out = String::new();
    let mut last = 0;
    for (s, e, v) in names(line) {
        out.push_str(&line[last..s]);
        match (env.get(v), mine.contains(v)) {
            (Some((k, _)), _) => out.push_str(&constant(*k, width[v])),
            (None, true) => out.push_str(&format!("%{}", copy_name(v, j))),
            (None, false) => out.push_str(&line[s..e]),
        }
        last = e;
    }
    out.push_str(&line[last..]);
    out
}

/// A loop's control: its phis and its instructions, each with its line,
/// and the control's names.
type Control<'a, 'b> = (
    Vec<(&'b Ln<'a>, crate::llvm_ir::Phi)>,
    Vec<(&'b Ln<'a>, crate::llvm_ir::Ins)>,
    HashSet<String>,
);

/// The control of loop block `blk` with exit condition `%c` (the module
/// documentation): its phis (each with its line), its instructions read,
/// and the control's names; `None` when the control reads anything but
/// constants and itself, or a line does not read.
fn control<'a, 'b>(
    blk: &'b Blk<'a>,
    c: &str,
    read: impl Fn(&Ln) -> Option<Line>,
) -> Result<Option<Control<'a, 'b>>, String> {
    let label = blk.label.clone().unwrap_or_default();
    let (mut phis, mut defs) = (Vec::new(), Vec::new());
    let mut texts: HashMap<String, &Ln> = HashMap::new();
    for l in &blk.lines[..blk.lines.len() - 1] {
        if let Some(v) = defined(&l.text) {
            texts.insert(v.to_string(), l);
        }
        match read(l) {
            Some(Line::Phi(p)) => phis.push((l, p)),
            Some(Line::Ins(i)) => defs.push((l, i)),
            _ => {}
        }
    }
    let mut ctl: HashSet<String> = HashSet::new();
    let mut todo: Vec<String> = phis.iter().map(|(_, p)| p.name.clone()).collect();
    todo.push(c.to_string());
    while let Some(v) = todo.pop() {
        if !ctl.insert(v.clone()) {
            continue;
        }
        let Some(l) = texts.get(&v) else {
            return Ok(None);
        };
        if let Some((_, p)) = phis.iter().find(|(_, p)| p.name == v) {
            for (a, from) in &p.incoming {
                match a {
                    Arg::Local(n) if *from == label => todo.push(n.clone()),
                    Arg::Int(_) => {}
                    _ => return Ok(None),
                }
            }
            continue;
        }
        let rest = l.text.split_once(" = ").map_or("", |(_, r)| r);
        for (_, _, n) in names(rest) {
            todo.push(n.to_string());
        }
        if rest.contains("poison") || rest.contains("undef") {
            return Ok(None);
        }
    }
    Ok(Some((phis, defs, ctl)))
}
