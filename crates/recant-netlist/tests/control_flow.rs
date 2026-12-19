//! Verification of structured R-MIR control flow (`Region::If`, bounded
//! `Region::Loop`), `Graph` hash-consing and `mux` select-identity folding,
//! resource caps (`MAX_NODES`, `MAX_LOOP_TRIPS`, `MAX_BLOCK_STEPS`,
//! `MAX_STAGES`), and real `.rc` control-flow programs.

use std::collections::HashMap;
use std::path::Path;

use recant_ast::runs::{Outcome, runs};
use recant_mir::ir::Module;
use recant_netlist::control::{MAX_BLOCK_STEPS, MAX_LOOP_TRIPS};
use recant_netlist::emit_rc::load_module;
use recant_netlist::gates::{Bit, Gate, Graph, MAX_NODES};
use recant_netlist::netlist::{Netlist, generate};
use recant_netlist::schedule::{halves, schedule, try_structural_chain};
use recant_netlist::structural::{MAX_STAGES, stage_count};
use recant_netlist::verilog::from_schedule;
use recant_spice::lal2_chain::Op;

fn module_from_src(src: &str) -> Module {
    let c = recant_syntax::contracts::parse(src).unwrap();
    recant_mir::lower::lower_contracted(&c).unwrap().0
}

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn assert_clean_verilog(net: &Netlist, top: &str) {
    let sched = schedule(net);
    let stages = stage_count(net, &sched);
    assert!(stages <= MAX_STAGES);
    let ch = try_structural_chain(net, &sched).unwrap();
    let (v, st) = from_schedule(net, &sched, top).unwrap();
    assert_eq!(st.total_stages(), stages);
    assert_eq!(st.total_stages(), halves(net, &sched).len());
    assert_eq!(st.forward_stages + st.reverse_stages, st.total_stages());
    assert_eq!(v.matches("  lal2_").count(), st.total_stages());
    let mut decls: HashMap<&str, usize> = HashMap::with_capacity(ch.signals.len());
    for line in v.lines() {
        let rest = line
            .strip_prefix("  input [1:0] ")
            .or_else(|| line.strip_prefix("  output [1:0] "))
            .or_else(|| line.strip_prefix("  wire [1:0] "));
        if let Some(raw) = rest {
            let sig = raw.trim_end_matches([',', ';']);
            *decls.entry(sig).or_insert(0) += 1;
        }
    }
    assert_eq!(decls.len(), ch.signals.len());
    for x in &ch.signals {
        assert_eq!(decls.get(x.name.as_str()).copied(), Some(1), "{}", x.name);
    }
}

#[test]
fn gates_mux_select_identities_and_hash_cons_hold() {
    let mut g = Graph::default();
    let (s, x, y) = (g.input(0, 0), g.input(1, 0), g.input(2, 0));
    assert_eq!(g.mux(s, !s, s), Bit::Const(false));
    assert_eq!(g.mux(s, s, !s), Bit::Const(true));
    let m1 = g.mux(s, s, y);
    let m2 = g.mux(s, !s, y);
    let m3 = g.mux(s, x, s);
    let m4 = g.mux(s, x, !s);
    assert!(
        !g.nodes
            .iter()
            .any(|n| matches!(n.gate, Gate::Op { op: Op::Mux, .. }))
    );
    for v in 0..8u32 {
        let vals = g.eval(&|var, _| (v >> var) & 1 == 1);
        let [sb, xb, yb] = [0, 1, 2].map(|i| (v >> i) & 1 == 1);
        assert_eq!(m1.value(&vals), if sb { sb } else { yb });
        assert_eq!(m2.value(&vals), if sb { !sb } else { yb });
        assert_eq!(m3.value(&vals), if sb { xb } else { sb });
        assert_eq!(m4.value(&vals), if sb { xb } else { !sb });
    }
    let g2 = g.clone();
    assert_eq!(g, g2);
    assert_eq!(g.and(s, x), g.and(s, x));
}

