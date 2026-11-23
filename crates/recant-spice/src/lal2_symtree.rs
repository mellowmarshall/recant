//! Shared-tree symmetric 2LAL gates (issue #752, `SymTree`): one gate drives
//! both output wires `q¹` and `q⁰` of a 2-input AND, XOR or 3-input mux from
//! one activation tree on the clock and one mirror hold tree on ground, so
//! that every input tuple charges the same number of nodes through the same
//! number of conducting T-gates, and every input wire drives the same gate
//! load as its complement.
//!
//! The nodes of a gate with output base `base` are `q¹ = wire(base, 1)`,
//! `q⁰ = wire(base, 0)` and the tree nodes `{base}_p`, `{base}_r`
//! (activation) and `{base}_u`, `{base}_v` (hold).
//!
//! - **Mux** `q = s ? x : y` (30 FETs): activation `φ –TG(s¹)– p`,
//!   `p –TG(x¹)– q¹`, `p –TG(x⁰)– q⁰`, `φ –TG(s⁰)– r`, `r –TG(y¹)– q¹`,
//!   `r –TG(y⁰)– q⁰`; hold the same tree from ground with the data wires
//!   swapped (`0 –TG(s¹)– u`, `u –TG(x⁰)– q¹`, `u –TG(x¹)– q⁰`, and `v` on
//!   `s⁰` and `y`); a helper clamp on `č` from each of the six nodes to
//!   ground.
//! - **XOR** `q = a ⊕ b` (30 FETs): the mux with `s = a`, `x = ¬b`, `y = b`.
//! - **AND** `q = a ∧ b` (26 FETs): the mux with `x = b` and `y = 0`, its
//!   `y` arm an always-on T-gate (`r` to `q⁰`, `v` to `q¹`).
//!
//! In every tuple the clock charges exactly one output, the activation node
//! of the selected arm and one node of the other arm (which follows the
//! charged output through its data T-gate); the other three sit on ground.
//!
//! **Null inputs.** The hold tree's T-gates conduct through their PMOS when
//! both wires of an input rest at 0, so a stage of these gates reading an
//! input with no value would join its clock to ground through `p`, `q` and
//! `u`: [`check_inputs`] refuses such a chain (it inspects explicit `values`
//! from wave `−1` onward, which covers every chain up to depth `~8` such as
//! `lal2_prefix`).
//!
//! **Temperature tradeoff (`125 °C`).** At `TT 25 °C` (`10 MHz SRAM 0.70 V`),
//! `SymTree` cuts slice energy by `15.6%` (lifting adiabatic gain `G` from
//! `71.98` to `73.35`) and `C_T` by `11.5%`, while improving `used()` at every
//! corner (`TT 25 °C`, `SS −40 °C`, `FF 125 °C`, `SS 125 °C`). At `125 °C`,
//! where `10 MHz` 7 nm FinFET cells are leakage-limited, `SymTree` draws
//! `+24–27%` more net energy than plain because its full-TG hold tree,
//! `x ≠ y` cross-charging, and direct-to-ground clamps expose `~30.5%` more
//! unstacked `V_ds = Vdd` OFF FETs.

use crate::clocks;
use crate::lal2;
use crate::lal2_chain::{Chain, Kind, Op, control, polarity, wire};
use crate::s2lal_gates::{Netlist, Rails};

/// FETs per gate: AND, XOR, mux.
pub const FETS: [(Op, usize); 3] = [(Op::And, 26), (Op::Xor, 30), (Op::Mux, 30)];

/// The always-conducting T-gate control (`vdd` on the NMOS, ground on the
/// PMOS).
fn always() -> Rails {
    Rails {
        hat: "vdd".into(),
        cup: "0".into(),
    }
}

/// The six nodes of a gate with output base `base`: `[p, r, u, v, q⁰, q¹]`.
pub fn nodes(base: &str) -> [String; 6] {
    [
        format!("{base}_p"),
        format!("{base}_r"),
        format!("{base}_u"),
        format!("{base}_v"),
        wire(base, 0),
        wire(base, 1),
    ]
}

