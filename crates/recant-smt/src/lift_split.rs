//! A lifted program's `main` as its two halves, for the `lift-sim`
//! certificate ([`crate::sim_lift`]): the lifter emits `C; out_j ^= r_j;
//! inv(C)` (recant-lift's README; one copy per result word), and its
//! R-MIR is one procedure. The copies are the one run of instructions
//! that changes the outputs, each output once; the block that holds them
//! is cut in two there (`out` below stands for each output). A consuming
//! program (`recant_lift::consume`) is its compute half alone
//! ([`whole`]). The blocks before the cut are the compute half,
//! with the copy as its last instruction ([`Halves::compute`]) and without
//! it ([`Halves::undone`]); the blocks after it are the uncompute half
//! ([`Halves::uncompute`]). A cut half ends with `end` and the other
//! begins with `begin`, both passing the words of the cut.
//!
//! **The mirror's labels.** The uncompute half must undo the compute half
//! block by block, as [`crate::sim_invert::mirror`] proves it. Its label
//! map comes from the structure, not from a search: the compute half's
//! `end` block mirrors the uncompute half's `begin` block, and a block that
//! mirrors another has its head's labels as the other's tail's, in order,
//! and its tail's as the other's head's. Following the labels from the cut
//! pairs every label; a link that does not fit (another kind, region or
//! label count) is refused. A wrong map could only make the mirror
//! certificate fail.
//!
//! **The copies** are `out ^= r` (an update), or `out ^= m[s + i]` (an
//! MXOR) out of a written array's shadow (#423): the MXOR reads the
//! memory and changes no word of it, so the uncompute half runs on the
//! memory the compute half left either way.
//!
//! **Out is the copy's alone.** No other instruction, expression or
//! condition of `main` reads or writes the word of `out`, so neither half
//! depends on it (checked here, on the R-MIR). A link passes one value per
//! store variable, and each block's tail must pass every variable's
//! current value in that variable's own place: R-MIR's checks (`wf`) do
//! not ask for this, and a tail that passes them in another order moves a
//! word from one variable to another (`out`'s into an ancilla) without an
//! instruction.

use recant_mir::ir::{Block, Expr, Instr, Label, Link, MemOp, Proc, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The halves of a lifted `main`.
#[derive(Clone, Debug)]
pub struct Halves {
    /// The compute half, the copy its last instruction.
    pub compute: Proc,
    /// The compute half without the copy.
    pub undone: Proc,
    /// The uncompute half (none under the consuming contract: the
    /// program is the compute half alone, `recant_lift::consume`).
    pub uncompute: Option<Proc>,
    /// The mirror's label map, from the compute half's labels to the
    /// uncompute half's.
    pub labels: HashMap<Label, Label>,
}

/// The value of each store variable after the first `n` instructions of
/// block `b`.
fn current(b: &Block, n: usize) -> Vec<Value> {
    let mut now = b.head.values().to_vec();
    let at = |now: &[Value], v: &Value| now.iter().position(|x| x == v);
    for i in &b.body[..n] {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                if let Some(x) = at(&now, src) {
                    now[x] = *dst;
                }
            }
            Instr::Swap { dst, src } => {
                if let (Some(x), Some(y)) = (at(&now, &src.0), at(&now, &src.1)) {
                    (now[x], now[y]) = *dst;
                }
            }
            Instr::Call { results, .. } => now.clone_from(results),
        }
    }
    now
}

/// Does `e` read a value of `vs`?
fn reads(e: &Expr, vs: &HashSet<Value>) -> bool {
    match e {
        Expr::Lit(_) => false,
        Expr::Val(v) => vs.contains(v),
        Expr::Bin(_, a, b) => reads(a, vs) || reads(b, vs),
        Expr::Not(a) | Expr::Shift(_, a, _) => reads(a, vs),
    }
}

/// Each block's tail passes every variable's current value in its own
/// place (see the module doc).
fn in_place(main: &Proc) -> Result<(), String> {
    for (k, b) in main.blocks.iter().enumerate() {
        if b.tail.values() != current(b, b.body.len()) {
            return Err(format!(
                "block {k}'s tail does not pass each variable's word in its own place"
            ));
        }
    }
    Ok(())
}

