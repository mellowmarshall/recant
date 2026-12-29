#![doc = "R4LAL-2W kernel lowering, zero-collision placement, bijective roundtrip, SPICE, and Verilog tests."]

use std::collections::BTreeSet;

use recant_mir::ir::Dir;
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BUTTERFLY, ROT_TOFFOLI4, TOFFOLI4, XOR4, checked, interpret,
};
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_emit::{emit_r4lal_spice, emit_r4lal_verilog};
use recant_netlist::r4lal_lower::{
    lower_kernel_r4lal, lower_rc_source_r4lal, lower_rev_circuit_r4lal,
};
use recant_netlist::r4lal_spice::emit_r4lal_spice_testbench;

#[test]
fn real_rc_kernels_have_zero_lane_stage_collisions_bijective_roundtrip_and_complete_netlists() {
    for k in [ADDER2, ADDER, AND4, XOR4, TOFFOLI4, ROT_TOFFOLI4, BUTTERFLY] {
        let (m, net) = lower_kernel_r4lal(&k).expect("lower kernel");
        let chk = checked(&m).expect("checked rmir");
        net.verify_invariants().expect("bijective invariants");
        assert!(net.zero_garbage, "kernel {} must be zero-garbage", k.name);
        assert_eq!(net.dirty_scratch_bits, 0);
        assert!(net.metrics.useful_logic_ops > 0);

        let mut seen = BTreeSet::new();
        for c in &net.cells {
            for &lane in &c.lanes {
                assert!(
                    seen.insert((lane, c.stage)),
                    "duplicate (lane={lane}, stage={}) in {}",
                    c.stage,
                    k.name
                );
            }
        }

        for vec in (k.vectors)().into_iter().take(16) {
            let want: Vec<u32> = interpret(&chk, Dir::Forward, &vec)
                .expect("rmir fwd")
                .into_iter()
                .map(|w| w & net.mask())
                .collect();
            let got = net.simulate(&vec).expect("r4lal fwd");
            assert_eq!(got, want, "kernel {} fwd {:?}", k.name, vec);
            let rev = net.simulate_reverse(&got).expect("r4lal rev");
            let orig_masked: Vec<u32> = vec.iter().map(|w| w & net.mask()).collect();
            assert_eq!(rev, orig_masked, "kernel {} rev {:?}", k.name, vec);
        }

        let verilog = emit_r4lal_verilog(&net, k.name).expect("r4lal verilog");
        assert!(verilog.contains("always @(*) begin"));
        assert!(!verilog.contains("\n);\nendmodule"));

        let spice = emit_r4lal_spice(&net, k.name);
        for kind in R4lalCellKind::ALL {
            assert!(spice.contains(&format!(".subckt {}", kind.cell_name())));
        }
        assert!(spice.contains("nmos_3p3"));
        assert!(spice.contains("pmos_3p3"));
        assert!(spice.contains(&format!(".subckt {} p0 p1 p2 p3 vdd vss", k.name)));
        assert!(spice.contains(&format!(".ends {}", k.name)));

        let seed = vec![false; net.inputs.len()];
        let tb_fwd = emit_r4lal_spice_testbench(&net, k.name, "* pdk\n", 1.9, 1.0e6, false, &seed)
            .expect("fwd tb");
        assert!(tb_fwd.contains("X_sink_p0"));
        let tb_rev = emit_r4lal_spice_testbench(&net, k.name, "* pdk\n", 1.9, 1.0e6, true, &seed)
            .expect("rev tb");
        assert!(tb_rev.contains("v_in_0_h"));
        if !net.scratch_outputs.is_empty() {
            assert!(spice.contains("scr_out_0_h"));
            assert!(tb_rev.contains("v_scr_in_0_h"));
        }
    }
}