#[test]
fn statically_total_if_ancilla_flag_and_width_guards_hold() {
    let ancilla_if = module_from_src(
        "c x y flag\n\n\
         procedure main\n\
           if c then\n\
             flag ^= 1;\n\
             x += y\n\
           else\n\
             skip\n\
           fi flag\n",
    );
    let net = generate(&ancilla_if, 32, &[3]).unwrap();
    assert!(
        net.end[3].iter().all(|b| *b == Bit::Const(false)),
        "reverse half flag did not fold to constant 0: {:?}",
        net.end[3]
    );
    net.verify(
        &ancilla_if,
        &[
            vec![0, 10, 20, 0],
            vec![1, 10, 20, 0],
            vec![0x8000_0000, u32::MAX, 1, 0],
        ],
    )
    .unwrap();
    assert_clean_verilog(&net, "ancilla_flag_if");

    assert!(
        generate(&ancilla_if, 32, &[])
            .unwrap_err()
            .contains("exit assertion")
    );

    let nested_if = module_from_src(
        "a b x y\n\n\
         procedure main\n\
           if a == 0 then\n\
             if b < 5 then\n\
               x += y\n\
             else\n\
               x ^= y\n\
             fi b < 5\n\
           else\n\
             y += 3\n\
           fi a == 0\n",
    );
    let n_net = generate(&nested_if, 32, &[]).unwrap();
    n_net
        .verify(
            &nested_if,
            &[
                vec![0, 3, 7, 11],
                vec![0, 5, 7, 11],
                vec![1, 3, 7, 11],
                vec![0x8000_0000, 0xffff_ffff, 1, 2],
            ],
        )
        .unwrap();
    assert_clean_verilog(&n_net, "nested_if");

    let narrow_if = module_from_src(
        "a b x\n\n\
         procedure main\n\
           if (a & 15) == (b & 15) then\n\
             x += 3\n\
           else\n\
             x ^= 5\n\
           fi (a & 15) == (b & 15)\n",
    );
    let w4 = generate(&narrow_if, 4, &[]).unwrap();
    let vecs4: Vec<Vec<u32>> = (0..16u32).map(|i| vec![i, i ^ 1, i]).collect();
    w4.verify(&narrow_if, &vecs4).unwrap();

    let bad_narrow = module_from_src("a x\n\nprocedure main\n  if a then x += 1 else skip fi a\n");
    assert!(
        generate(&bad_narrow, 4, &[])
            .unwrap_err()
            .contains("width 32")
    );

    let bad_narrow_fi =
        module_from_src("a x\n\nprocedure main\n  if (a & 15) then x += 1 else skip fi a\n");
    assert!(
        generate(&bad_narrow_fi, 4, &[])
            .unwrap_err()
            .contains("width 32")
    );

    let local_ok = module_from_src(
        "a b out\n\n\
         procedure main\n\
           local t = a ^ b do\n\
             out += t\n\
           delocal t = a ^ b\n",
    );
    let t_idx = local_ok.vars.iter().position(|v| v == "t").unwrap();
    let l_net = generate(&local_ok, 32, &[t_idx]).unwrap();
    l_net
        .verify(&local_ok, &[vec![0x1234_5678, 0x9abc_def0, 7, 0]])
        .unwrap();
    assert!(
        generate(&local_ok, 32, &[])
            .unwrap_err()
            .contains("exit assertion")
    );
}

