#![doc = "Exhaustive 4-bit and dense 8-bit verification for modular Mul and in-place shift lowering in R4LAL-2W."]

use recant_netlist::netlist;
use recant_netlist::r4lal_lower::lower_rc_source_r4lal;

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
