//! The check at acceptance: a candidate is kept only when the region's
//! (or the update's) old instructions and its new ones give the same words on the R-MIR
//! interpreter (`recant_mir::interp`), from sampled start words: all 0,
//! random words, and each slot alone at 0, all ones, each single bit and
//! each word up to 32 (shift amounts, the keys of the lifter's selects),
//! and each literal of the old instructions and that literal plus and
//! minus 1 (a compare's key, a mask's edge). Each is
//! run alone, as a procedure of the region's slots from its start values
//! to its end values. This does not prove the rewrite (the `rewrite`
//! certificate does, at test time, for the real programs); it keeps the
//! pass from emitting code its linear reading or its synthesis got wrong
//! in a file no certificate has seen, as `recant ... --opt` may.
//! Under an entry contract (`crate::region::find_under`), each start has
//! the contract's zero bits cleared ([`agrees_under`]).

use recant_mir::interp::run;
use recant_mir::ir::{Block, Dir, Expr, Instr, Link, Module, Proc, Value};
use recant_mir::wf;
use std::sync::Arc;

/// The sampled starts drawn at random (splitmix64).
pub const SAMPLES: usize = 16;

/// The random fills of the other slots for each slot's edge word.
pub const EDGE_FILLS: usize = 4;

/// The edge words each slot takes on its own, every other slot random: 0,
/// all ones, each single bit, each word up to 32 that is not one, and each
/// of `literals` with its neighbours (once each).
fn edges(literals: &[u32]) -> Vec<u32> {
    let small = (3..=32u32).filter(|w| !w.is_power_of_two());
    let near = literals
        .iter()
        .flat_map(|k| [*k, k.wrapping_add(1), k.wrapping_sub(1)]);
    let mut out: Vec<u32> = [0, u32::MAX]
        .into_iter()
        .chain((0..32).map(|b| 1 << b))
        .chain(small)
        .collect();
    for w in near {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// The literals the operands of `code` read.
fn literals(code: &[Instr]) -> Vec<u32> {
    fn walk(e: &Expr, out: &mut Vec<u32>) {
        match e {
            Expr::Lit(k) => out.push(*k),
            Expr::Val(_) => {}
            Expr::Bin(_, a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => walk(a, out),
            Expr::Wide(_, args) => args.iter().for_each(|a| walk(a, out)),
        }
    }
    let mut out = Vec::new();
    for i in code {
        if let Instr::Update { e, .. } = i {
            walk(e, &mut out);
        }
    }
    out
}

/// The start stores of `n` slots: all 0; [`SAMPLES`] random ones; and,
/// for each slot, each edge word there with the other slots random
/// ([`EDGE_FILLS`] times), so a word read as a constant, or a bit read
/// wrongly, shows; the edge words include `literals` ([`edges`]).
fn starts(n: usize, literals: &[u32]) -> Vec<Vec<u32>> {
    let mut s: u64 = 0x5eed;
    let mut rand = move || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u32
    };
    let mut out = vec![vec![0; n]];
    for _ in 0..SAMPLES {
        out.push((0..n).map(|_| rand()).collect());
    }
    for j in 0..n {
        for e in edges(literals) {
            for _ in 0..EDGE_FILLS {
                let mut st: Vec<u32> = (0..n).map(|_| rand()).collect();
                st[j] = e;
                out.push(st);
            }
        }
    }
    out
}

/// `body` alone: a module of `n` variables, from `inputs` to `outputs`.
fn alone(n: usize, inputs: &[Value], body: &[Instr], outputs: &[Value]) -> Module {
    Module {
        vars: (0..n).map(|i| format!("s{i}")).collect(),
        procs: Vec::new(),
        main: Proc {
            borrowed: Vec::new(),
            name: "region".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(inputs.to_vec()),
                body: body.to_vec(),
                tail: Link::Ends(outputs.to_vec()),
            })],
        },
    }
}

/// Do the instructions `old` (from `inputs` to `outputs`, one value per
/// slot) and the candidate's `code` (whose slots end with `ends`) give the
/// same words from every sampled start? A region's slots, or an update's
/// target and the values it reads (`crate::updates`).
pub fn agrees(
    inputs: &[Value],
    outputs: &[Value],
    old: &[Instr],
    code: &[Instr],
    ends: &[Value],
) -> bool {
    agrees_under(inputs, outputs, old, code, ends, &[])
}

/// [`agrees`] from the starts where slot `j`'s bits of `zero[j]` are 0
/// (a region's entry contract, `crate::region::Region::zero`; empty: none).
pub fn agrees_under(
    inputs: &[Value],
    outputs: &[Value],
    old: &[Instr],
    code: &[Instr],
    ends: &[Value],
    zero: &[u32],
) -> bool {
    let n = inputs.len();
    let (a, b) = (alone(n, inputs, old, outputs), alone(n, inputs, code, ends));
    let (Ok(ca), Ok(cb)) = (wf::check(&a), wf::check(&b)) else {
        return false;
    };
    starts(n, &literals(old)).iter_mut().all(|st| {
        st.iter_mut().zip(zero).for_each(|(w, z)| *w &= !z);
        let x = run(&ca, Dir::Forward, 1, 0, st);
        x.is_ok() && x == run(&cb, Dir::Forward, 1, 0, st)
    })
}