#[test]
fn bounded_loops_nested_and_caps_work_and_fail_closed() {
    let combo = module_from_src(
        "c x y\n\n\
         procedure step\n\
           for i = 0 to 2 do\n\
             if c then\n\
               x += y ^ i\n\
             else\n\
               x ^= i\n\
             fi c\n\
           rof\n\n\
         procedure main\n\
           if c then\n\
             call step\n\
           else\n\
             for j = 0 to 1 do\n\
               for k = 0 to 1 do\n\
                 y += j + k\n\
               rof\n\
             rof\n\
           fi c;\n\
           uncall step\n",
    );
    let zeros: Vec<usize> = ["i", "j", "k"]
        .iter()
        .map(|name| combo.vars.iter().position(|v| v == name).unwrap())
        .collect();
    let c_net = generate(&combo, 32, &zeros).unwrap();
    c_net
        .verify(&combo, &[vec![0, 5, 9, 0, 0, 0], vec![1, 5, 9, 0, 0, 0]])
        .unwrap();
    assert_clean_verilog(&c_net, "combo_if_loop");

    let one_trip = module_from_src("x\n\nprocedure main\n  for i = 0 to 0 do x += 7 rof\n");
    let i_idx = one_trip.vars.iter().position(|v| v == "i").unwrap();
    generate(&one_trip, 32, &[i_idx])
        .unwrap()
        .verify(&one_trip, &[vec![3, 0]])
        .unwrap();

    let max_ok = module_from_src(&format!(
        "x\n\nprocedure main\n  for i = 0 to {} do x ^= i rof\n",
        MAX_LOOP_TRIPS - 1
    ));
    let i_idx = max_ok.vars.iter().position(|v| v == "i").unwrap();
    generate(&max_ok, 32, &[i_idx])
        .unwrap()
        .verify(&max_ok, &[vec![0xaa, 0]])
        .unwrap();

    let over_max = module_from_src(&format!(
        "x\n\nprocedure main\n  for i = 0 to {MAX_LOOP_TRIPS} do x ^= i rof\n"
    ));
    let i_idx = over_max.vars.iter().position(|v| v == "i").unwrap();
    let err = generate(&over_max, 32, &[i_idx]).unwrap_err();
    assert!(err.contains("static unroll limit"), "{err}");

    let data_dep =
        module_from_src("i n\n\nprocedure main\n  from i == 0 do i += 1 loop skip until i == n\n");
    let err = generate(&data_dep, 32, &[0]).unwrap_err();
    assert!(err.contains("data-dependent"), "{err}");

    let bad_reentry =
        module_from_src("x\n\nprocedure main\n  from x == 0 do x += 1 loop x -= 1 until x == 2\n");
    let err = generate(&bad_reentry, 32, &[0]).unwrap_err();
    assert!(err.contains("re-entry assertion"), "{err}");

    let deep_empty = module_from_src(
        "x\n\nprocedure main\n\
         for a = 0 to 63 do\n\
           for b = 0 to 63 do\n\
             for c = 0 to 63 do\n\
               skip\n\
             rof\n\
           rof\n\
         rof\n",
    );
    let zeros: Vec<usize> = ["a", "b", "c"]
        .iter()
        .map(|name| deep_empty.vars.iter().position(|v| v == name).unwrap())
        .collect();
    let err = generate(&deep_empty, 32, &zeros).unwrap_err();
    assert!(
        err.contains(&format!("{MAX_BLOCK_STEPS} block steps")),
        "{err}"
    );
}