/// A consuming `main` (`recant_lift::consume`): the program is its
/// compute half alone, with no copy and no uncompute half.
pub fn whole(main: &Proc) -> Result<Halves, String> {
    in_place(main)?;
    Ok(Halves {
        compute: main.clone(),
        undone: main.clone(),
        uncompute: None,
        labels: HashMap::new(),
    })
}

/// Split `main`, whose store variables `outputs` are the outputs (each
/// changed once, by its copy; the copies are one run of instructions of
/// one block).
pub fn split(main: &Proc, outputs: &[usize]) -> Result<Halves, String> {
    in_place(main)?;
    let mut copies = Vec::new();
    for (k, b) in main.blocks.iter().enumerate() {
        // every value that is an output's word somewhere in the block
        let outs: HashSet<Value> = (0..=b.body.len())
            .flat_map(|n| {
                let now = current(b, n);
                outputs.iter().filter_map(move |o| now.get(*o).copied())
            })
            .collect();
        for (i, ins) in b.body.iter().enumerate() {
            let copy = match ins {
                Instr::Update { src, e, .. } => Some((src, e)),
                // a copy out of a written array's shadow (#423): `out ^=
                // m[s + i]`, which reads the memory and changes no word of it
                Instr::Mem {
                    op: MemOp::Xor,
                    src,
                    addr,
                    ..
                } => Some((src, addr)),
                _ => None,
            };
            if let Some((src, e)) = copy
                && outs.contains(src)
                && !reads(e, &outs)
            {
                let var = current(b, i).iter().position(|v| v == src);
                if copies.iter().any(|(_, _, x)| *x == var) {
                    return Err("an output is changed twice".to_string());
                }
                copies.push((k, i, var));
                continue;
            }
            let touches = match ins {
                Instr::Update { src, e, .. } => outs.contains(src) || reads(e, &outs),
                Instr::Swap { src, .. } => outs.contains(&src.0) || outs.contains(&src.1),
                // a run-time load (#368): `dst = src ^ m[addr]`, or an
                // exchange (a store's, #387, or the fill); it touches an
                // output only through `src` or `addr` (the memory holds no
                // output's word: only an exchange from an output, refused
                // here, could put one there)
                Instr::Mem { src, addr, .. } => outs.contains(src) || reads(addr, &outs),
                Instr::Call { .. } | Instr::Flag { .. } => true,
            };
            if touches {
                return Err(format!(
                    "block {k} reads or writes an output outside its copy (or calls)"
                ));
            }
        }
        for link in [&b.head, &b.tail] {
            if let Link::Fork(f) = link
                && reads(&f.cond, &outs)
            {
                return Err(format!("block {k} branches or asserts on an output"));
            }
        }
    }
    let Some(&(k, i, _)) = copies.first() else {
        return Err("no instruction copies a result word into an output".to_string());
    };
    let n = outputs.len();
    let run = copies
        .iter()
        .enumerate()
        .all(|(j, (kj, ij, _))| (*kj, *ij) == (k, i + j));
    if copies.len() != n || !run {
        return Err(format!("the {n} copies are not one run of instructions"));
    }
    let b = &main.blocks[k];
    // the split block up to instruction n, ending there
    let cut = |n: usize| Block {
        head: b.head.clone(),
        body: b.body[..n].to_vec(),
        tail: Link::Ends(current(b, n)),
    };
    let (c, u) = sides(main, k)?;
    let half = |blocks: &[usize], last: Block| {
        let mut out: Vec<Arc<Block>> = blocks
            .iter()
            .map(|j| Arc::clone(&main.blocks[*j]))
            .collect();
        out.push(Arc::new(last));
        Proc {
            name: main.name.clone(),
            blocks: out,
        }
    };
    let undone = half(&c, cut(i));
    let compute = half(&c, cut(i + n));
    let rest = Block {
        head: Link::Ends(current(b, i + n)),
        body: b.body[i + n..].to_vec(),
        tail: b.tail.clone(),
    };
    let uncompute = half(&u, rest);
    let labels = mirror_labels(&undone, &uncompute)?;
    Ok(Halves {
        compute,
        undone,
        uncompute: Some(uncompute),
        labels,
    })
}

