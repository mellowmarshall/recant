use crate::support::z3;
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_netlist::gates::{Bit, Gate};
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BCAST_MUX4, BUTTERFLY, BUTTERFLY_J, Kernel, MUX4, ROT_TOFFOLI4, TOFFOLI4,
    XOR4,
};
use recant_netlist::netlist::{generate, of_kernel};
use recant_netlist::schedule::schedule;
use recant_smt::cert::Claim;
use recant_smt::model::Val;
use recant_smt::netlist_cert::{self, NetlistError, Outcome};
use recant_smt::netlist_rev::{self, RevGate, RevNetlist};
use recant_spice::lal2_chain::Op;

const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const CHACHA_QSTEP_SRC: &str = "a b d\nprocedure main\n  a += b; d ^= a; d rotl= 16\n";
const ADDER32_SRC: &str = "a b\nprocedure main\n  b += a\n";
const SWAP_SRC: &str = "a b\nprocedure main\n  a <=> b\n";
const COUNTED_LOOP_SRC: &str =
    "x i\nprocedure main\n  from i == 0 do x ^= 5; x rotl= 1 loop i += 1 until i == 3\n";

const ALL_KERNELS: [Kernel; 10] = [
    ADDER2,
    ADDER,
    AND4,
    XOR4,
    MUX4,
    TOFFOLI4,
    BCAST_MUX4,
    ROT_TOFFOLI4,
    BUTTERFLY,
    BUTTERFLY_J,
];

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i64;
    for line in s.lines() {
        if line.trim_start().starts_with(';') {
            continue;
        }
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

fn read_x_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("x{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("x_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

fn inplace_swap_rev(width: usize) -> RevNetlist {
    let var_wires = vec![(0..width).collect(), (width..2 * width).collect()];
    let gates = (0..width)
        .map(|b| RevGate::Swap { a: b, b: width + b })
        .collect();
    RevNetlist {
        width,
        vars: 2,
        total_wires: 2 * width,
        out_wires: var_wires.clone(),
        var_wires,
        ancilla_wires: Vec::new(),
        gates,
    }
}

#[test]
fn netlist_certificates_generate_balanced_qf_bv_queries() {
    let mut saw_not = false;
    let mut saw_cnot = false;
    let mut saw_toffoli = false;
    let mut saw_fredkin = false;

    for k in ALL_KERNELS {
        let (m, net) = of_kernel(&k).expect("kernel netlist");
        let zero = k.zero_vars(&m).expect("zero vars");
        let c = wf::check(&m).expect("wf");

        let cert = netlist_cert::certificate(&c, &net, &zero, k.name).expect("graph cert");
        assert_eq!(cert.claim, Claim::Netlist, "{}", k.name);
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"), "{}", k.name);
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2, "{}", k.name);
        assert!(balanced_parens(&cert.query), "{}", k.name);

        let sched = schedule(&net);
        let scert = netlist_cert::scheduled_certificate(&c, &net, &sched, &zero, k.name)
            .expect("scheduled cert");
        assert_eq!(scert.claim, Claim::Netlist, "{}", k.name);
        assert!(balanced_parens(&scert.query), "{}", k.name);

        let rev = netlist_rev::from_netlist(&net).expect("bennett rev");
        for g in &rev.gates {
            match g {
                RevGate::Not { .. } => saw_not = true,
                RevGate::Cnot { .. } => saw_cnot = true,
                RevGate::Toffoli { .. } => saw_toffoli = true,
                RevGate::Fredkin { .. } => saw_fredkin = true,
                RevGate::Swap { .. } => {}
            }
        }
        let rcert = netlist_rev::certificate(&c, &rev, &zero, k.name).expect("rev cert");
        assert_eq!(rcert.claim, Claim::Netlist, "{}", k.name);
        assert!(balanced_parens(&rcert.query), "{}", k.name);
    }
    assert!(saw_not && saw_cnot && saw_toffoli && saw_fredkin);

    let swap_m = lower_src(SWAP_SRC);
    let swap_c = wf::check(&swap_m).expect("wf");
    let swap_rev = inplace_swap_rev(4);
    assert!(
        swap_rev
            .gates
            .iter()
            .all(|g| matches!(g, RevGate::Swap { .. }))
    );
    let swap_cert = netlist_rev::certificate(&swap_c, &swap_rev, &[], "swap4").expect("swap cert");
    assert!(balanced_parens(&swap_cert.query));

    let (m_tof, net_tof) = of_kernel(&TOFFOLI4).expect("toffoli");
    let c_tof = wf::check(&m_tof).expect("wf");
    let mut hidden_garbage = netlist_rev::from_netlist(&net_tof).expect("rev");
    hidden_garbage.ancilla_wires.clear();
    assert!(matches!(
        netlist_rev::certificate(&c_tof, &hidden_garbage, &[], "unlisted-ancillas"),
        Err(NetlistError::Malformed(_))
    ));
    let mut dup_wire = netlist_rev::from_netlist(&net_tof).expect("rev");
    dup_wire.var_wires[0][1] = dup_wire.var_wires[0][0];
    assert!(matches!(
        netlist_rev::certificate(&c_tof, &dup_wire, &[], "dup-var-wire"),
        Err(NetlistError::Malformed(_))
    ));
    let mut overlap = netlist_rev::from_netlist(&net_tof).expect("rev");
    overlap.out_wires[0][0] = overlap.var_wires[0][0];
    assert!(matches!(
        netlist_rev::certificate(&c_tof, &overlap, &[], "overlap-io-wire"),
        Err(NetlistError::Malformed(_))
    ));

    let mut short_sched = schedule(&net_tof);
    short_sched.level.pop();
    assert!(matches!(
        netlist_cert::scheduled_certificate(&c_tof, &net_tof, &short_sched, &[], "short-sched"),
        Err(NetlistError::Malformed(_))
    ));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn netlist_proves_real_kernels_and_scheduled_chains_in_z3() {
    let solver = z3();
    for k in ALL_KERNELS {
        let (m, net) = of_kernel(&k).expect("kernel netlist");
        let zero = k.zero_vars(&m).expect("zero vars");
        let c = wf::check(&m).expect("wf");

        let o_graph = netlist_cert::verify(&solver, &c, &net, &zero, k.name)
            .unwrap_or_else(|e| panic!("{}: {e}", k.name));
        assert_eq!(o_graph, Outcome::Proved, "{}: graph", k.name);

        let sched = schedule(&net);
        let o_sched = netlist_cert::verify_scheduled(&solver, &c, &net, &sched, &zero, k.name)
            .unwrap_or_else(|e| panic!("{} scheduled: {e}", k.name));
        assert_eq!(o_sched, Outcome::Proved, "{}: scheduled", k.name);

        let rev = netlist_rev::from_netlist(&net).expect("bennett rev");
        let o_rev = netlist_rev::verify(&solver, &c, &rev, &zero, k.name)
            .unwrap_or_else(|e| panic!("{} rev: {e}", k.name));
        assert_eq!(o_rev, Outcome::Proved, "{}: rev", k.name);
    }

    let lin = lower_src(LINEAR_LAYER);
    let c_lin = wf::check(&lin).expect("wf");
    let net_lin = generate(&lin, 32, &[]).expect("32-bit linear_layer netlist");
    assert_eq!(
        netlist_cert::verify(&solver, &c_lin, &net_lin, &[], "linear-layer32").expect("decided"),
        Outcome::Proved
    );

    let qstep = lower_src(CHACHA_QSTEP_SRC);
    let c_qstep = wf::check(&qstep).expect("wf");
    let net_qstep = generate(&qstep, 32, &[]).expect("32-bit chacha qstep netlist");
    assert_eq!(
        netlist_cert::verify(&solver, &c_qstep, &net_qstep, &[], "chacha-qstep32")
            .expect("decided"),
        Outcome::Proved
    );

    let add32 = lower_src(ADDER32_SRC);
    let c_add32 = wf::check(&add32).expect("wf");
    let net_add32 = generate(&add32, 32, &[]).expect("32-bit Kogge-Stone adder netlist");
    assert_eq!(
        netlist_cert::verify(&solver, &c_add32, &net_add32, &[], "adder32").expect("decided"),
        Outcome::Proved
    );

    let swap_m = lower_src(SWAP_SRC);
    let swap_c = wf::check(&swap_m).expect("wf");
    let swap_net = generate(&swap_m, 4, &[]).expect("swap netlist");
    assert_eq!(
        netlist_cert::verify(&solver, &swap_c, &swap_net, &[], "swap4-graph").expect("decided"),
        Outcome::Proved
    );
    let swap_rev = inplace_swap_rev(4);
    assert_eq!(
        netlist_rev::verify(&solver, &swap_c, &swap_rev, &[], "swap4-rev").expect("decided"),
        Outcome::Proved
    );

    let loop_m = lower_src(COUNTED_LOOP_SRC);
    let loop_c = wf::check(&loop_m).expect("wf");
    let loop_net = generate(&loop_m, 32, &[1]).expect("counted-loop netlist");
    assert_eq!(
        netlist_cert::verify(&solver, &loop_c, &loop_net, &[1], "counted-loop32").expect("decided"),
        Outcome::Proved
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn netlist_corrupted_gate_wire_control_and_ancilla_mutants_are_refuted_by_z3() {
    let solver = z3();

    let (m_add, net_add) = of_kernel(&ADDER).expect("adder");
    let c_add = wf::check(&m_add).expect("wf");
    let mut bad_wire = net_add.clone();
    bad_wire.mid[1].swap(0, 1);
    let o1 =
        netlist_cert::verify(&solver, &c_add, &bad_wire, &[], "adder-wire-swap").expect("decided");
    let Outcome::Refuted(cex1) = o1 else {
        panic!("expected Refuted for swapped output wire, got {o1:?}");
    };
    let x1 = read_x_words(&cex1, m_add.vars.len());
    assert!(bad_wire.verify(&m_add, &[x1]).is_err());

    let mut bad_start = net_add.clone();
    bad_start.start[0][0] = match bad_start.start[0][0] {
        Bit::Node { id, inv } => Bit::Node { id, inv: !inv },
        Bit::Const(b) => Bit::Const(!b),
    };
    let bad_start_sched = schedule(&bad_start);
    let o_start = netlist_cert::verify_scheduled(
        &solver,
        &c_add,
        &bad_start,
        &bad_start_sched,
        &[],
        "sched-bad-start",
    )
    .expect("decided");
    assert!(
        matches!(o_start, Outcome::Refuted(_)),
        "expected Refuted for inverted net.start bit in scheduled cert, got {o_start:?}"
    );

    let (m_tof, net_tof) = of_kernel(&TOFFOLI4).expect("toffoli");
    let c_tof = wf::check(&m_tof).expect("wf");
    let mut bad_gate = net_tof.clone();
    let idx = bad_gate
        .graph
        .nodes
        .iter()
        .position(|n| matches!(n.gate, Gate::Op { op: Op::And, .. }))
        .expect("AND gate");
    if let Gate::Op { op, .. } = &mut bad_gate.graph.nodes[idx].gate {
        *op = Op::Xor;
    }
    let o2 =
        netlist_cert::verify(&solver, &c_tof, &bad_gate, &[], "toffoli-bad-op").expect("decided");
    let Outcome::Refuted(cex2) = o2 else {
        panic!("expected Refuted for corrupted AND->XOR gate, got {o2:?}");
    };
    let x2 = read_x_words(&cex2, m_tof.vars.len());
    assert!(bad_gate.verify(&m_tof, &[x2]).is_err());

    let bad_sched = schedule(&bad_gate);
    let o2_sched = netlist_cert::verify_scheduled(
        &solver,
        &c_tof,
        &bad_gate,
        &bad_sched,
        &[],
        "sched-toffoli-bad-op",
    )
    .expect("decided");
    let Outcome::Refuted(cex2s) = o2_sched else {
        panic!("expected Refuted for scheduled AND->XOR mutant, got {o2_sched:?}");
    };
    let x2s = read_x_words(&cex2s, m_tof.vars.len());
    assert!(bad_gate.verify(&m_tof, &[x2s]).is_err());

    let (m_bfly, net_bfly) = of_kernel(&BUTTERFLY).expect("butterfly");
    let zero_bfly = BUTTERFLY.zero_vars(&m_bfly).expect("zero");
    let c_bfly = wf::check(&m_bfly).expect("wf");
    let mut dirty_ancilla = net_bfly.clone();
    dirty_ancilla.end[zero_bfly[0]] = dirty_ancilla.mid[zero_bfly[0]].clone();
    let o3 = netlist_cert::verify(
        &solver,
        &c_bfly,
        &dirty_ancilla,
        &zero_bfly,
        "dirty-ancilla",
    )
    .expect("decided");
    assert!(
        matches!(o3, Outcome::Refuted(_)),
        "expected Refuted for unrestored ancilla garbage, got {o3:?}"
    );

    let rev_tof = netlist_rev::from_netlist(&net_tof).expect("rev toffoli");
    let mut bad_ctrl = rev_tof.clone();
    let t_idx = bad_ctrl
        .gates
        .iter()
        .position(|g| matches!(g, RevGate::Toffoli { .. }))
        .expect("Toffoli gate");
    if let RevGate::Toffoli { ctrl1, target, .. } = bad_ctrl.gates[t_idx] {
        bad_ctrl.gates[t_idx] = RevGate::Cnot {
            ctrl: ctrl1,
            target,
        };
    }
    let o4 = netlist_rev::verify(&solver, &c_tof, &bad_ctrl, &[], "rev-toffoli-bad-ctrl")
        .expect("decided");
    assert!(
        matches!(o4, Outcome::Refuted(_)),
        "expected Refuted for corrupted Toffoli->CNOT gate, got {o4:?}"
    );

    let mut leaky_ancilla = rev_tof;
    let last_tof = leaky_ancilla
        .gates
        .iter()
        .rposition(|g| matches!(g, RevGate::Toffoli { .. }))
        .expect("uncompute Toffoli");
    leaky_ancilla.gates.remove(last_tof);
    let o5 = netlist_rev::verify(&solver, &c_tof, &leaky_ancilla, &[], "rev-leaky-ancilla")
        .expect("decided");
    assert!(
        matches!(o5, Outcome::Refuted(_)),
        "expected Refuted for dropped uncompute gate leaving ancilla garbage, got {o5:?}"
    );

    let mut unlisted_dirty = leaky_ancilla;
    unlisted_dirty.ancilla_wires.clear();
    assert!(
        netlist_rev::verify(&solver, &c_tof, &unlisted_dirty, &[], "rev-unlisted-dirty").is_err(),
        "clearing ancilla_wires must fail closed, never return Proved"
    );

    let (m_mux, net_mux) = of_kernel(&MUX4).expect("mux");
    let zero_mux = MUX4.zero_vars(&m_mux).expect("zero");
    let c_mux = wf::check(&m_mux).expect("wf");
    let mut bad_fredkin = netlist_rev::from_netlist(&net_mux).expect("rev mux");
    let f_idx = bad_fredkin
        .gates
        .iter()
        .position(|g| matches!(g, RevGate::Fredkin { .. }))
        .expect("Fredkin gate");
    if let RevGate::Fredkin { a, b, .. } = bad_fredkin.gates[f_idx] {
        bad_fredkin.gates[f_idx] = RevGate::Swap { a, b };
    }
    let o6 = netlist_rev::verify(&solver, &c_mux, &bad_fredkin, &zero_mux, "rev-bad-fredkin")
        .expect("decided");
    assert!(
        matches!(o6, Outcome::Refuted(_)),
        "expected Refuted for corrupted Fredkin->SWAP gate, got {o6:?}"
    );
}
