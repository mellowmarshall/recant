//! The devices of one latch-pair stage of a [`crate::lal2_chain`] chain:
//! its forward and reverse gates (per output wire, or one shared-tree gate
//! for both wires with [`Chain::symtree`], [`crate::lal2_symtree`]), the
//! data-balancing dummies of [`Chain::balanced`] and the enable T-gates.

use crate::clocks::TICKS;
use crate::lal2_chain::{Chain, Kind, Op, Signal, control, internals, wire};
use crate::s2lal_gates::{Netlist, Rails};

/// Add stage signal `s` of `chain` to `n` (nothing for another kind),
/// its outputs on the nodes `out_node` gives for its wires.
pub fn emit(chain: &Chain, n: &mut Netlist, s: &Signal, out_node: &dyn Fn(&str) -> String) {
    let Kind::Stage {
        op,
        fwd,
        rev,
        gated,
    } = &s.kind
    else {
        return;
    };
    let (k, op) = (s.level.rem_euclid(TICKS as isize) as usize, *op);
    let [f, v] = internals(&s.name);
    // the shared-tree gates drive both wires at once; the per-wire loop
    // below adds only what they do not (its order is the stored decks')
    let mut sym = [false; 2];
    if chain.symtree && gated.is_none() {
        for (side, ph, ins, base) in [(0, k, fwd, &f), (1, k + 2, rev, &v)] {
            sym[side] = crate::lal2_symtree::build(op, n, ph, ins, base);
        }
    }
    for l in 0..2u8 {
        let q = Rails {
            hat: out_node(&wire(&s.name, l)),
            cup: String::new(),
        };
        let (rf, rv) = (Rails::of(&f, l), Rails::of(&v, l));
        for (ph, ins, r, side) in [(k, fwd, &rf, 0), (k + 2, rev, &rv, 1)] {
            if sym[side] {
                continue;
            }
            match gated {
                Some(g) => {
                    let clk = Rails {
                        hat: g[side].clone(),
                        cup: String::new(),
                    };
                    let c = control(&ins[0], l);
                    n.buffer_with(&clk, ph, &c, r);
                }
                None => op.build(n, ph, ins, l, r),
            }
            if chain.balanced && gated.is_none() && op != Op::Buf {
                let base = if side == 0 { &f } else { &v };
                let (ins, out) = crate::lal2_balance::dummy(ins, base, l);
                op.build(n, ph, &ins, l, &out);
            }
        }
        n.enable(&Rails::clock(k + TICKS - 1), &rf, &q);
        n.enable(&Rails::clock(k + 3), &rv, &q);
    }
}
