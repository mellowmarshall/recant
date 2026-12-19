//! A [`Netlist`] scheduled into the latch-pair stages of
//! [`recant_spice::lal2_chain`]: every gate a stage, every signal on its
//! level, and the copies its readers need.
//!
//! **Levels.** A gate's level is one more than its latest input's (ASAP),
//! so each stage is one tick after its inputs. An input enters (an ideal
//! driver) one level before its first reader.
//!
//! **Copies.** A stage of level `r` reads each input `x` at level `r − 1`
//! (forward gate) and its Bennett copy at level `r + 1` (reverse gate). So
//! `x`, of level `L`, has an instance at every level its readers need.
//! Let `M` be its latest reader's level. If every reader is at `L + 1`,
//! the reverse gates read one copy at `L + 2`; otherwise `x` runs on as a
//! chain of buffer stages at `L + 1 … M`, each reading the one below
//! (forward) and the one above (reverse). The last instance, at `M + 1`,
//! has no reader of its own: it is an ideal **end copy**, as the ideal
//! copies of #20's slice. The outputs of both halves each carry one more
//! stage load, the forward buffer of a reader.
//!
//! **Waves.** Every wave carries a vector, wave −1 too: a 2LAL gate whose
//! input rests (both wires at 0) while its clock ramps passes the clock
//! through both pass PMOS devices, so an empty wave is not a valid state.
//! A signal of level `k` carries wave −2 at `t = 0` when `k > 10`, which a
//! chain cannot state, so the deepest level is at most [`MAX_DEPTH`].

use std::collections::{HashMap, HashSet};

use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::{Chain, Kind, Load, Op, Signal};

use crate::gates::{Bit, Gate, Half};
use crate::netlist::Netlist;

/// The deepest level a chain can start with (see the module notes).
pub const MAX_DEPTH: isize = 10;

/// The levels and copies of a netlist's live nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    /// Whether each node is live (an output depends on it).
    pub live: Vec<bool>,
    /// Each node's level.
    pub level: Vec<isize>,
    /// Each node's latest reader's level (`None`: no reader).
    pub last: Vec<Option<isize>>,
}

impl Schedule {
    /// The instances of node `n` other than itself: `(level, end copy)`.
    pub fn instances(&self, n: usize) -> Vec<(isize, bool)> {
        let (l, Some(m)) = (self.level[n], self.last[n]) else {
            return Vec::new();
        };
        let mut v: Vec<(isize, bool)> = if m >= l + 2 {
            (l + 1..=m).map(|j| (j, false)).collect()
        } else {
            Vec::new()
        };
        v.push((m + 1, true));
        v
    }

    /// The deepest level of any signal.
    pub fn depth(&self) -> isize {
        let n = self.level.len();
        (0..n)
            .filter(|&i| self.live[i])
            .map(|i| self.last[i].map_or(self.level[i], |m| m + 1))
            .max()
            .unwrap_or(0)
    }
}

/// The signal name of node `n`'s instance at level `j` (its own level:
/// the node).
pub fn name(net: &Netlist, s: &Schedule, n: usize, j: isize) -> String {
    let base = match net.graph.nodes[n].gate {
        Gate::Input { var, bit } => format!("{}_{bit}", net.vars[var]),
        Gate::Op { .. } => format!("g{n}"),
    };
    if j == s.level[n] {
        format!("{base}_")
    } else {
        format!("{base}l{j}_")
    }
}

/// The stage input reading bit `b` at level `j` (`~`: its complement).
fn input(net: &Netlist, s: &Schedule, b: Bit, j: isize) -> String {
    match b {
        Bit::Node { id, inv } => format!("{}{}", if inv { "~" } else { "" }, name(net, s, id, j)),
        Bit::Const(_) => unreachable!("gates read no constants"),
    }
}

fn reads(net: &Netlist, n: usize) -> Vec<usize> {
    match &net.graph.nodes[n].gate {
        Gate::Op { ins, .. } => ins
            .iter()
            .filter_map(|b| match b {
                Bit::Node { id, .. } => Some(*id),
                Bit::Const(_) => None,
            })
            .collect(),
        Gate::Input { .. } => Vec::new(),
    }
}