#[test]
fn real_control_flow_programs_verify_and_unsupported_or_oversized_fail_closed() {
    let root = repo_root();

    let cases: &[(&str, &[&str], &str)] = &[
        ("spec/lang/examples/call_swap.rc", &[], "call_swap"),
        (
            "spec/lang/examples/scoped/bitonic8.rc",
            &[],
            "bitonic8_free",
        ),
        (
            "spec/lang/examples/scoped/bitonic8.rc",
            &["hist"],
            "bitonic8",
        ),
        (
            "spec/lang/examples/scoped/siphash_round.rc",
            &["r", "r_1"],
            "siphash_round",
        ),
        (
            "spec/lang/examples/scoped/param_swap_rot.rc",
            &["t", "r", "w"],
            "param_swap_rot",
        ),
        ("spec/lang/examples/scoped/popcount.rc", &["i"], "popcount"),
        (
            "spec/lang/ed2027/range_totals.rc",
            &["i", "j"],
            "range_totals",
        ),
        (
            "spec/lang/ed2027/static_budgets.rc",
            &["r", "k", "i", "i_1"],
            "static_budgets",
        ),
    ];

    for &(rel, zeros, top) in cases {
        let path = root.join(rel);
        let (src, m) = load_module(&path).unwrap();
        let zero_idx: Vec<usize> = zeros
            .iter()
            .map(|z| {
                m.vars
                    .iter()
                    .position(|v| v == z)
                    .unwrap_or_else(|| panic!("{rel}: missing var {z} in {:?}", m.vars))
            })
            .collect();
        let net = generate(&m, 32, &zero_idx).unwrap_or_else(|e| panic!("{rel} ({top}): {e}"));
        let ok_runs: Vec<(Vec<u32>, Vec<u32>)> = runs(&src)
            .unwrap()
            .into_iter()
            .filter_map(|r| match r.want {
                Outcome::Ok(want) => Some((r.start, want)),
                Outcome::Stop(_) => None,
            })
            .collect();
        assert!(!ok_runs.is_empty(), "{rel}");
        let starts: Vec<Vec<u32>> = ok_runs.iter().map(|(s, _)| s.clone()).collect();
        net.verify(&m, &starts)
            .unwrap_or_else(|e| panic!("{rel} verify: {e}"));
        for (start, want) in &ok_runs {
            let vals = net.values(start);
            assert_eq!(&net.words(&net.mid, &vals), want, "{rel}");
        }
        assert_clean_verilog(&net, top);
    }

    let (_, assert_mod) = load_module(&root.join("spec/lang/examples/assert_call.rc")).unwrap();
    assert!(
        generate(&assert_mod, 32, &[])
            .unwrap_err()
            .contains("exit assertion")
    );

    let (_, clamp_mod) = load_module(&root.join("spec/lang/examples/scoped/clamp_if.rc")).unwrap();
    let clamp_zeros: Vec<usize> = ["s__excess", "s__clipped", "out"]
        .iter()
        .map(|z| clamp_mod.vars.iter().position(|v| v == z).unwrap())
        .collect();
    assert!(
        generate(&clamp_mod, 32, &clamp_zeros)
            .unwrap_err()
            .contains("exit assertion")
    );

    let (_, fib_mod) = load_module(&root.join("spec/lang/examples/fibonacci.rc")).unwrap();
    assert!(
        generate(&fib_mod, 32, &[])
            .unwrap_err()
            .contains("recursive")
    );

    let (_, chacha20_mod) =
        load_module(&root.join("spec/lang/examples/scoped/chacha20_block.rc")).unwrap();
    let r_idx = chacha20_mod.vars.iter().position(|v| v == "r").unwrap();
    let err = generate(&chacha20_mod, 32, &[r_idx]).unwrap_err();
    assert!(
        err.contains(&format!("{MAX_NODES} gate nodes")),
        "expected MAX_NODES cap on chacha20_block: {err}"
    );

    let wide_stages = module_from_src(
        "x c\n\n\
         procedure main\n\
           for i = 0 to 63 do\n\
             c += x & 1;\n\
             x rotr= 1\n\
           rof\n",
    );
    let i_idx = wide_stages.vars.iter().position(|v| v == "i").unwrap();
    let wide_net = generate(&wide_stages, 32, &[i_idx]).unwrap();
    let wide_sched = schedule(&wide_net);
    assert!(stage_count(&wide_net, &wide_sched) > MAX_STAGES);
    let err = try_structural_chain(&wide_net, &wide_sched).unwrap_err();
    assert!(
        err.contains(&format!("exceeding limit {MAX_STAGES}")),
        "expected MAX_STAGES cap: {err}"
    );
}
