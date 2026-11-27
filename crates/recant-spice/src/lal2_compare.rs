//! Deck 3 of issue #419: ID's trap comparators and BGTZ's resolve as 2LAL
//! nets ([`crate::lal2_logic`]).
//!
//! - **3a, [`equality`]:** a 5-bit register-index equality (#410's
//!   `equality(5)` = 5 XOR + an OR of 4, 9 SE): `x_i = a_i ⊕ b_i`, then the
//!   equality as an AND tree of the complements (`eq = ∧ ¬x_i`, the OR's
//!   complement for free), 4 levels.
//! - **3b, [`resolve`]:** the 32-input OR (#410's `tree(32)` = 31 SE, the
//!   nonzero test of BGTZ's resolve and of each of the `traps`' two
//!   32-input ORs) as an AND tree of the complements over 5 levels, then
//!   `gtz = ¬zero ∧ ¬sign` at L6; and one bit of the resolve's W-wide
//!   selects (#410's 192 SE of BR, Δ and PC selects), a mux on `gtz`
//!   through a fan-out tree of [`BUFFERS`] buffers [I], the other
//!   [`SELECT_FANOUT`] − 1 select bits as reader stages on the buffers. The resolve's 5·W select bits are composed from that one bit
//!   ([I]: every bit alike).

use recant_energy::WORD_BITS;

use crate::lal2_chain::Op;
use crate::lal2_logic::{Gate, Net, bits};

/// The register index bits.
pub const REG_BITS: usize = 5;

/// The buffers that spread `gtz` to the select bits [I], each reading it
/// and driving [`SELECT_FANOUT`] / `BUFFERS` select bits: one stage
/// driving all of them lagged the 10 MHz pick's ramp (its tracking 0.153
/// of `Vdd` in the first run, over the 0.1 tolerance), as the flat 155-row
/// bit line does.
pub const BUFFERS: usize = 8;

/// The select bits one resolve drives: the next BR, Δ (3 words) and PC
/// selects, one per bit of each (#410's `W + 3W + W + W` less the resolve's
/// own `W`): 5·32 [I].
pub const SELECT_FANOUT: usize = 5 * (WORD_BITS as usize);

fn gate(name: &str, op: Op, ins: &[String]) -> Gate {
    Gate {
        name: name.into(),
        op,
        ins: ins.to_vec(),
    }
}

/// A balanced AND tree over `leaves` (gate names `<p><level>_<k>`); an odd
/// leaf is carried up to the next level. Returns the root.
fn and_tree(p: &str, mut leaves: Vec<String>, gates: &mut Vec<Gate>) -> String {
    let mut level = 1;
    while leaves.len() > 1 {
        let mut next = Vec::new();
        for (k, pair) in leaves.chunks(2).enumerate() {
            if let [a, b] = pair {
                let n = format!("{p}{level}_{k}");
                gates.push(gate(&n, Op::And, &[a.clone(), b.clone()]));
                next.push(n);
            } else {
                next.push(pair[0].clone());
            }
        }
        leaves = next;
        level += 1;
    }
    leaves.remove(0)
}

/// 3a: the 5-bit equality, its output read by one stage.
pub fn equality() -> Net {
    let inputs: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|x| (0..REG_BITS).map(move |i| format!("{x}{i}")))
        .collect();
    let mut gates = Vec::new();
    for i in 0..REG_BITS {
        gates.push(gate(
            &format!("x{i}"),
            Op::Xor,
            &[format!("a{i}"), format!("b{i}")],
        ));
    }
    let leaves = (0..REG_BITS).map(|i| format!("~x{i}")).collect();
    let eq = and_tree("e", leaves, &mut gates);
    Net {
        inputs,
        gates,
        outputs: vec![(eq, 1)],
    }
}