/// The shared tree on phase `ph`: arm `p` selected by `s1` steering the
/// clock to `q¹` on `x1` or `q⁰` on `x0`, arm `r` selected by `s0` likewise
/// on `y1`/`y0`; the hold tree from ground with each arm's data controls
/// swapped; the helper clamps.
fn tree(
    n: &mut Netlist,
    ph: usize,
    [s1, s0]: [&Rails; 2],
    x: [&Rails; 2],
    y: [&Rails; 2],
    b: &str,
) {
    let [p, r, u, v, q0, q1] = nodes(b);
    let clk = clocks::hat(ph);
    let ([x1, x0], [y1, y0]) = (x, y);
    n.tg(&clk, &p, s1);
    n.tg(&p, &q1, x1);
    n.tg(&p, &q0, x0);
    n.tg(&clk, &r, s0);
    n.tg(&r, &q1, y1);
    n.tg(&r, &q0, y0);
    n.tg("0", &u, s1);
    n.tg(&u, &q1, x0);
    n.tg(&u, &q0, x1);
    n.tg("0", &v, s0);
    n.tg(&v, &q1, y0);
    n.tg(&v, &q0, y1);
    let cl = lal2::clamp(ph);
    for x in [&p, &r, &u, &v, &q0, &q1] {
        n.nfet(x, &cl, "0");
    }
}

/// The mux `q = s ? x : y` on phase `ph` (30 FETs).
pub fn mux(n: &mut Netlist, ph: usize, s: &str, x: &str, y: &str, base: &str) {
    let c = |i: &str, l: u8| control(i, l);
    let sel = [&c(s, 1), &c(s, 0)];
    tree(n, ph, sel, [&c(x, 1), &c(x, 0)], [&c(y, 1), &c(y, 0)], base);
}

/// The XOR `q = a ⊕ b` on phase `ph` (30 FETs): the mux `a ? ¬b : b`.
pub fn xor(n: &mut Netlist, ph: usize, a: &str, b: &str, base: &str) {
    let c = |i: &str, l: u8| control(i, l);
    let sel = [&c(a, 1), &c(a, 0)];
    tree(n, ph, sel, [&c(b, 0), &c(b, 1)], [&c(b, 1), &c(b, 0)], base);
}

/// The AND `q = a ∧ b` on phase `ph` (26 FETs): the mux `a ? b : 0`, whose
/// constant arm is one always-on T-gate per tree.
pub fn and(n: &mut Netlist, ph: usize, a: &str, b: &str, base: &str) {
    let [p, r, u, v, q0, q1] = nodes(base);
    let clk = clocks::hat(ph);
    let c = |l: u8| [control(a, l), control(b, l)];
    let ([a1, b1], [a0, b0], on) = (c(1), c(0), always());
    n.tg(&clk, &p, &a1);
    n.tg(&p, &q1, &b1);
    n.tg(&p, &q0, &b0);
    n.tg(&clk, &r, &a0);
    n.tg(&r, &q0, &on);
    n.tg("0", &u, &a1);
    n.tg(&u, &q1, &b0);
    n.tg(&u, &q0, &b1);
    n.tg("0", &v, &a0);
    n.tg(&v, &q1, &on);
    let cl = lal2::clamp(ph);
    for x in [&p, &r, &u, &v, &q0, &q1] {
        n.nfet(x, &cl, "0");
    }
}

/// Add the shared-tree gate of `op` on phase `ph` reading `ins` (stage
/// inputs, `~x` a complement) and driving both wires of `base`; `false`
/// (nothing added) for the ops without one (a buffer and a select keep
/// their per-wire gates, [`Op::build`]).
pub fn build(op: Op, n: &mut Netlist, ph: usize, ins: &[String], base: &str) -> bool {
    match op {
        Op::And => and(n, ph, &ins[0], &ins[1], base),
        Op::Xor => xor(n, ph, &ins[0], &ins[1], base),
        Op::Mux => mux(n, ph, &ins[0], &ins[1], &ins[2], base),
        Op::Buf | Op::Select(_) => return false,
    }
    true
}

/// Whether `op` has a shared-tree gate.
pub fn shared(op: Op) -> bool {
    matches!(op, Op::And | Op::Xor | Op::Mux)
}

/// A chain of shared-tree gates must give every input of an AND, XOR or
/// mux stage a value in every wave (see the module notes: a null input
/// shorts the clock to ground through the hold tree).
pub fn check_inputs(chain: &Chain) -> Result<(), String> {
    for s in &chain.signals {
        let Kind::Stage { op, fwd, rev, .. } = &s.kind else {
            continue;
        };
        if !shared(*op) {
            continue;
        }
        for i in fwd.iter().chain(rev) {
            let x = chain.get(polarity(i).0);
            if let Some(w) = x.and_then(|x| x.values.iter().position(Option::is_none)) {
                return Err(format!(
                    "{}: symtree input {i} has no value in wave {}",
                    s.name,
                    w as isize - 1
                ));
            }
        }
    }
    Ok(())
}
