//! How many variables a spilled layout keeps resident (#731).
//!
//! A spilled layout splits r1 ..= r27 between k resident variables (and
//! the condition register after them) and a pool of 27 − k registers that
//! [`crate::spill`] gives temporaries and loaded frame variables. More
//! residents save the moves of the variables they hold; a larger pool saves
//! the moves of every other variable inside a straight-line stretch. Which
//! wins depends on the program: a loop over a few hot variables wants all
//! [`MAX_RESIDENT`] residents, and a long straight-line body over hundreds
//! of single-use variables (a lifted, unrolled kernel) wants a wider pool.
//!
//! The pool is at most [`MAX_SPILL_POOL`] registers wide (k ≥ 15).
//!
//! [`resident_count`] estimates the moves of every such k from the R-MIR
//! alone (so [`super::Layout::spilled_for`] stays a function of the
//! module), with the residents the top k of [`super::weight::rank`], and
//! keeps the cheapest. The estimate replays [`crate::spill`]'s policy on
//! each straight-line stretch ([`Visit`]): a statement needs a pool register
//! for each frame variable it touches and for each temporary its code needs
//! ([`temps`]: the peak of [`crate::select`]'s code, linear or uncomputing
//! as `select_vops` would pick it); a frame variable not in the pool is
//! loaded (an `XORI r29` and an `EXCH`, 2 moves) and moved back once (2
//! more), the variable used furthest ahead is moved out when the pool is
//! full, a temporary that does not fit costs a slot round trip (4), and
//! each move is weighted by the block's weight. The fewest estimated moves
//! win, and ties keep the larger k, so a program whose estimate does not
//! improve keeps [`MAX_RESIDENT`] residents. No bar on the size of the gain
//! (#741): a bar is a step in a module's cost, and recant-opt's candidates
//! of one program whose estimates straddle it flip between layouts (lifted
//! `q16::wrap_angle`'s candidates estimate 6–10%: a 1/16 or 1/32 bar sent
//! the e-graph passes past their work budget, and a 1/8 bar kept
//! `crc32::checksum`'s 9.5% at [`MAX_RESIDENT`]). Without one, a small
//! change in the estimate moves the cost only a little, and the narrower
//! layouts it picks do save moves (`crc32::checksum` at cap 43 on Baseline
//! A's inputs: 19,278 → 16,234 memory steps; `q16::wrap_angle` on one
//! input: 1,722 → 1,459). The choice only moves
//! registers between the two roles: every layout it can pick is a
//! [`super::Layout`] the backend and its certificates already handle, so it
//! changes cost, never meaning.

use super::weight::{Visit, walk, walk_block};
use super::{LAST_FREE, MAX_RESIDENT, MAX_SPILL_POOL, POOL};
use crate::select::{Mode, Sel};
use crate::spill::V;
use recant_mir::ir::{Block, Expr, Instr, Module, Value};
use std::collections::HashMap;

/// The narrowest resident count considered by [`resident_count`].
pub(super) const WIDEST: usize = MAX_RESIDENT - (MAX_SPILL_POOL - POOL) as usize;
/// Number of distinct resident counts `WIDEST..=MAX_RESIDENT`.
pub(super) const K_COUNT: usize = MAX_RESIDENT - WIDEST + 1;

/// The moves of one load or one move-out (`XORI r29` and `EXCH`).
const MOVE: u64 = 2;

/// The temporaries a piece of code needs: in [`crate::select`]'s linear
/// code ([`Mode::Keep`]), and in its uncomputing code (`Mode::Uncompute`,
/// as few as it can), which `select_vops` takes when the linear code's do
/// not fit the pool with room for two loaded variables.
#[derive(Clone, Copy, Debug)]
struct Temps {
    keep: u32,
    uncompute: u32,
}

impl Temps {
    /// The temporaries the code takes with a pool of `pool` registers.
    fn with(self, pool: usize) -> usize {
        match self.keep as usize <= pool.saturating_sub(2) {
            true => self.keep as usize,
            false => self.uncompute as usize,
        }
    }
}

