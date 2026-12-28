#![doc = "Exact reversible bijections and stage-state orbits for R4LAL-v2 ALU primitives."]

use super::spec::AluCell;

#[doc = "Unpack a 3-bit word into `(b0, b1, b2)` with `b0` as the MSB."]
pub fn unpack3(word: u8) -> [u8; 3] {
    [(word >> 2) & 1, (word >> 1) & 1, word & 1]
}

#[doc = "Pack `(b0, b1, b2)` back into a 3-bit word."]
pub fn pack3(bits: [u8; 3]) -> u8 {
    ((bits[0] & 1) << 2) | ((bits[1] & 1) << 1) | (bits[2] & 1)
}

#[doc = "Unpack a 2-bit word into `(a, b)` with `a` as the MSB."]
pub fn unpack2(word: u8) -> [u8; 2] {
    [(word >> 1) & 1, word & 1]
}

#[doc = "Pack `(a, b)` back into a 2-bit word."]
pub fn pack2(bits: [u8; 2]) -> u8 {
    ((bits[0] & 1) << 1) | (bits[1] & 1)
}

#[doc = "Fredkin A: swap `(b1, b2)` when `b0 == 1`."]
pub fn fredkin_a(w: [u8; 3]) -> [u8; 3] {
    if w[0] == 1 { [w[0], w[2], w[1]] } else { w }
}

#[doc = "Fredkin B: swap `(b0, b2)` when `b1 == 1`."]
pub fn fredkin_b(w: [u8; 3]) -> [u8; 3] {
    if w[1] == 1 { [w[2], w[1], w[0]] } else { w }
}

#[doc = "One full cycle of R4LAL-Q2 dual-Fredkin (`fredkin_b(fredkin_a(w))`)."]
pub fn step_q2(word: u8) -> u8 {
    pack3(fredkin_b(fredkin_a(unpack3(word))))
}

#[doc = "One full cycle of native reversible R4LAL-XOR2 dual-CNOT (`b ^= a; a ^= b`)."]
pub fn step_xor2(word: u8) -> u8 {
    let [mut a, mut b] = unpack2(word);
    b ^= a;
    a ^= b;
    pack2([a, b])
}

#[doc = "One full cycle of the Cuccaro MAJ reversible primitive: `(a, b, c) -> (a^b, a^c, MAJ(a, b, c))`."]
pub fn step_maj(word: u8) -> u8 {
    let [a, b, c] = unpack3(word);
    let p = a ^ b;
    let q = a ^ c;
    let m = a ^ (p & q);
    pack3([p, q, m])
}

#[doc = "Exact inverse of one Cuccaro MAJ step."]
pub fn inv_maj(word: u8) -> u8 {
    let [p, q, m] = unpack3(word);
    let a = m ^ (p & q);
    let b = a ^ p;
    let c = a ^ q;
    pack3([a, b, c])
}

#[doc = "Advance any R4LAL-v2 cell by `cycles` full cycles starting from `init_word`."]
pub fn advance_word(cell: AluCell, init_word: u8, cycles: usize) -> u8 {
    let period = cell.orbit_period();
    let rem = cycles % period;
    let mut w = init_word;
    for _ in 0..rem {
        w = match cell {
            AluCell::Q2Fredkin => step_q2(w),
            AluCell::Xor2Cnot => step_xor2(w),
            AluCell::CuccaroMaj => step_maj(w),
        };
    }
    w
}

#[doc = "Preceding-cycle word (`cyc = -1` mod period) used for 4-stage tracking launch on stages 1..=3."]
pub fn prev_word(cell: AluCell, init_word: u8) -> u8 {
    advance_word(cell, init_word, cell.orbit_period() - 1)
}

#[doc = "Whether `word_a` and `word_b` lie on the same cyclic data orbit of `cell`."]
pub fn same_orbit(cell: AluCell, word_a: u8, word_b: u8) -> bool {
    if word_a >= cell.word_limit() || word_b >= cell.word_limit() {
        return false;
    }
    (0..cell.orbit_period()).any(|k| advance_word(cell, word_a, k) == word_b)
}

#[doc = "Expected stage word for Q2 Fredkin at `(cycle, stage)`."]
pub fn expected_q2_stage(init_word: u8, cycle: usize, stage: usize) -> [u8; 3] {
    let base = unpack3(advance_word(AluCell::Q2Fredkin, init_word, cycle));
    if stage >= 2 { fredkin_a(base) } else { base }
}

#[doc = "Expected stage word for native XOR2 dual-CNOT at `(cycle, stage)`."]
pub fn expected_xor2_stage(init_word: u8, cycle: usize, stage: usize) -> [u8; 2] {
    let [a, b] = unpack2(advance_word(AluCell::Xor2Cnot, init_word, cycle));
    if stage >= 2 { [a, b ^ a] } else { [a, b] }
}

#[doc = "Whether a Q2 or XOR2 symbol node `(stage, bit, ctrl, val)` is active for stage word `bits`."]
pub fn is_q2_or_xor2_active(stage: usize, bit: usize, ctrl: i8, val: u8, bits: &[u8]) -> bool {
    let cb = match stage {
        1 => Some(0usize),
        3 => Some(1usize),
        _ => None,
    };
    let ctrl_ok = match (ctrl, cb) {
        (c, Some(cbi)) if c >= 0 => bits[cbi] == c as u8,
        _ => true,
    };
    bits[bit] == val && ctrl_ok
}

#[doc = "Whether a 2-TG-depth joint-symbol Cuccaro MAJ symbol `(stage, sym_kind, k0, k1)` is active for cycle word `(a, b, c)`."]
pub fn is_maj_symbol_active(
    stage: usize,
    kind: MajSymKind,
    k0: u8,
    k1: u8,
    triple: [u8; 3],
) -> bool {
    let [a, b, c] = triple;
    let p = a ^ b;
    let q = a ^ c;
    let g = p & q;
    match (stage, kind) {
        (0, MajSymKind::A) => a == k0,
        (0, MajSymKind::C) => c == k0,
        (0, MajSymKind::Pair) => a == k0 && b == k1,
        (1, MajSymKind::A) => a == k0,
        (1, MajSymKind::P) => p == k0,
        (1, MajSymKind::Pair) => a == k0 && c == k1,
        (2, MajSymKind::P) => p == k0,
        (2, MajSymKind::A) => a == k0,
        (2, MajSymKind::Pair) => p == k0 && q == k1,
        (3, MajSymKind::P) => p == k0,
        (3, MajSymKind::Q) => q == k0,
        (3, MajSymKind::G) => g == k0,
        (3, MajSymKind::Pair) => g == k0 && a == k1,
        _ => false,
    }
}

#[doc = "Symbol category inside one stage of the 2-TG-depth joint-symbol Cuccaro MAJ ring."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MajSymKind {
    #[doc = "Single-bit `a` rail."]
    A,
    #[doc = "Single-bit `c` rail."]
    C,
    #[doc = "Single-bit `p = a ^ b` rail."]
    P,
    #[doc = "Single-bit `q = a ^ c` rail."]
    Q,
    #[doc = "Single-bit `g = p & q` rail."]
    G,
    #[doc = "Joint 2-bit symbol (`ab` at S0, `ac` at S1, `pq` at S2, `ga` at S3)."]
    Pair,
}
