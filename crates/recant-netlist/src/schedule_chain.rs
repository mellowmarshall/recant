use std::collections::HashSet;

use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::{Chain, Kind, Load, Op, Signal};

use crate::gates::{Bit, Gate};
use crate::netlist::Netlist;
use crate::schedule::{Schedule, format_name, name};
use crate::structural::stage_count;

fn input(net: &Netlist, s: &Schedule, b: Bit, j: isize) -> String {
    match b {
        Bit::Node { id, inv } => format_name(net, s, id, j, inv),
        Bit::Const(_) => unreachable!("gates read no constants"),
    }
}

fn signal_count(net: &Netlist, s: &Schedule) -> usize {
    let driven: usize = net
        .graph
        .nodes
        .iter()
        .enumerate()
        .filter(|&(n, _)| s.live[n])
        .map(|(n, node)| {
            usize::from(matches!(node.gate, Gate::Input { .. })) + usize::from(s.last[n].is_some())
        })
        .sum();
    stage_count(net, s).saturating_add(driven)
}

pub(crate) fn build_chain(net: &Netlist, s: &Schedule, waves: Option<&[Vec<u32>]>) -> Chain {
    let vals: Vec<Vec<bool>> = waves
        .map(|ws| ws.iter().map(|x| net.values(x)).collect())
        .unwrap_or_default();
    let mut signals = Vec::with_capacity(signal_count(net, s));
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
        if let Some(m) = s.last[n] {
            if m >= l + 2 {
                for j in l + 1..=m {
                    push(
                        j,
                        Kind::Stage {
                            op: Op::Buf,
                            fwd: vec![name(net, s, n, j - 1)],
                            rev: vec![name(net, s, n, j + 1)],
                            gated: None,
                        },
                    );
                }
            }
            push(m + 1, Kind::Driven);
        }
    }
    signals.sort_by_key(|x| x.level);
    let mut seen = HashSet::new();
    let mut loads = Vec::new();
    for b in net.outputs() {
        if let Bit::Node { id, .. } = b
            && matches!(net.graph.nodes[id].gate, Gate::Op { .. })
            && seen.insert(id)
        {
            let lv = if s.live[id] { s.level[id] } else { 0 };
            loads.push(Load {
                from: name(net, s, id, s.level[id]),
                ph: (lv + 1).rem_euclid(TICKS as isize) as usize,
            });
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::Half;
    use crate::kernels::{
        ADDER, ADDER2, AND4, BCAST_MUX4, BUTTERFLY, BUTTERFLY_J, KERNELS, MUX4, ROT_TOFFOLI4,
        TOFFOLI4, XOR4, adder4_placed, butterfly4_j_placed, butterfly4_placed,
    };
    use crate::netlist::of_kernel;
    use crate::report::{plan, waves};
    use crate::schedule::{chain, halves, schedule};
    use recant_spice::lal2_chain_text;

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
        assert_eq!(depths, [7, 9, 9]);
        let (_, net) = of_kernel(&ADDER).unwrap();
        let s = schedule(&net);
        let c = chain(&net, &s, &(ADDER.vectors)());
        let stages = c.signals.iter().filter(|x| x.kind != Kind::Driven).count();
        assert_eq!(halves(&net, &s).len(), stages);
        assert_eq!((c.signals.len() - stages, s.depth()), (32, 7));
        assert_eq!(c.loads.len(), 7);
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