#[test]
fn inv_not_swap_and_cuccaro_maj_verify_forward_reverse_and_dirty_scratch() {
    let rev = RevCircuit::from_gates(
        vec!["a".into(), "b".into(), "c".into()],
        1,
        vec![],
        0,
        vec![
            RevGate::Not { target: 0 },
            RevGate::Cnot {
                control: 0,
                target: 1,
            },
            RevGate::Cnot {
                control: 0,
                target: 2,
            },
            RevGate::Toffoli {
                control1: 1,
                control2: 2,
                target: 0,
            },
            RevGate::Swap { a: 1, b: 2 },
            RevGate::Not { target: 2 },
        ],
    )
    .expect("rev circuit");
    let net = lower_rev_circuit_r4lal(&rev, "inv_maj_swap").expect("lower");
    net.verify_invariants().expect("invariants");
    assert_eq!(net.metrics.kind_counts.get(&R4lalCellKind::Inv), Some(&2));
    assert_eq!(
        net.metrics.kind_counts.get(&R4lalCellKind::CuccaroMaj),
        Some(&1)
    );

    for bits in 0..8u32 {
        let (a, b, c) = (bits & 1, (bits >> 1) & 1, (bits >> 2) & 1);
        let got = net.simulate(&[a, b, c]).expect("fwd");
        let na = a ^ 1;
        let maj = (na & b) | (na & c) | (b & c);
        assert_eq!(got, vec![maj, na ^ c, (na ^ b) ^ 1]);
        assert_eq!(net.simulate_reverse(&got).expect("rev"), vec![a, b, c]);
    }

    let src = "a b c\n\nprocedure main\n  b ^= a;\n  c ^= a;\n  a ^= b & c\n";
    let (m, inline_net) = lower_rc_source_r4lal("maj_inline", src, 2, &[]).expect("inline rc");
    let chk = checked(&m).expect("checked");
    for a in 0..4u32 {
        for b in 0..4u32 {
            let got = inline_net.simulate(&[a, b, 1]).expect("sim");
            assert_eq!(got, interpret(&chk, Dir::Forward, &[a, b, 1]).unwrap());
            assert_eq!(inline_net.simulate_reverse(&got).unwrap(), vec![a, b, 1]);
        }
    }
}

#[test]
fn wide_clamp_requires_every_scratch_bit_to_return_to_zero() {
    let src = include_str!("../kernels/transformer/branchless_relu_clamp.rc");
    let (module, clean) = lower_rc_source_r4lal("clamp", src, 16, &[]).unwrap();
    assert!(!clean.scratch_inputs.is_empty());
    assert!(clean.zero_garbage);
    let mut circuit = recant_netlist::optical_synth::synthesize_module(&module, 16, &[]).unwrap();
    circuit.gates.push(RevGate::Cnot {
        control: 15,
        target: circuit.store_bits(),
    });
    let dirty = lower_rev_circuit_r4lal(&circuit, "missing_uncompute").unwrap();
    assert!(!dirty.zero_garbage);
    assert_eq!(dirty.dirty_scratch_bits, 1);
    assert!(dirty.simulate(&[0x8000, 0, 0]).is_err());
    assert!(dirty.simulate(&[0x7fff, 0, 0]).is_ok());
}

fn cnot(control: usize, target: usize) -> RevGate {
    RevGate::Cnot { control, target }
}

fn toffoli(control1: usize, control2: usize, target: usize) -> RevGate {
    RevGate::Toffoli {
        control1,
        control2,
        target,
    }
}

fn lower_wide(scratch: usize, gates: Vec<RevGate>) -> R4lalNetlist {
    let circuit = RevCircuit::from_gates(vec!["v".into()], 13, vec![], scratch, gates).unwrap();
    lower_rev_circuit_r4lal(&circuit, "wide").unwrap()
}