/// The levels and copies of `net`.
pub fn schedule(net: &Netlist) -> Schedule {
    let nodes = &net.graph.nodes;
    let live = net.graph.live(&net.outputs());
    let mut level = vec![0isize; nodes.len()];
    let mut first: Vec<Option<isize>> = vec![None; nodes.len()];
    let mut last: Vec<Option<isize>> = vec![None; nodes.len()];
    for n in (0..nodes.len()).filter(|&n| live[n]) {
        if let Gate::Op { .. } = nodes[n].gate {
            let rs = reads(net, n);
            level[n] = 1 + rs.iter().map(|&i| level[i]).max().unwrap_or(0);
            for i in rs {
                first[i] = Some(first[i].map_or(level[n], |f| f.min(level[n])));
                last[i] = Some(last[i].map_or(level[n], |m| m.max(level[n])));
            }
        }
    }
    for n in (0..nodes.len()).filter(|&n| live[n]) {
        if let Gate::Input { .. } = nodes[n].gate {
            level[n] = first[n].map_or(0, |f| f - 1);
        }
    }
    Schedule { live, level, last }
}

/// The units of `net` in each half: `(signal, half)` for every stage.
pub fn halves(net: &Netlist, s: &Schedule) -> Vec<(String, Half)> {
    let mut v = Vec::new();
    for n in (0..net.graph.nodes.len()).filter(|&n| s.live[n]) {
        let half = net.graph.nodes[n].half;
        if let Gate::Op { .. } = net.graph.nodes[n].gate {
            v.push((name(net, s, n, s.level[n]), half));
        }
        for (j, end) in s.instances(n) {
            if !end {
                v.push((name(net, s, n, j), half));
            }
        }
    }
    v
}

/// The signals of the gate outputs among `bits` (each node once).
pub fn output_names(net: &Netlist, s: &Schedule, bits: &[Bit]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut v: Vec<String> = Vec::new();
    for b in bits {
        if let Bit::Node { id, .. } = *b
            && matches!(net.graph.nodes[id].gate, Gate::Op { .. })
            && seen.insert(id)
        {
            v.push(name(net, s, id, s.level[id]));
        }
    }
    v
}

