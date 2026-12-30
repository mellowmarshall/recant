#![doc = "Exhaustive 4-bit and dense 8-bit verification for modular Mul, shift lowering, scratch proof, and canonical useful_ops in R4LAL-2W."]

use recant_netlist::gates::{Bit, Graph, MAX_NODES};
use recant_netlist::netlist;
use recant_netlist::optical::RevGate;
use recant_netlist::optical_synth::synthesize_module;
use recant_netlist::prefix;
use recant_netlist::r4lal_lower::{lower_rc_source_r4lal, lower_rev_circuit_r4lal};

#[test]
fn inplace_left_shift_add_sub_xor_matches_exact_modular_arithmetic_and_reverses() {
    for k in 0..=5usize {
        for (tag, op) in [("add", "+="), ("sub", "-="), ("xor", "^=")] {
            let src = format!("x y\n\nprocedure main\n  y {op} x << {k}\n");
            let (m, net4) = lower_rc_source_r4lal(&format!("sh4_{tag}_{k}"), &src, 4, &[]).unwrap();
            assert!(net4.zero_garbage && net4.dirty_scratch_bits == 0);
            let mut vecs4 = Vec::with_capacity(256);
            for x in 0..16u32 {
                for y in 0..16u32 {
                    let out = net4.simulate(&[x, y]).unwrap();
                    let shifted = if k >= 4 { 0 } else { (x << k) & 0xf };
                    let want_y = match op {
                        "+=" => y.wrapping_add(shifted) & 0xf,
                        "-=" => y.wrapping_sub(shifted) & 0xf,
                        _ => (y ^ shifted) & 0xf,
                    };
                    assert_eq!(out, vec![x, want_y], "w=4 {op} << {k}: x={x} y={y}");
                    assert_eq!(net4.simulate_reverse(&out).unwrap(), vec![x, y]);
                    vecs4.push(vec![x, y]);
                }
            }
            let nl4 = netlist::generate(&m, 4, &[]).unwrap();
            nl4.verify(&m, &vecs4).unwrap();
        }
    }

    let src8 = "x y\n\nprocedure main\n  y += x << 1;\n  y -= x << 2;\n  y ^= x << 3\n";
    let (m8, net8) = lower_rc_source_r4lal("sh8_mix", src8, 8, &[]).unwrap();
    assert!(net8.zero_garbage && net8.dirty_scratch_bits == 0);
    let edges = [0u32, 1, 2, 7, 15, 63, 64, 127, 128, 129, 254, 255];
    let mut vecs8 = Vec::new();
    for &x in &edges {
        for &y in &edges {
            let out = net8.simulate(&[x, y]).unwrap();
            let y1 = y.wrapping_add(x << 1) & 0xff;
            let y2 = y1.wrapping_sub(x << 2) & 0xff;
            let y3 = (y2 ^ (x << 3)) & 0xff;
            assert_eq!(out, vec![x, y3], "w=8 x={x} y={y}");
            assert_eq!(net8.simulate_reverse(&out).unwrap(), vec![x, y]);
            vecs8.push(vec![x, y]);
        }
    }
    netlist::generate(&m8, 8, &[])
        .unwrap()
        .verify(&m8, &vecs8)
        .unwrap();
}

