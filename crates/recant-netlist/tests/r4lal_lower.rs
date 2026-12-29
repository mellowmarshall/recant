#![doc = "R4LAL-2W kernel lowering, zero-collision placement, bijective roundtrip, SPICE, and Verilog tests."]

use std::collections::BTreeSet;

use recant_mir::ir::Dir;
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BUTTERFLY, ROT_TOFFOLI4, TOFFOLI4, XOR4, checked, interpret,
};
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::R4lalCellKind;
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