fn build_chain(net: &Netlist, s: &Schedule, waves: Option<&[Vec<u32>]>) -> Chain {
    let vals: Vec<Vec<bool>> = waves
        .map(|ws| ws.iter().map(|x| net.values(x)).collect())
        .unwrap_or_default();
    let mut signals = Vec::new();
    for n in (0..net.graph.nodes.len()).filter(|&n| s.live[n]) {
        let l = s.level[n];
        let kind = match &net.graph.nodes[n].gate {
            Gate::Input { .. } => Kind::Driven,
            Gate::Op { op, ins } => Kind::Stage {
                op: *op,
                fwd: ins.iter().map(|b| input(net, s, *b, l - 1)).collect(),
                rev: ins.iter().map(|b| input(net, s, *b, l + 1)).collect(),
                gated: None,
            },
        };
        let mut push = |j: isize, kind: Kind| {
            signals.push(Signal {
                name: name(net, s, n, j),
                level: j,
                kind,
                values: vals.iter().map(|v| Some(v[n])).collect(),
            });
        };
        push(l, kind);
        for (j, end) in s.instances(n) {
            let kind = if end {
                Kind::Driven
            } else {
                Kind::Stage {
                    op: Op::Buf,
                    fwd: vec![name(net, s, n, j - 1)],
                    rev: vec![name(net, s, n, j + 1)],
                    gated: None,
                }
            };
            push(j, kind);
        }
    }
    signals.sort_by_key(|x| x.level);
    let levels: HashMap<&str, isize> = signals.iter().map(|x| (x.name.as_str(), x.level)).collect();
    let loads = output_names(net, s, &net.outputs())
        .into_iter()
        .map(|from| {
            let lv = levels.get(from.as_str()).copied().unwrap_or(0);
            Load {
                from,
                ph: (lv + 1).rem_euclid(TICKS as isize) as usize,
            }
        })
        .collect();
    Chain {
        signals,
        loads,
        extras: Vec::new(),
        cycles: waves.map_or(0, |w| w.len().saturating_sub(1)),
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// The chain of `net` over the waves `waves` (one store each, wave −1
/// first), every output loaded.
pub fn chain(net: &Netlist, s: &Schedule, waves: &[Vec<u32>]) -> Chain {
    build_chain(net, s, Some(waves))
}

/// The wave-free structural chain of `net` at arbitrary depth (no SPICE wave
/// evaluation and no [`MAX_DEPTH`] cap).
pub fn structural_chain(net: &Netlist, s: &Schedule) -> Chain {
    build_chain(net, s, None)
}

/// Like [`structural_chain`], refusing fail-closed before allocation if the
/// scheduled netlist exceeds [`crate::structural::MAX_STAGES`].
pub fn try_structural_chain(net: &Netlist, s: &Schedule) -> Result<Chain, String> {
    let stages = crate::structural::stage_count(net, s);
    if stages > crate::structural::MAX_STAGES {
        return Err(format!(
            "scheduled netlist has {stages} stages, exceeding limit {}",
            crate::structural::MAX_STAGES
        ));
    }
    Ok(build_chain(net, s, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::Gate;
    use crate::kernels::{
        ADDER, ADDER2, AND4, BCAST_MUX4, BUTTERFLY, BUTTERFLY_J, KERNELS, MUX4, ROT_TOFFOLI4,
        TOFFOLI4, XOR4, adder4_placed, butterfly4_j_placed, butterfly4_placed,
    };
    use crate::netlist::of_kernel;
    use crate::report::{plan, waves};
    use recant_spice::lal2_chain_text;

    /// Every kernel's chain follows the timing rule and the values (the
    /// reverse gates read Bennett copies one level after the stage); the
    /// adder's counts.
    #[test]
    fn the_chains_follow_the_timing_rule() {
        let mut depths = Vec::new();
        for k in KERNELS {
            let (_, net) = of_kernel(&k).unwrap();
            let s = schedule(&net);
            depths.push(s.depth());
            let c = chain(&net, &s, &(k.vectors)());
            c.check().unwrap_or_else(|e| panic!("{}: {e}", k.name));
            for x in &c.signals {
                if let Kind::Stage { rev, .. } = &x.kind {
                    for r in rev {
                        let lv = c.get(r.trim_start_matches('~')).unwrap().level;
                        assert_eq!(lv, x.level + 1, "{}: {} reads {r}", k.name, x.name);
                    }
                }
            }
        }
        // the complex butterfly's two parts run side by side
        assert_eq!(depths, [7, 9, 9]);
        let (_, net) = of_kernel(&ADDER).unwrap();
        let s = schedule(&net);
        let c = chain(&net, &s, &(ADDER.vectors)());
        let stages = c.signals.iter().filter(|x| x.kind != Kind::Driven).count();
        assert_eq!(halves(&net, &s).len(), stages);
        assert_eq!((c.signals.len() - stages, s.depth()), (32, 7));
        // the 4 sum bits and bits 1–3 of b again (bit 0's is b itself)
        assert_eq!(c.loads.len(), 7);
        // a Bennett copy missing: a reverse gate reads its live input
        let mut bad = c.clone();
        let x = bad
            .signals
            .iter_mut()
            .find(|x| matches!(&x.kind, Kind::Stage { op: Op::Mux, .. }))
            .unwrap();
        if let Kind::Stage { fwd, rev, .. } = &mut x.kind {
            rev[0] = fwd[0].clone();
        }
        assert!(bad.check().unwrap_err().contains("reverse input"));
    }

    /// The one-gate kernels on the real lowering, AND (#1013), XOR and mux
    /// (#1055): each checked against the interpreter, forward and reverse,
    /// on every input; one gate a bit and no other gate in either half
    /// (the reverse half's gate is the forward one, its XOR folded); a
    /// chain of 4 stages of that gate at level 1 and its drivers, whose
    /// text without the test bench's loads is the slice's fixture
    /// `kernels/<name>.chain`.
    #[test]
    fn the_one_gate_kernels_are_one_stage_a_bit() {
        for (k, op, ins, text) in [
            (AND4, Op::And, 2, include_str!("../kernels/and4.chain")),
            (XOR4, Op::Xor, 2, include_str!("../kernels/xor4.chain")),
            (MUX4, Op::Mux, 3, include_str!("../kernels/mux4.chain")),
        ] {
            let (m, net) = of_kernel(&k).unwrap();
            net.verify(&m, &(k.every)()).unwrap();
            let p = plan(&k).unwrap();
            let gates: Vec<(Op, Half)> = (net.graph.nodes.iter())
                .zip(&p.sched.live)
                .filter_map(|(n, live)| match &n.gate {
                    Gate::Op { op, .. } if *live => Some((*op, n.half)),
                    _ => None,
                })
                .collect();
            assert_eq!(gates, [(op, Half::Forward); 4], "{}", k.name);
            let zero = net.vars.iter().position(|v| v == "d").unwrap();
            assert!(net.end[zero].iter().all(|b| *b == Bit::Const(false)));
            let w = waves(&(k.vectors)(), 0, (k.vectors)().len(), &p.sched);
            let mut c = chain(&p.net, &p.sched, &w);
            c.check().unwrap();
            let ops: Vec<(Op, isize)> = (c.signals.iter())
                .filter_map(|x| match &x.kind {
                    Kind::Stage { op, .. } => Some((*op, x.level)),
                    _ => None,
                })
                .collect();
            assert_eq!(ops, [(op, 1); 4], "{}", k.name);
            let n = c.signals.len();
            assert_eq!((n, c.loads.len()), (4 + 2 * 4 * ins, 4), "{}", k.name);
            c.loads.clear();
            let t = lal2_chain_text::write(&c).unwrap();
            assert_eq!(t, text, "{}", k.name);
            assert_eq!(lal2_chain_text::parse(&t), Ok(c));
        }
    }

    /// The Toffoli kernel (#1083) on the real lowering: checked against
    /// the interpreter, forward and reverse, on all 4096 inputs; an AND
    /// and an XOR a bit, both forward; each bit's `a` and `b` entering at
    /// level 0, its AND at level 1 with `c` entering there, its XOR of
    /// `c` and the AND at level 2, and the end copies at levels 2 and 3,
    /// no signal read across bits; its text without the test bench's
    /// loads is the slice's fixture `kernels/toffoli4.chain`.
    #[test]
    fn the_toffoli_kernel_is_an_and_then_an_xor_a_bit() {
        let k = TOFFOLI4;
        let (m, net) = of_kernel(&k).unwrap();
        net.verify(&m, &(k.every)()).unwrap();
        let p = plan(&k).unwrap();
        let gates: Vec<(Op, Half)> = (net.graph.nodes.iter())
            .zip(&p.sched.live)
            .filter_map(|(n, live)| match &n.gate {
                Gate::Op { op, .. } if *live => Some((*op, n.half)),
                _ => None,
            })
            .collect();
        let mut want = [(Op::And, Half::Forward); 8];
        want[4..].fill((Op::Xor, Half::Forward));
        let mut got = gates.clone();
        got.sort_by_key(|g| g.0 == Op::Xor);
        assert_eq!(got, want);
        let w = waves(&(k.vectors)(), 0, (k.vectors)().len(), &p.sched);
        let mut c = chain(&p.net, &p.sched, &w);
        c.check().unwrap();
        assert_eq!(p.sched.depth(), 3);
        let bit = |n: &str| {
            let n = n.trim_start_matches('~');
            (c.signals.iter())
                .find(|x| x.name == n)
                .map(|x| (x.name.clone(), x.level))
                .unwrap()
        };
        let mut rows = 0;
        for x in &c.signals {
            let Kind::Stage { op, fwd, .. } = &x.kind else {
                continue;
            };
            let ins: Vec<(String, isize)> = fwd.iter().map(|f| bit(f)).collect();
            match op {
                Op::And => {
                    assert_eq!(x.level, 1, "{}", x.name);
                    assert!(ins.iter().all(|i| i.1 == 0), "{}: {ins:?}", x.name);
                }
                Op::Xor => {
                    assert_eq!(x.level, 2, "{}", x.name);
                    let and = ins.iter().find(|i| i.0.starts_with('g')).unwrap();
                    let cin = ins.iter().find(|i| i.0.starts_with("c_")).unwrap();
                    assert_eq!((and.1, cin.1), (1, 1), "{}", x.name);
                    rows += 1;
                }
                _ => panic!("{}: {op:?}", x.name),
            }
        }
        assert_eq!(rows, 4);
        let at = |l: isize, kind: bool| {
            (c.signals.iter())
                .filter(|x| x.level == l && (x.kind == Kind::Driven) == kind)
                .count()
        };
        assert_eq!(
            [at(0, true), at(1, true), at(2, true), at(3, true)],
            [8, 4, 8, 8]
        );
        assert_eq!((c.signals.len(), c.loads.len()), (36, 4));
        c.loads.clear();
        let t = lal2_chain_text::write(&c).unwrap();
        assert_eq!(t, include_str!("../kernels/toffoli4.chain"));
        assert_eq!(lal2_chain_text::parse(&t), Ok(c));
    }

    /// The adders placed whole (#1089) on the real lowering: the 2-bit
    /// add `b += a` checked against the interpreter, forward and
    /// reverse, on all 16 inputs, the 4-bit one (#37) on all 256; their
    /// forward sums and Bennett reverse halves in one chain of buffers,
    /// ANDs, XORs and (at 4 bits) muxes, levels of different sizes and
    /// stages read by several; each text without the test bench's loads
    /// (the 4-bit one over [`adder4_placed`]'s vectors) its fixture
    /// `kernels/<name>.chain`.
    #[test]
    fn the_arithmetic_kernels_are_irregular_chains() {
        let count = |c: &Chain, op: Op| {
            (c.signals.iter())
                .filter(|x| matches!(&x.kind, Kind::Stage { op: o, .. } if *o == op))
                .count()
        };
        for (k, v, text, every_len, levels, ops) in [
            (
                ADDER2,
                (ADDER2.vectors)(),
                include_str!("../kernels/adder2.chain"),
                16,
                &[5, 4, 3, 2][..],
                [7, 2, 5, 0],
            ),
            (
                ADDER,
                adder4_placed(),
                include_str!("../kernels/adder4.chain"),
                256,
                &[11, 11, 11, 10, 5, 1][..],
                [30, 2, 13, 4],
            ),
            (
                BUTTERFLY,
                butterfly4_placed(),
                include_str!("../kernels/butterfly4.chain"),
                256,
                &[16, 16, 18, 18, 11, 6, 4, 1][..],
                [45, 5, 31, 9],
            ),
            (
                BUTTERFLY_J,
                butterfly4_j_placed(),
                include_str!("../kernels/butterfly4_j.chain"),
                4128,
                &[32, 32, 36, 36, 22, 12, 8, 2][..],
                [90, 10, 62, 18],
            ),
        ] {
            let (m, net) = of_kernel(&k).unwrap();
            let every = (k.every)();
            assert_eq!(every.len(), every_len, "{}", k.name);
            net.verify(&m, &every).unwrap();
            net.verify(&m, &v).unwrap();
            let s = schedule(&net);
            let mut c = chain(&net, &s, &waves(&v, 0, v.len(), &s));
            c.check().unwrap();
            let at = |l: isize| {
                (c.signals.iter())
                    .filter(|x| x.level == l && x.kind != Kind::Driven)
                    .count()
            };
            let got: Vec<usize> = (1..=levels.len() as isize).map(at).collect();
            assert_eq!(got, levels, "{}", k.name);
            assert_eq!(at(levels.len() as isize + 1), 0, "{}", k.name);
            assert_eq!(
                [Op::Buf, Op::And, Op::Xor, Op::Mux].map(|o| count(&c, o)),
                ops,
                "{}",
                k.name
            );
            let readers = |n: &str| {
                (c.signals.iter())
                    .filter(|x| match &x.kind {
                        Kind::Stage { fwd, .. } => {
                            fwd.iter().any(|f| f.trim_start_matches('~') == n)
                        }
                        _ => false,
                    })
                    .count()
            };
            assert!(c.signals.iter().any(|x| readers(&x.name) > 1), "{}", k.name);
            c.loads.clear();
            let t = lal2_chain_text::write(&c).unwrap();
            assert_eq!(t, text, "{}", k.name);
            assert_eq!(lal2_chain_text::parse(&t), Ok(c));
        }
    }

    /// The kernels whose bit rows share signals (#1086) on the real
    /// lowering: each checked against the interpreter, forward and
    /// reverse, on all 4096 inputs, its live gates all forward; the
    /// broadcast mux a mux a bit at level 1, every one reading `s`'s bit 0
    /// forward and its copy in reverse; the rotated Toffoli an AND a bit
    /// at level 1 and an XOR a bit at level 2, bit `i`'s XOR reading `c_i`
    /// and bit `i − 1`'s AND (mod 4); each text without the test bench's
    /// loads its fixture `kernels/<name>.chain`.
    #[test]
    fn the_cross_row_kernels_share_signals_across_bits() {
        type Row<'a> = (&'a str, Op, isize, &'a [String], &'a [String]);
        for (k, text) in [
            (BCAST_MUX4, include_str!("../kernels/bcast_mux4.chain")),
            (ROT_TOFFOLI4, include_str!("../kernels/rot_toffoli4.chain")),
        ] {
            let (m, net) = of_kernel(&k).unwrap();
            net.verify(&m, &(k.every)()).unwrap();
            let p = plan(&k).unwrap();
            let live = (net.graph.nodes.iter()).zip(&p.sched.live);
            let gates = live.filter(|(n, l)| **l && matches!(n.gate, Gate::Op { .. }));
            assert!(gates.clone().all(|(n, _)| n.half == Half::Forward));
            let w = waves(&(k.vectors)(), 0, (k.vectors)().len(), &p.sched);
            let mut c = chain(&p.net, &p.sched, &w);
            c.check().unwrap();
            let st: Vec<Row> = (c.signals.iter())
                .filter_map(|x| match &x.kind {
                    Kind::Stage { op, fwd, rev, .. } => {
                        Some((x.name.as_str(), *op, x.level, &fwd[..], &rev[..]))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(st.len(), gates.count(), "{}", k.name);
            let bit = |v: &str, i: usize| format!("{v}_{i}_");
            if k.name == BCAST_MUX4.name {
                assert_eq!(st.len(), 4);
                for (i, (_, op, level, fwd, rev)) in st.iter().enumerate() {
                    assert_eq!((*op, *level), (Op::Mux, 1));
                    assert_eq!(fwd, &[bit("s", 0), bit("a", i), bit("b", i)]);
                    assert_eq!(rev[0], "s_0l2_");
                }
            } else {
                assert_eq!((st.len(), p.sched.depth()), (8, 3));
                for (i, (_, op, level, fwd, _)) in st.iter().enumerate() {
                    let b = i % 4;
                    match i < 4 {
                        true => {
                            assert_eq!((*op, *level), (Op::And, 1));
                            assert_eq!(fwd, &[bit("a", b), bit("b", b)]);
                        }
                        false => {
                            assert_eq!((*op, *level), (Op::Xor, 2));
                            assert_eq!(fwd, &[bit("c", b), st[(b + 3) % 4].0.to_string()]);
                        }
                    }
                }
            }
            c.loads.clear();
            let t = lal2_chain_text::write(&c).unwrap();
            assert_eq!(t, text, "{}", k.name);
            assert_eq!(lal2_chain_text::parse(&t), Ok(c));
        }
    }
}