#[test]
fn symbolic_scratch_proof_agrees_with_simulation_for_every_three_bit_cell() {
    let [x, y, z] = [13, 14, 15];
    let fredkin = RevGate::Fredkin {
        control: x,
        a: y,
        b: z,
    };
    let cells = [
        (R4lalCellKind::Toffoli, vec![toffoli(x, y, z)]),
        (R4lalCellKind::Fredkin, vec![fredkin]),
        (
            R4lalCellKind::CuccaroMaj,
            vec![cnot(x, y), cnot(x, z), toffoli(y, z, x)],
        ),
        (
            R4lalCellKind::CuccaroUma,
            vec![toffoli(y, z, x), cnot(x, z), cnot(z, y)],
        ),
        (R4lalCellKind::Mux, vec![cnot(y, z), toffoli(x, z, y)]),
    ];
    for (kind, cell) in cells {
        for pattern in 0..8 {
            let set = (0..3).filter(|k| pattern >> k & 1 == 1);
            let mut gates: Vec<RevGate> = set.map(|k| RevGate::Not { target: 13 + k }).collect();
            gates.extend(&cell);
            let net = lower_wide(3, gates);
            assert_eq!(net.metrics.kind_counts.get(&kind), Some(&1));
            let (_, scratch) = net.simulate_with_scratch(&[0]).unwrap();
            let ones = scratch.iter().filter(|&&bit| bit).count();
            assert_eq!(net.dirty_scratch_bits, ones, "{kind:?} {pattern:03b}");
        }
    }
}

#[test]
fn fused_uma_and_mux_outputs_are_proven_to_uncompute_symbolically() {
    let [x, y, z, s0, s1, s2] = [0, 1, 2, 13, 14, 15];
    let uma = vec![
        toffoli(y, z, x),
        cnot(x, z),
        cnot(z, y),
        cnot(x, s0),
        cnot(y, s1),
        cnot(z, s2),
        cnot(z, y),
        cnot(x, z),
        toffoli(z, y, x),
        cnot(x, s0),
        toffoli(y, z, s0),
        cnot(z, s2),
        cnot(x, s2),
        toffoli(z, y, s2),
        cnot(y, s1),
        cnot(z, s1),
        cnot(x, s1),
        toffoli(y, z, s1),
    ];
    let mux = |c1, c2| {
        vec![
            cnot(y, z),
            toffoli(c1, c2, y),
            cnot(y, s0),
            cnot(z, s1),
            toffoli(c1, c2, y),
            cnot(y, s0),
            toffoli(c1, c2, s0),
            cnot(y, z),
            cnot(z, s1),
            cnot(y, s1),
        ]
    };
    for (kind, scratch, gates) in [
        (R4lalCellKind::CuccaroUma, 3, uma),
        (R4lalCellKind::Mux, 2, mux(x, z)),
        (R4lalCellKind::Mux, 2, mux(z, x)),
    ] {
        let clean = lower_wide(scratch, gates.clone());
        assert!(clean.metrics.kind_counts.contains_key(&kind));
        assert!(clean.zero_garbage, "{kind:?} {}", clean.dirty_scratch_bits);
        for v in 0..8 {
            assert_eq!(clean.simulate(&[v]).unwrap(), [v]);
        }
        let dirty = lower_wide(scratch, gates[..gates.len() - 1].to_vec());
        assert_eq!((dirty.zero_garbage, dirty.dirty_scratch_bits), (false, 1));
        assert!((0..8).any(|v| dirty.simulate(&[v]).is_err()));
    }
}