#[test]
fn modular_mul_constant_and_variable_expand_exhaustively_at_4bit_and_densely_at_8bit() {
    for c in [0u32, 1, 2, 3, 5, 6, 7, 11, 13, 15] {
        let src = format!("x y\n\nprocedure main\n  y += x * {c}\n");
        let (m, net4) = lower_rc_source_r4lal(&format!("mul4_{c}"), &src, 4, &[]).unwrap();
        assert!(net4.zero_garbage && net4.dirty_scratch_bits == 0);
        let mut vecs = Vec::with_capacity(256);
        for x in 0..16u32 {
            for y in 0..16u32 {
                let out = net4.simulate(&[x, y]).unwrap();
                let want = y.wrapping_add(x.wrapping_mul(c)) & 0xf;
                assert_eq!(out, vec![x, want], "w=4 c={c} x={x} y={y}");
                assert_eq!(net4.simulate_reverse(&out).unwrap(), vec![x, y]);
                vecs.push(vec![x, y]);
            }
        }
        netlist::generate(&m, 4, &[])
            .unwrap()
            .verify(&m, &vecs)
            .unwrap();
    }

    let var_src = "a b y\n\nprocedure main\n  y += a * b\n";
    let (mv, netv) = lower_rc_source_r4lal("mul4_var", var_src, 4, &[]).unwrap();
    assert!(netv.zero_garbage && netv.dirty_scratch_bits == 0);
    let mut vecs_v = Vec::new();
    for a in 0..16u32 {
        for b in 0..16u32 {
            let y = (a * 3 + b * 5) & 0xf;
            let out = netv.simulate(&[a, b, y]).unwrap();
            let want = y.wrapping_add(a.wrapping_mul(b)) & 0xf;
            assert_eq!(out, vec![a, b, want]);
            assert_eq!(netv.simulate_reverse(&out).unwrap(), vec![a, b, y]);
            vecs_v.push(vec![a, b, y]);
        }
    }
    netlist::generate(&mv, 4, &[])
        .unwrap()
        .verify(&mv, &vecs_v)
        .unwrap();

    let src8 = "x y\n\nprocedure main\n  y -= x * 5\n";
    let (m8, net8) = lower_rc_source_r4lal("mul8_5", src8, 8, &[]).unwrap();
    assert!(net8.zero_garbage && net8.dirty_scratch_bits == 0);
    let samples = [0u32, 1, 3, 17, 64, 127, 128, 200, 255];
    let mut vecs8 = Vec::new();
    for &x in &samples {
        for &y in &samples {
            let out = net8.simulate(&[x, y]).unwrap();
            let want = y.wrapping_sub(x.wrapping_mul(5)) & 0xff;
            assert_eq!(out, vec![x, want], "w=8 x={x} y={y}");
            assert_eq!(net8.simulate_reverse(&out).unwrap(), vec![x, y]);
            vecs8.push(vec![x, y]);
        }
    }
    netlist::generate(&m8, 8, &[])
        .unwrap()
        .verify(&m8, &vecs8)
        .unwrap();
}

#[test]
fn unit_and_shift_taps_beat_general_multiply_in_cells_and_transistors() {
    let (_, unit) =
        lower_rc_source_r4lal("tap_unit", "x y\n\nprocedure main\n  y += x\n", 8, &[]).unwrap();
    let (_, shift) = lower_rc_source_r4lal(
        "tap_shift",
        "x y\n\nprocedure main\n  y += x << 1\n",
        8,
        &[],
    )
    .unwrap();
    let (_, mul) =
        lower_rc_source_r4lal("tap_mul", "x y\n\nprocedure main\n  y += x * 5\n", 8, &[]).unwrap();
    assert!(unit.metrics.transistor_count < mul.metrics.transistor_count);
    assert!(shift.metrics.transistor_count < mul.metrics.transistor_count);
    assert!(shift.metrics.cell_count < mul.metrics.cell_count);
    assert!(shift.metrics.transistor_count < unit.metrics.transistor_count);
}

#[test]
fn prefix_mul_fails_closed_at_node_limit_instead_of_returning_partial_product() {
    let mut g = Graph::default();
    let a: Vec<Bit> = (0..4).map(|b| g.input(0, b)).collect();
    let mut idx = 1usize;
    while g.nodes.len() < MAX_NODES - 1 {
        let _ = g.input(idx, 0);
        idx += 1;
    }
    assert_eq!(g.nodes.len(), MAX_NODES - 1);
    let const_3 = [
        Bit::Const(true),
        Bit::Const(true),
        Bit::Const(false),
        Bit::Const(false),
    ];
    let err_const = prefix::mul(&mut g, &a, &const_3).unwrap_err();
    assert!(err_const.contains("exceeded"), "{err_const}");

    let mut g2 = Graph::default();
    let a2: Vec<Bit> = (0..4).map(|b| g2.input(0, b)).collect();
    let b2: Vec<Bit> = (0..4).map(|b| g2.input(1, b)).collect();
    let mut idx2 = 2usize;
    while g2.nodes.len() < MAX_NODES - 1 {
        let _ = g2.input(idx2, 0);
        idx2 += 1;
    }
    let err_var = prefix::mul(&mut g2, &a2, &b2).unwrap_err();
    assert!(err_var.contains("exceeded"), "{err_var}");
}

