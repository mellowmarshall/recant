//! The check at acceptance: a candidate is kept only when the region's
//! old instructions and its new ones give the same words on the R-MIR
//! interpreter (`recant_mir::interp`), from sampled start words. Each is
//! run alone, as a procedure of the region's slots from its start values
//! to its end values. This does not prove the rewrite (the `rewrite`
//! certificate does, at test time, for the real programs); it keeps the
//! pass from emitting code its linear reading or its synthesis got wrong
//! in a file no certificate has seen, as `recant ... --opt` may.

use crate::region::Region;
use recant_mir::interp::run;
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc, Value};
use recant_mir::wf;

/// The sampled starts per slot: edge words, then splitmix64 words.
pub const SAMPLES: usize = 16;

/// `n * SAMPLES` start words: 0, all ones and one bit set, then
/// splitmix64 words.
fn words(n: usize) -> Vec<u32> {
    let mut out = vec![0, u32::MAX, 1, 0x8000_0000];
    let mut s: u64 = 0x5eed;
    while out.len() < n * SAMPLES {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out
}

/// `body` alone: a module of `n` variables, from `inputs` to `outputs`.
fn alone(n: usize, inputs: &[Value], body: &[Instr], outputs: &[Value]) -> Module {
    Module {
        vars: (0..n).map(|i| format!("s{i}")).collect(),
        procs: Vec::new(),
        main: Proc {
            name: "region".to_string(),
            blocks: vec![Block {
                head: Link::Ends(inputs.to_vec()),
                body: body.to_vec(),
                tail: Link::Ends(outputs.to_vec()),
            }],
        },
    }
}

/// Do the region's instructions `old` and the candidate's `code` (whose
/// slots end with `ends`) give the same words from every sampled start?
pub fn agrees(r: &Region, old: &[Instr], code: &[Instr], ends: &[Value]) -> bool {
    let n = r.slots.len();
    let (a, b) = (
        alone(n, &r.inputs, old, &r.outputs),
        alone(n, &r.inputs, code, ends),
    );
    let (Ok(ca), Ok(cb)) = (wf::check(&a), wf::check(&b)) else {
        return false;
    };
    words(n).chunks_exact(n).all(|st| {
        let x = run(&ca, Dir::Forward, 1, 0, st);
        x.is_ok() && x == run(&cb, Dir::Forward, 1, 0, st)
    })
}