#[test]
fn staged_arithmetic_is_exact_and_clears_its_carry_lanes() {
    let text = "a b c z\n\nprocedure main\n  b += a;\n  c -= b;\n  a += c & 6;\n  \
                b -= (a ^ c) + 3;\n  c += z;\n  z += b & ~1 & 7;\n  a -= 1";
    let text = text.replace("~1", "0xfffffffe");
    for width in 1..=4usize {
        for zero in [&[][..], &["z"][..]] {
            let (_, net) = lower_rc_source_r4lal("arith", &text, width, zero).unwrap();
            assert!(net.zero_garbage && net.dirty_scratch_bits == 0);
            let mask = net.mask();
            let bits = (4 - zero.len()) * width;
            let step = if bits > 12 { 41 } else { 1 };
            for v in (0..1u32 << bits).step_by(step) {
                let mut x: Vec<u32> = (0..4).map(|k| (v >> (k * width)) & mask).collect();
                if !zero.is_empty() {
                    x[3] = 0;
                }
                let [mut a, mut b, mut c, mut z] = [x[0], x[1], x[2], x[3]];
                b = b.wrapping_add(a);
                c = c.wrapping_sub(b);
                a = a.wrapping_add(c & 6);
                b = b.wrapping_sub((a ^ c).wrapping_add(3));
                c = c.wrapping_add(z);
                z = z.wrapping_add(b & 6);
                a = a.wrapping_sub(1);
                let want: Vec<u32> = [a, b, c, z].iter().map(|w| w & mask).collect();
                let out = net.simulate(&x).unwrap();
                assert_eq!(out, want, "w={width} zero={zero:?} {x:?}");
                assert_eq!(net.simulate_reverse(&out).unwrap(), x);
            }
        }
    }
}

#[test]
fn complements_never_change_the_useful_logic_op_count() {
    let not = |target| RevGate::Not { target };
    let lower = |gates: Vec<RevGate>| {
        let vars = vec!["a".into(), "b".into()];
        let circuit = RevCircuit::from_gates(vars, 4, vec![], 1, gates).unwrap();
        lower_rev_circuit_r4lal(&circuit, "ops").unwrap()
    };
    let [a, b, carry] = [0, 4, 8];
    let mut add = Vec::new();
    let lane = |k: usize| if k == 0 { carry } else { a + k - 1 };
    for k in 0..4 {
        add.extend([cnot(a + k, b + k), cnot(a + k, lane(k))]);
        add.push(toffoli(b + k, lane(k), a + k));
    }
    for k in (0..4).rev() {
        add.push(toffoli(b + k, lane(k), a + k));
        add.extend([cnot(a + k, lane(k)), cnot(lane(k), b + k)]);
    }
    let flip: Vec<RevGate> = (b..b + 4).map(not).collect();
    let subtract = [&flip[..], &add, &flip].concat();
    let everywhere: Vec<RevGate> = add.iter().flat_map(|&g| [not(b), g, not(a + 3)]).collect();
    let (plain, wrapped) = (lower(add), lower(subtract));
    let inverters = |net: &R4lalNetlist| {
        let kinds = &net.metrics.kind_counts;
        kinds.get(&R4lalCellKind::Inv).copied()
    };
    assert_eq!((inverters(&plain), inverters(&wrapped)), (None, Some(8)));
    assert!(wrapped.metrics.transistor_count > plain.metrics.transistor_count);
    for x in 0..16 {
        for y in 0..16 {
            assert_eq!(plain.simulate(&[x, y]).unwrap(), [x, (x + y) & 15]);
            let less = y.wrapping_sub(x) & 15;
            assert_eq!(wrapped.simulate(&[x, y]).unwrap(), [x, less]);
        }
    }
    let ops = |net: &R4lalNetlist| net.metrics.useful_logic_ops;
    let (cells, cancelled_at_top_bit) = (4 + 4, 2 + 2);
    let want = 3 * cells - cancelled_at_top_bit;
    for net in [plain, wrapped, lower(everywhere)] {
        assert_eq!(ops(&net), want);
    }

    let padded = [cnot(a, b), not(a), cnot(a, b), not(a)].repeat(8);
    assert_eq!(ops(&lower(padded)), 0);
    assert_eq!(ops(&lower(flip)), 0);
    for width in 1..=8 {
        let rc = |op| {
            let text = format!("a b\n\nprocedure main\n  b {op} a");
            ops(&lower_rc_source_r4lal("ops", &text, width, &[]).unwrap().1)
        };
        assert_eq!(rc("+="), rc("-="), "w={width}");
    }
}