#[test]
fn staged_useful_ops_never_exceed_direct_and_wide_scratch_proof_is_sound() {
    let relu_rc = |w: usize| {
        let full = (1u32 << w) - 1;
        let pos = (1u32 << (w - 1)) - 1;
        let sh = w - 1;
        format!(
            "s0 s1 s2 s3 h0 h1 t0 t1\n\
             procedure relu_w(x, dst)\n  dst += (x & 0x{pos:x}) & (((x & 0x{full:x}) >> {sh}) - 1)\n\
             procedure pre\n  t0 += s0;\n  t0 -= s1;\n  t1 += s1;\n  t1 += s0 << 1\n\
             procedure g0\n  call pre;\n  call relu_w(t0, h0);\n  call relu_w(t1, h1);\n  uncall pre\n\
             procedure g1\n  s2 += h0;\n  s3 -= h1;\n  s2 -= h1 << 1;\n  s3 += h0\n\
             procedure main\n  s0 += s2;\n  s1 -= s3;\n  call g0;\n  call g1;\n  uncall g0\n"
        )
    };
    for width in [4usize, 8usize] {
        let src = relu_rc(width);
        let zero = ["h0", "h1", "t0", "t1"];
        let (m, staged) = lower_rc_source_r4lal("relu_block", &src, width, &zero).unwrap();
        let zero_idx: Vec<usize> = zero
            .iter()
            .map(|z| m.vars.iter().position(|v| v == z).unwrap())
            .collect();
        let direct = synthesize_module(&m, width, &zero_idx).unwrap();
        let direct_net = lower_rev_circuit_r4lal(&direct, "relu_direct").unwrap();
        assert!(
            staged.zero_garbage && staged.dirty_scratch_bits == 0,
            "w={width} clean circuit must prove zero_garbage"
        );
        assert!(
            staged.metrics.useful_logic_ops <= direct_net.metrics.useful_logic_ops,
            "w={width}: staged {} > direct {}",
            staged.metrics.useful_logic_ops,
            direct_net.metrics.useful_logic_ops
        );
        assert!(
            staged.metrics.raw_staged_ops >= staged.metrics.useful_logic_ops,
            "w={width}: raw_staged_ops {} < useful_logic_ops {}",
            staged.metrics.raw_staged_ops,
            staged.metrics.useful_logic_ops
        );
        if width == 4 {
            assert!(
                staged.metrics.raw_staged_ops > direct_net.metrics.useful_logic_ops,
                "w=4 relu_rc exposes uncapped raw_staged_ops ({}) > direct ({})",
                staged.metrics.raw_staged_ops,
                direct_net.metrics.useful_logic_ops
            );
        }
        if width == 8 {
            let mut dirty_circ = direct.clone();
            if dirty_circ.scratch_bits == 0 {
                dirty_circ.scratch_bits = 1;
                dirty_circ.total_bits += 1;
            }
            dirty_circ.gates.push(RevGate::Cnot {
                control: 0,
                target: dirty_circ.store_bits(),
            });
            let dirty_net = lower_rev_circuit_r4lal(&dirty_circ, "dirty_wide").unwrap();
            assert!(!dirty_net.zero_garbage);
            assert_eq!(dirty_net.dirty_scratch_bits, 1);
        }
    }
}

#[test]
fn inplace_mul_squaring_and_known_zero_bits_match_exact_modular_arithmetic() {
    let sq_src = "a y\n\nprocedure main\n  y += a * a;\n  y -= a * a\n";
    let (m_sq, net_sq) = lower_rc_source_r4lal("mul4_sq", sq_src, 4, &[]).unwrap();
    assert!(net_sq.zero_garbage && net_sq.dirty_scratch_bits == 0);
    for a in 0..16u32 {
        for y in 0..16u32 {
            assert_eq!(net_sq.simulate(&[a, y]).unwrap(), vec![a, y]);
        }
    }
    let sq1_src = "a y\n\nprocedure main\n  y += a * a\n";
    let (_, net_sq1) = lower_rc_source_r4lal("mul4_sq1", sq1_src, 4, &[]).unwrap();
    assert!(net_sq1.zero_garbage);
    for a in 0..16u32 {
        for y in 0..16u32 {
            let want = y.wrapping_add(a.wrapping_mul(a)) & 0xf;
            let out = net_sq1.simulate(&[a, y]).unwrap();
            assert_eq!(out, vec![a, want]);
            assert_eq!(net_sq1.simulate_reverse(&out).unwrap(), vec![a, y]);
        }
    }

    let masked = "v s aw y\n\n\
        procedure main\n\
          aw ^= ((s & 0x7) & (((s & 0xf) >> 3) - 1)) >> 1;\n\
          y += v * aw;\n\
          aw ^= ((s & 0x7) & (((s & 0xf) >> 3) - 1)) >> 1\n";
    let (_, net_m) = lower_rc_source_r4lal("mul4_masked", masked, 4, &["aw"]).unwrap();
    assert!(net_m.zero_garbage && net_m.dirty_scratch_bits == 0);
    for v in 0..16u32 {
        for s in 0..16u32 {
            let y = (v ^ s) & 0xf;
            let aw = if (s & 8) == 0 { (s & 7) >> 1 } else { 0 };
            let want = y.wrapping_add(v.wrapping_mul(aw)) & 0xf;
            let out = net_m.simulate(&[v, s, 0, y]).unwrap();
            assert_eq!(out, vec![v, s, 0, want], "v={v} s={s}");
            assert_eq!(net_m.simulate_reverse(&out).unwrap(), vec![v, s, 0, y]);
        }
    }
    let _ = m_sq;
}