/// The most temporaries live at once in `code`.
fn peak_of(code: &[crate::op::Op<V>]) -> u32 {
    code.iter()
        .flat_map(|o| o.regs())
        .filter_map(|v| match v {
            V::Temp(j) => Some(j + 1),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// The [`Temps`] of the code [`crate::select`] gives `sel` (the variables
/// named by value index), bounded as `select_vops` bounds it.
fn peak(sel: impl Fn(&mut Sel)) -> Temps {
    let reg = |v: Value| V::Var(v.0 as usize);
    let mut s = Sel::new(&reg, Mode::Keep);
    sel(&mut s);
    let kept = s.finish().unwrap_or_default();
    let keep = peak_of(&kept);
    let most = kept.len().saturating_mul(4).max(64);
    let mut s = Sel::new(&reg, Mode::Uncompute { cap: keep }).with_max_ops(most);
    sel(&mut s);
    let uncompute = s.finish().map_or(keep, |c| peak_of(&c));
    Temps { keep, uncompute }
}

/// The temporaries of a statement's code (its variable named `V::Var(0)`).
fn temps(i: &Instr) -> Temps {
    let d = V::Var(0);
    match i {
        Instr::Update { op, e, .. } => peak(|s| s.update(*op, d, e)),
        Instr::Mem { op, addr, .. } => peak(|s| s.mem(*op, d, addr, None)),
        Instr::Swap { .. } | Instr::Call { .. } | Instr::Flag { .. } => Temps {
            keep: 0,
            uncompute: 0,
        },
    }
}

/// The temporaries of a condition's code (it computes into the condition
/// register).
fn cond_temps(e: &Expr) -> Temps {
    peak(|s| s.xor_into(V::Cond, e))
}

/// One piece of code as the estimate sees it: its weight, the variables it
/// touches, and the temporaries it needs.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    w: u64,
    touched: Vec<usize>,
    temps: Temps,
}

/// Push one visited piece into the stretch builder.
fn push_visit(out: &mut Vec<Vec<Piece>>, cur: &mut Vec<Piece>, v: Visit<'_>) {
    let (piece, straight) = match v {
        Visit::Cond { w, touched, cond } => (
            Piece {
                w: w.saturating_mul(2),
                touched: touched.to_vec(),
                temps: cond_temps(cond),
            },
            false,
        ),
        Visit::Stmt {
            w,
            touched,
            instr,
            straight,
        } => (
            Piece {
                w,
                touched: touched.to_vec(),
                temps: temps(instr),
            },
            straight,
        ),
        Visit::End => {
            if !cur.is_empty() {
                out.push(std::mem::take(cur));
            }
            return;
        }
    };
    if straight {
        cur.push(piece);
    } else {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
        out.push(vec![piece]);
    }
}

/// The stretches of one block with effective weight `w`.
pub(super) fn block_stretches(blk: &Block, w: u64) -> Vec<Vec<Piece>> {
    let mut out: Vec<Vec<Piece>> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    let mut touched = Vec::with_capacity(16);
    walk_block(blk, w, &mut touched, &mut |v| {
        push_visit(&mut out, &mut cur, v);
    });
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The module's code as straight-line stretches, each assigned on its own.
fn stretches(m: &Module) -> Vec<Vec<Piece>> {
    let mut out: Vec<Vec<Piece>> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    walk(m, &mut |v| {
        push_visit(&mut out, &mut cur, v);
    });
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The estimated moves of one stretch with a pool of `pool` registers, where
/// `resident[i]` says variable i is in a register.
pub(super) fn stretch_moves(s: &[Piece], pool: usize, resident: &[bool]) -> u64 {
    // the positions of each frame variable's uses, last first
    let mut uses: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, p) in s.iter().enumerate().rev() {
        for &i in p.touched.iter().filter(|i| !resident[**i]) {
            uses.entry(i).or_default().push(k);
        }
    }
    let mut held: Vec<usize> = Vec::with_capacity(pool);
    let mut moves = 0u64;
    for p in s {
        let frame: Vec<usize> = p
            .touched
            .iter()
            .copied()
            .filter(|i| !resident[*i])
            .collect();
        let temps = p.temps.with(pool);
        let room = pool.saturating_sub(temps).max(frame.len());
        let over = (frame.len() + temps).saturating_sub(pool) as u64;
        let mut cost = over * 2 * MOVE;
        for &i in &frame {
            if let Some(u) = uses.get_mut(&i) {
                u.pop();
            }
        }
        for &i in &frame {
            if held.contains(&i) {
                continue;
            }
            cost += 2 * MOVE;
            while held.len() >= room {
                let far = |h: &usize| {
                    uses.get(h)
                        .and_then(|u| u.last())
                        .map_or(usize::MAX, |n| *n)
                };
                let (pos, _) = held
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| !frame.contains(h))
                    .max_by_key(|(_, h)| far(h))
                    .expect("room holds every variable of the statement");
                held.swap_remove(pos);
            }
            held.push(i);
        }
        // a variable leaves the pool after its last use in the stretch
        held.retain(|h| uses.get(h).is_some_and(|u| !u.is_empty()));
        moves = moves.saturating_add(p.w.saturating_mul(cost));
    }
    moves
}

/// The number of resident variables for module `m` (module doc): the k in
/// `forced ..= MAX_RESIDENT`, with a pool of at most [`MAX_SPILL_POOL`]
/// registers, whose estimated moves are fewest, the larger on a tie, with
/// the residents `ranked[..k]`.
pub(super) fn resident_count(m: &Module, ranked: &[usize], forced: usize) -> usize {
    let widest = MAX_RESIDENT - (MAX_SPILL_POOL - POOL) as usize;
    let lo = forced.max(widest).min(MAX_RESIDENT);
    let s = stretches(m);
    let mut best = (u64::MAX, MAX_RESIDENT);
    for k in (lo..=MAX_RESIDENT).rev() {
        let mut resident = vec![false; m.vars.len()];
        for &i in &ranked[..k.min(ranked.len())] {
            resident[i] = true;
        }
        // r(k + 2) ..= r28: the registers after the residents and the
        // condition register, before the address register
        let pool = (LAST_FREE as usize - 1) - (k + 1);
        let moves = s.iter().fold(0u64, |a, st| {
            a.saturating_add(stretch_moves(st, pool, &resident))
        });
        if moves < best.0 {
            best = (moves, k);
        }
    }
    best.1
}