/// The blocks before block `k` (reached from `begin` without passing it)
/// and after it (reached from its tail), each list without `k`; refused
/// when a block is on both sides.
fn sides(main: &Proc, k: usize) -> Result<(Vec<usize>, Vec<usize>), String> {
    let lands = |l: &Label| main.blocks.iter().position(|b| b.head.labels().contains(l));
    let from = |start: Vec<usize>| {
        let (mut seen, mut todo) = (HashSet::new(), start);
        while let Some(j) = todo.pop() {
            if j != k && seen.insert(j) {
                todo.extend(main.blocks[j].tail.labels().iter().filter_map(lands));
            }
        }
        let mut v: Vec<usize> = seen.into_iter().collect();
        v.sort_unstable();
        v
    };
    let begin = main
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .ok_or("no begin block")?;
    let before = match begin == k {
        true => Vec::new(),
        false => from(vec![begin]),
    };
    let after = from(
        main.blocks[k]
            .tail
            .labels()
            .iter()
            .filter_map(lands)
            .collect(),
    );
    if before.iter().any(|j| after.contains(j))
        || before.len() + after.len() + 1 != main.blocks.len()
    {
        return Err("the copy does not cut `main` in two".to_string());
    }
    Ok((before, after))
}

/// The label map of `c`'s blocks onto their mirrors in `u`, from the cut
/// (`c`'s `end` block mirrors `u`'s `begin` block).
fn mirror_labels(c: &Proc, u: &Proc) -> Result<HashMap<Label, Label>, String> {
    let at = |p: &Proc, want: &dyn Fn(&Block) -> bool| p.blocks.iter().position(|b| want(b));
    let end = at(c, &|b| matches!(b.tail, Link::Ends(_))).ok_or("no end in the compute half")?;
    let begin =
        at(u, &|b| matches!(b.head, Link::Ends(_))).ok_or("no begin in the uncompute half")?;
    let (mut map, mut todo, mut done) = (HashMap::new(), vec![(end, begin)], HashSet::new());
    let pair =
        |a: &Link, b: &Link, map: &mut HashMap<Label, Label>| -> Result<Vec<Label>, String> {
            let fits = match (a, b) {
                (Link::Ends(_), Link::Ends(_)) | (Link::Jump(..), Link::Jump(..)) => true,
                (Link::Fork(x), Link::Fork(y)) => x.region == y.region,
                _ => false,
            };
            if !fits {
                return Err(format!("{a:?} has no mirror in {b:?}"));
            }
            let mut new = Vec::new();
            for (l, m) in a.labels().iter().zip(b.labels()) {
                match map.insert(*l, *m) {
                    Some(old) if old != *m => return Err(format!("L{} is mirrored twice", l.0)),
                    Some(_) => {}
                    None => new.push(*l),
                }
            }
            Ok(new)
        };
    while let Some((x, y)) = todo.pop() {
        if !done.insert(x) {
            continue;
        }
        let (bx, by) = (&c.blocks[x], &u.blocks[y]);
        // x's head is y's tail: the blocks before x mirror those after y
        for l in pair(&bx.head, &by.tail, &mut map)? {
            let (Some(px), Some(py)) = (
                at(c, &|b| b.tail.labels().contains(&l)),
                at(u, &|b| b.head.labels().contains(&map[&l])),
            ) else {
                return Err(format!("L{} has no block on one side", l.0));
            };
            todo.push((px, py));
        }
        for l in pair(&bx.tail, &by.head, &mut map)? {
            let (Some(nx), Some(ny)) = (
                at(c, &|b| b.head.labels().contains(&l)),
                at(u, &|b| b.tail.labels().contains(&map[&l])),
            ) else {
                return Err(format!("L{} has no block on one side", l.0));
            };
            todo.push((nx, ny));
        }
    }
    match done.len() == c.blocks.len() {
        true => Ok(map),
        false => Err("a block of the compute half has no mirror".to_string()),
    }
}