#[test]
fn fast_useful_logic_ops_matches_quadratic_reference_over_random_circuits() {
    use recant_netlist::optical::RevCircuit;

    fn xor_ct(g: RevGate) -> Option<([Option<usize>; 2], usize)> {
        match g {
            RevGate::Not { target } => Some(([None, None], target)),
            RevGate::Cnot { control, target } => Some(([Some(control), None], target)),
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => Some(([Some(control1), Some(control2)], target)),
            RevGate::Swap { .. } | RevGate::Fredkin { .. } | RevGate::OeoAbsorb { .. } => None,
        }
    }
    fn all_wr(g: RevGate) -> ([Option<usize>; 3], [Option<usize>; 2]) {
        match g {
            RevGate::Not { target } | RevGate::OeoAbsorb { target } => {
                ([Some(target), None, None], [Some(target), None])
            }
            RevGate::Swap { a, b } => ([Some(a), Some(b), None], [Some(a), Some(b)]),
            RevGate::Cnot { control, target } => {
                ([Some(control), Some(target), None], [Some(target), None])
            }
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => (
                [Some(control1), Some(control2), Some(target)],
                [Some(target), None],
            ),
            RevGate::Fredkin { control, a, b } => {
                ([Some(control), Some(a), Some(b)], [Some(a), Some(b)])
            }
        }
    }
    fn commute(a: RevGate, b: RevGate) -> bool {
        if let (Some((ca, ta)), Some((cb, tb))) = (xor_ct(a), xor_ct(b)) {
            let a_hits = cb.into_iter().flatten().any(|x| x == ta);
            let b_hits = ca.into_iter().flatten().any(|x| x == tb);
            return !a_hits && !b_hits;
        }
        let (aa, wa) = all_wr(a);
        let (ab, wb) = all_wr(b);
        let a_hits = wa
            .into_iter()
            .flatten()
            .any(|w| ab.into_iter().flatten().any(|x| w == x));
        let b_hits = wb
            .into_iter()
            .flatten()
            .any(|w| aa.into_iter().flatten().any(|x| w == x));
        !a_hits && !b_hits
    }
    fn same_inv(a: RevGate, b: RevGate) -> bool {
        match (a, b) {
            (RevGate::Not { target: t1 }, RevGate::Not { target: t2 }) => t1 == t2,
            (RevGate::Swap { a: a1, b: b1 }, RevGate::Swap { a: a2, b: b2 }) => {
                (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
            }
            (
                RevGate::Cnot {
                    control: c1,
                    target: t1,
                },
                RevGate::Cnot {
                    control: c2,
                    target: t2,
                },
            ) => c1 == c2 && t1 == t2,
            (
                RevGate::Toffoli {
                    control1: a1,
                    control2: b1,
                    target: t1,
                },
                RevGate::Toffoli {
                    control1: a2,
                    control2: b2,
                    target: t2,
                },
            ) => t1 == t2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)),
            (
                RevGate::Fredkin {
                    control: c1,
                    a: a1,
                    b: b1,
                },
                RevGate::Fredkin {
                    control: c2,
                    a: a2,
                    b: b2,
                },
            ) => c1 == c2 && ((a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)),
            _ => false,
        }
    }
    fn ref_useful(gates: &[RevGate]) -> u64 {
        let mut cur: Vec<RevGate> = gates.to_vec();
        loop {
            let mut next: Vec<RevGate> = Vec::with_capacity(cur.len());
            let mut changed = false;
            let push_or_cancel = |next: &mut Vec<RevGate>, g: RevGate, changed: &mut bool| {
                let mut pos = None;
                let mut ctrl_flips = 0usize;
                for i in (0..next.len()).rev() {
                    if same_inv(next[i], g) {
                        pos = Some(i);
                        break;
                    }
                    if let (RevGate::Not { target: nt }, RevGate::Cnot { control, .. }) =
                        (next[i], g)
                        && nt == control
                    {
                        ctrl_flips += 1;
                        continue;
                    }
                    if !commute(next[i], g) {
                        break;
                    }
                }
                if let Some(i) = pos {
                    next.remove(i);
                    *changed = true;
                    if let RevGate::Cnot { target, .. } = g
                        && ctrl_flips % 2 == 1
                    {
                        let flip = RevGate::Not { target };
                        let mut fpos = None;
                        for j in (0..next.len()).rev() {
                            if same_inv(next[j], flip) {
                                fpos = Some(j);
                                break;
                            }
                            if !commute(next[j], flip) {
                                break;
                            }
                        }
                        if let Some(j) = fpos {
                            next.remove(j);
                        } else {
                            next.push(flip);
                        }
                    }
                } else {
                    next.push(g);
                }
            };
            for g in cur {
                push_or_cancel(&mut next, g, &mut changed);
            }
            cur = next;
            if !changed {
                break;
            }
        }
        cur.into_iter()
            .filter(|g| {
                !matches!(
                    g,
                    RevGate::Not { .. } | RevGate::Swap { .. } | RevGate::OeoAbsorb { .. }
                )
            })
            .count() as u64
    }

    let (_, astra_net) = lower_rc_source_r4lal(
        "astra_polarity",
        "a b t\n\nprocedure main\n  t ^= a & b;\n  a ^= 1;\n  t ^= a & b\n",
        1,
        &[],
    )
    .unwrap();
    assert_eq!(astra_net.metrics.useful_logic_ops, 2);
    assert_eq!(
        astra_net.simulate(&[0, 1, 0]).unwrap(),
        vec![1, 1, 1],
        "t ^= a & b; a ^= 1; t ^= a & b computes t ^= b (non-identity)"
    );

    let indirect = RevCircuit::from_gates(
        vec!["x".into()],
        4,
        vec![],
        0,
        vec![
            RevGate::Toffoli {
                control1: 1,
                control2: 2,
                target: 3,
            },
            RevGate::Cnot {
                control: 0,
                target: 1,
            },
            RevGate::Not { target: 0 },
            RevGate::Cnot {
                control: 0,
                target: 1,
            },
            RevGate::Toffoli {
                control1: 1,
                control2: 2,
                target: 3,
            },
        ],
    )
    .unwrap();
    let indirect_net = lower_rev_circuit_r4lal(&indirect, "indirect").unwrap();
    assert_eq!(indirect_net.metrics.useful_logic_ops, 2);

    let mut rng = 0x5eed_cafe_1234_5678u64;
    let mut next_u = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng as usize
    };
    let n_wires = 6usize;
    for trial in 0..200usize {
        let len = 8 + (next_u() % 28);
        let mut gates = Vec::with_capacity(len * 2);
        for _ in 0..len {
            let a = next_u() % n_wires;
            let mut b = next_u() % n_wires;
            while b == a {
                b = (b + 1) % n_wires;
            }
            let mut c = next_u() % n_wires;
            while c == a || c == b {
                c = (c + 1) % n_wires;
            }
            let g = match next_u() % 5 {
                0 => RevGate::Not { target: a },
                1 => RevGate::Cnot {
                    control: a,
                    target: b,
                },
                2 => RevGate::Toffoli {
                    control1: a,
                    control2: b,
                    target: c,
                },
                3 => RevGate::Swap { a, b },
                _ => RevGate::Fredkin {
                    control: a,
                    a: b,
                    b: c,
                },
            };
            gates.push(g);
        }
        if trial % 2 == 0 {
            let mirror: Vec<RevGate> = gates.iter().rev().copied().collect();
            gates.extend(mirror);
        }
        let circ =
            RevCircuit::from_gates(vec!["x".into()], n_wires, vec![], 0, gates.clone()).unwrap();
        let net = lower_rev_circuit_r4lal(&circ, "rand").unwrap();
        let want = ref_useful(&gates);
        assert_eq!(
            net.metrics.useful_logic_ops, want,
            "trial {trial}: fast {} != ref {want}",
            net.metrics.useful_logic_ops
        );
    }
}
