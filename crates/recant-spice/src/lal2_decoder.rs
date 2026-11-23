//! Decks 2 and 4 of issue #419: a predecoded 2LAL decoder of `n` bits to
//! its lines ([`crate::lal2_logic`]), the register file's 5→31 index
//! decoder of each port and the 6→33 opcode decode.
//!
//! - **L1.** The low half's lines, one AND per line of its 2 bits; the
//!   high half's first level, one AND per value of its 2 low bits.
//! - **L2.** The high half's lines: one AND of a first-level line and the
//!   half's third bit (a 3-bit half; a 2-bit half's L1 lines are its
//!   lines, read one level late through their copies).
//! - **L3.** One AND per output line of a low and a high line.
//!
//! #410 counts this as its halves predecoded and one AND per line
//! (`decoder`: `(1 << a)·(a − 1) + (1 << b)·(b − 1) + lines`, 51 SE for
//! 5→31); the deck shares the 3-bit half's first level between its lines
//! (4 + 4 + 8 + 31 = 47 logic stages for 5→31), and builds every copy.
//!
//! A 3-bit decoder (#736's 3→8 row decoder) has no halves to join: it is
//! one 3-bit half, L1 and L2, whose lines are its lines (4 + 8 = 12 logic
//! stages).

use crate::lal2_chain::Op;
use crate::lal2_logic::{Gate, Net, bits};

/// One decoder: input bits, the lines (their values), each line's fan-out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    /// The name in the report and the TSV.
    pub unit: &'static str,
    /// Input bits (3 to 6).
    pub bits: usize,
    /// The decoded values, one line each: `first..first + lines`.
    pub first: u64,
    /// Lines.
    pub lines: usize,
    /// Reader stages on each line.
    pub fanout: usize,
    /// #410's count, SE.
    pub se: u64,
    /// Inputs per run.
    pub part: usize,
}

/// The port's index decoder: indices 1–31 (r0 is not stored), each line
/// read by the 5 contexts' thread-select stages.
pub const INDEX: Spec = Spec {
    unit: "dec5_31",
    bits: 5,
    first: 1,
    lines: 31,
    fanout: 5,
    se: 51,
    part: 8,
};

/// The opcode decode: 33 legal opcodes of 6 bits [I] (which 33 lines the
/// deck builds does not change their structure: values 0–32), one load per
/// line [I].
pub const OPCODE: Spec = Spec {
    unit: "dec6_33",
    bits: 6,
    first: 0,
    lines: 33,
    fanout: 1,
    se: 65,
    part: 16,
};

fn and(name: String, a: String, b: String) -> Gate {
    Gate {
        name,
        op: Op::And,
        ins: vec![a, b],
    }
}

/// Input bit `i`, or its complement where `v` has a 0 there.
fn lit(i: usize, v: u64) -> String {
    let b = format!("b{i}");
    if v >> i & 1 == 1 { b } else { format!("~{b}") }
}

impl Spec {
    /// The low half's bits (the high half has the rest).
    fn low(&self) -> usize {
        self.bits / 2
    }

    /// The gates of the half `h` of `size` bits from bit `at`, and its
    /// lines' names by value.
    fn half(h: &str, at: usize, size: usize, gates: &mut Vec<Gate>) -> Vec<String> {
        assert!((2..=3).contains(&size), "a half of 2 or 3 bits");
        let v = |x: u64| x << at;
        let first: Vec<String> = (0..4u64).map(|x| format!("{h}f{x}")).collect();
        for (x, n) in first.iter().enumerate() {
            let x = x as u64;
            gates.push(and(n.clone(), lit(at, v(x)), lit(at + 1, v(x))));
        }
        if size == 2 {
            return first;
        }
        (0..8u64)
            .map(|x| {
                let n = format!("{h}{x}");
                gates.push(and(
                    n.clone(),
                    first[(x & 3) as usize].clone(),
                    lit(at + 2, v(x)),
                ));
                n
            })
            .collect()
    }

    /// The net.
    pub fn net(&self) -> Net {
        let inputs = (0..self.bits).map(|i| format!("b{i}")).collect();
        let lines = self.first..self.first + self.lines as u64;
        let mut gates = Vec::new();
        if self.bits == 3 {
            let all = Self::half("ln", 0, 3, &mut gates);
            let outputs = lines.map(|x| (all[x as usize].clone(), self.fanout));
            return Net {
                inputs,
                gates,
                outputs: outputs.collect(),
            };
        }
        let lo = self.low();
        let low = Self::half("lo", 0, lo, &mut gates);
        let high = Self::half("hi", lo, self.bits - lo, &mut gates);
        let mut outputs = Vec::new();
        for x in lines {
            let n = format!("ln{x}");
            let (a, b) = ((x & ((1 << lo) - 1)) as usize, (x >> lo) as usize);
            gates.push(and(n.clone(), low[a].clone(), high[b].clone()));
            outputs.push((n, self.fanout));
        }
        Net {
            inputs,
            gates,
            outputs,
        }
    }

    /// Every input value in order, split into runs of [`Spec::part`].
    pub fn parts(&self) -> Vec<Vec<Vec<bool>>> {
        let all: Vec<Vec<bool>> = (0..1u64 << self.bits).map(|x| bits(x, self.bits)).collect();
        all.chunks(self.part).map(<[Vec<bool>]>::to_vec).collect()
    }

    /// The logic stages (not the copies).
    pub fn logic_stages(&self) -> usize {
        self.net().gates.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_logic::waves;

    #[test]
    fn the_decoders_are_one_hot() {
        use crate::lal2_exch_report::{DEC3_8, DEC4_16, DEC6_64};
        for s in [INDEX, OPCODE, DEC3_8, DEC4_16, DEC6_64] {
            let net = s.net();
            for x in 0..1u64 << s.bits {
                let v = net.eval(&bits(x, s.bits));
                let up: Vec<u64> = (s.first..s.first + s.lines as u64)
                    .filter(|l| v[&format!("ln{l}")])
                    .collect();
                let want: Vec<u64> = (s.first..s.first + s.lines as u64)
                    .filter(|l| *l == x)
                    .collect();
                assert_eq!(up, want, "{} input {x}", s.unit);
            }
            for p in s.parts() {
                net.chain(&waves(&p, 3)).check().unwrap();
            }
        }
        assert_eq!(INDEX.logic_stages(), 47);
        assert_eq!(INDEX.net().copy_stages(), 4 * 3 + 4 * 2 + 8 * 2 + 31 * 2);
        assert_eq!(INDEX.parts().len(), 4);
        assert_eq!(OPCODE.logic_stages(), 12 + 12 + 33);
        assert_eq!(DEC3_8.logic_stages(), 4 + 8);
        assert_eq!(DEC4_16.logic_stages(), 4 + 4 + 16);
    }
}
