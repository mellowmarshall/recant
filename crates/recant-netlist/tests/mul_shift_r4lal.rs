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