/// 3b: the 32-input OR, the sign test and one select bit.
pub fn resolve() -> Net {
    let width = WORD_BITS as usize;
    let mut inputs: Vec<String> = (0..width).map(|i| format!("i{i}")).collect();
    inputs.extend(["x".into(), "y".into()]);
    let mut gates = Vec::new();
    let leaves = (0..width).map(|i| format!("~i{i}")).collect();
    let zero = and_tree("z", leaves, &mut gates);
    let sign = format!("~i{}", width - 1);
    gates.push(gate("gtz", Op::And, &[format!("~{zero}"), sign]));
    for k in 0..BUFFERS {
        gates.push(gate(&format!("gb{k}"), Op::Buf, &["gtz".into()]));
    }
    gates.push(gate(
        "sel",
        Op::Mux,
        &["gb0".into(), "x".into(), "y".into()],
    ));
    let per = SELECT_FANOUT / BUFFERS;
    let mut outputs: Vec<(String, usize)> = (0..BUFFERS)
        .map(|k| (format!("gb{k}"), if k == 0 { per - 1 } else { per }))
        .collect();
    outputs.push(("sel".into(), 1));
    Net {
        inputs,
        gates,
        outputs,
    }
}

/// 3a's inputs: every equal pair of a few values, each one-bit difference
/// of them, and mixed pairs (40).
pub fn equality_inputs() -> Vec<Vec<bool>> {
    let mut v = Vec::new();
    for a in [0u64, 31, 10, 21, 7] {
        v.push([bits(a, REG_BITS), bits(a, REG_BITS)].concat());
        for i in 0..REG_BITS {
            v.push([bits(a, REG_BITS), bits(a ^ 1 << i, REG_BITS)].concat());
        }
    }
    let mixed = [
        (3u64, 28u64),
        (17, 17),
        (5, 26),
        (12, 12),
        (30, 1),
        (9, 22),
        (25, 25),
        (14, 17),
        (6, 6),
        (19, 8),
    ];
    for (a, b) in mixed {
        v.push([bits(a, REG_BITS), bits(b, REG_BITS)].concat());
    }
    v
}

/// 3b's inputs: zero, every one-hot word (the last negative), a few
/// negative and positive words, the select's data alternating.
pub fn resolve_inputs() -> Vec<Vec<bool>> {
    let width = WORD_BITS as usize;
    let mut words = vec![0u64];
    words.extend((0..width).map(|i| 1u64 << i));
    words.extend([
        0xffff_ffff,
        0x8000_0001,
        0x7fff_ffff,
        0x0001_0100,
        0xdead_beef,
    ]);
    words
        .iter()
        .enumerate()
        .map(|(k, w)| [bits(*w, width), vec![k % 2 == 0, k % 3 == 0]].concat())
        .collect()
}

/// The inputs `all` in runs of `part`.
pub fn parts(all: &[Vec<bool>], part: usize) -> Vec<Vec<Vec<bool>>> {
    all.chunks(part).map(<[Vec<bool>]>::to_vec).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_logic::waves;

    #[test]
    fn the_comparators_compute_their_tests() {
        let e = equality();
        let x = equality_inputs();
        assert_eq!(x.len(), 40);
        let mut both = [false; 2];
        for w in &x {
            let v = e.eval(w);
            let want = w[..REG_BITS] == w[REG_BITS..];
            assert_eq!(v["e3_0"], want);
            both[usize::from(want)] = true;
        }
        assert!(both[0] && both[1]);
        assert_eq!((e.gates.len(), e.levels()["e3_0"]), (9, 4));
        e.chain(&waves(&x, 3)).check().unwrap();
        let r = resolve();
        let ins = resolve_inputs();
        let width = WORD_BITS as usize;
        for w in &ins {
            let v = r.eval(w);
            let word: u64 = (0..width).map(|i| u64::from(w[i]) << i).sum();
            assert_eq!(v["gtz"], (word as u32 as i32) > 0, "{word:x}");
            assert_eq!(v["sel"], if v["gtz"] { w[width] } else { w[width + 1] });
        }
        assert_eq!(r.gates.len(), 31 + 1 + BUFFERS + 1);
        assert_eq!(r.levels()["sel"], 8);
        // the other select bits on the buffers, and the select bit's own reader
        assert_eq!(r.readers().len(), SELECT_FANOUT - 1 + 1);
        for p in parts(&ins, 10) {
            r.chain(&waves(&p, 3)).check().unwrap();
        }
    }
}
