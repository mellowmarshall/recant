//! Pure-Rust verification of wide (up to 32-bit) parallel-prefix arithmetic,
//! logical/comparison operators, acyclic procedure calls, wave-free structural
//! scheduling/Verilog emission, and exact structural counts.

use std::collections::HashMap;
use std::path::Path;

use recant_ast::runs::{Outcome, runs};
use recant_mir::ir::Module;
use recant_netlist::emit_rc::load_module;
use recant_netlist::gates::{Gate, Half};
use recant_netlist::netlist::{Netlist, generate};
use recant_netlist::schedule::{MAX_DEPTH, halves, output_names, schedule, structural_chain};
use recant_netlist::structural::{check_chain, stats};
use recant_netlist::verilog::{from_schedule, is_top_module_name};
use recant_spice::lal2_chain::{Kind, Op};

fn module_from_src(src: &str) -> Module {
    let p = recant_syntax::parse_checked(src).unwrap();
    recant_mir::lower::lower(&p).unwrap()
}

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn max_forward_gate_level(net: &Netlist) -> isize {
    let s = schedule(net);
    net.graph
        .nodes
        .iter()
        .enumerate()
        .filter(|&(n, node)| {
            s.live[n] && node.half == Half::Forward && matches!(node.gate, Gate::Op { .. })
        })
        .map(|(n, _)| s.level[n])
        .max()
        .unwrap_or(0)
}

fn assert_single_declaration_verilog(net: &Netlist, top: &str) {
    let sched = schedule(net);
    let ch = structural_chain(net, &sched);
    let outs = output_names(net, &sched, &net.outputs());
    check_chain(&ch, &outs).unwrap();
    let (v, st) = from_schedule(net, &sched, top).unwrap();
    assert_eq!(st, stats(net, &sched, &ch, outs.len()));
    assert_eq!(st.width, net.width);
    assert_eq!(st.depth, sched.depth());
    assert_eq!(st.outputs, outs.len());
    assert_eq!(st.forward_stages + st.reverse_stages, st.total_stages());
    assert_eq!(st.total_stages(), halves(net, &sched).len());
    let driven = ch.signals.iter().filter(|x| x.kind == Kind::Driven).count();
    assert_eq!(st.inputs + st.end_copies, driven);
    assert_eq!(v.matches("  lal2_").count(), st.total_stages());
    assert!(v.contains(&format!("module {top} (")));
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
        let count = decls.get(x.name.as_str()).copied().unwrap_or(0);
        assert_eq!(count, 1, "signal {} declared {count} times", x.name);
    }
}

#[test]
fn prefix_adder_and_subtractor_are_exact_and_logarithmic() {
    let add_m = module_from_src("a b\n\nprocedure main\n  b += a\n");
    let sub_m = module_from_src("a b\n\nprocedure main\n  b -= a\n");
    let expr_m = module_from_src("a b c\n\nprocedure main\n  c ^= (a + b) - (a - b)\n");

    let pairs5: Vec<Vec<u32>> = (0..32u32)
        .flat_map(|a| (0..32u32).map(move |b| vec![a, b]))
        .collect();
    generate(&add_m, 5, &[])
        .unwrap()
        .verify(&add_m, &pairs5)
        .unwrap();
    generate(&sub_m, 5, &[])
        .unwrap()
        .verify(&sub_m, &pairs5)
        .unwrap();

    let vals8 = [0u32, 1, 2, 15, 16, 127, 128, 254, 255];
    let pairs8: Vec<Vec<u32>> = vals8
        .iter()
        .flat_map(|&a| vals8.iter().map(move |&b| vec![a, b]))
        .collect();
    generate(&add_m, 8, &[])
        .unwrap()
        .verify(&add_m, &pairs8)
        .unwrap();
    generate(&sub_m, 8, &[])
        .unwrap()
        .verify(&sub_m, &pairs8)
        .unwrap();

    let edge32 = [
        0u32,
        1,
        2,
        0x0000_ffff,
        0x0001_0000,
        0x5555_5555,
        0xaaaa_aaaa,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_fffe,
        u32::MAX,
    ];
    let pairs32: Vec<Vec<u32>> = edge32
        .iter()
        .flat_map(|&a| edge32.iter().map(move |&b| vec![a, b]))
        .collect();
    let add32 = generate(&add_m, 32, &[]).unwrap();
    add32.verify(&add_m, &pairs32).unwrap();
    assert_eq!(max_forward_gate_level(&add32), 7);
    assert_single_declaration_verilog(&add32, "add32");

    let sub32 = generate(&sub_m, 32, &[]).unwrap();
    sub32.verify(&sub_m, &pairs32).unwrap();
    assert_eq!(max_forward_gate_level(&sub32), 7);

    let triples32: Vec<Vec<u32>> = edge32
        .iter()
        .flat_map(|&a| edge32.iter().map(move |&b| vec![a, b, a ^ 0x1357_9bdf]))
        .collect();
    generate(&expr_m, 32, &[])
        .unwrap()
        .verify(&expr_m, &triples32)
        .unwrap();

    assert!(generate(&add_m, 0, &[]).unwrap_err().contains("1..=32"));
    assert!(generate(&add_m, 33, &[]).unwrap_err().contains("1..=32"));
    assert!(
        generate(&add_m, 4, &[2])
            .unwrap_err()
            .contains("out of range")
    );
}

#[test]
fn logic_not_eq_lt_match_rmir_and_enforce_width_guards() {
    let m32 = module_from_src(
        "a b r_not r_eq r_lt r_nest\n\n\
         procedure main\n\
           r_not ^= !a;\n\
           r_eq ^= a == b;\n\
           r_lt ^= a < b;\n\
           r_nest ^= !(a == b) ^ !(a < b)\n",
    );
    let net32 = generate(&m32, 32, &[]).unwrap();
    let sample = [
        0u32,
        1,
        2,
        3,
        0x0000_0001,
        0x0000_8000,
        0x7fff_ffff,
        0x8000_0000,
        0x8000_0001,
        0xffff_fffe,
        u32::MAX,
    ];
    let vecs: Vec<Vec<u32>> = sample
        .iter()
        .flat_map(|&a| {
            sample
                .iter()
                .map(move |&b| vec![a, b, 0x55, 0xaa, 0x0f, 0xf0])
        })
        .collect();
    net32.verify(&m32, &vecs).unwrap();

    let vals = net32.values(&[0x7fff_ffff, 0x8000_0000, 0, 0, 0, 0]);
    let mid = net32.words(&net32.mid, &vals);
    assert_eq!(mid[2], 0);
    assert_eq!(mid[3], 0);
    assert_eq!(mid[4], 1);

    let vals_rev = net32.values(&[0x8000_0000, 0x7fff_ffff, 0, 0, 0, 0]);
    let mid_rev = net32.words(&net32.mid, &vals_rev);
    assert_eq!(mid_rev[4], 0);

    let lt_only = module_from_src("a b r\n\nprocedure main\n  r ^= a < b\n");
    let lt_net = generate(&lt_only, 32, &[]).unwrap();
    assert!(max_forward_gate_level(&lt_net) <= 7);

    let narrow_m = module_from_src(
        "a b r1 r2 r3 r4\n\n\
         procedure main\n\
           r1 ^= !(a & 15);\n\
           r2 ^= (a & 15) == (b & 15);\n\
           r3 ^= (a & 7) < (b & 7);\n\
           r4 ^= !((a & 15) == (b & 15)) ^ (!(a & 15) >> 1)\n",
    );
    let every4: Vec<Vec<u32>> = (0..16u32)
        .flat_map(|a| (0..16u32).map(move |b| vec![a, b, 3, 5, 9, 12]))
        .collect();
    generate(&narrow_m, 4, &[])
        .unwrap()
        .verify(&narrow_m, &every4)
        .unwrap();

    let lt1 = module_from_src("a b r\n\nprocedure main\n  r ^= (a & 1) < (b & 1)\n");
    let every1 = vec![vec![0, 0, 0], vec![0, 1, 0], vec![1, 0, 0], vec![1, 1, 0]];
    generate(&lt1, 1, &[])
        .unwrap()
        .verify(&lt1, &every1)
        .unwrap();

    for bad_expr in [
        "!a",
        "a == b",
        "a < b",
        "(a & 31) == (b & 15)",
        "(a & 15) < b",
        "!((a & 31) >> 1)",
    ] {
        let m = module_from_src(&format!("a b r\n\nprocedure main\n  r ^= {bad_expr}\n"));
        let err = generate(&m, 4, &[]).unwrap_err();
        assert!(err.contains("width 32"), "{bad_expr}: {err}");
    }
}

#[test]
fn acyclic_calls_expand_and_cycles_or_unsupported_callees_fail_closed() {
    let nested = module_from_src(
        "a b c\n\n\
         procedure inner\n\
           a += b;\n\
           c ^= a\n\n\
         procedure outer\n\
           call inner;\n\
           b ^= 0x12345678;\n\
           call inner\n\n\
         procedure main\n\
           call outer;\n\
           a ^= c;\n\
           uncall outer\n",
    );
    let net = generate(&nested, 32, &[]).unwrap();
    net.verify(
        &nested,
        &[
            vec![0, 0, 0],
            vec![1, 2, 3],
            vec![0xdead_beef, 0x1234_5678, 0xffff_ffff],
        ],
    )
    .unwrap();
    assert_single_declaration_verilog(&net, "nested_calls");

    let direct_rec =
        module_from_src("a\n\nprocedure r\n  a += 1;\n  call r\n\nprocedure main\n  call r\n");
    let err = generate(&direct_rec, 32, &[]).unwrap_err();
    assert!(err.contains("recursive"), "{err}");

    let mutual_rec = module_from_src(
        "a\n\nprocedure p\n  a += 1;\n  call q\n\n\
         procedure q\n  a ^= 2;\n  call p\n\n\
         procedure main\n  call p\n",
    );
    let err = generate(&mutual_rec, 32, &[]).unwrap_err();
    assert!(err.contains("recursive"), "{err}");

    let branch_callee = module_from_src(
        "a b\n\nprocedure f\n  if a then b += 1 else skip fi a\n\n\
         procedure main\n  uncall f\n",
    );
    let branch_net = generate(&branch_callee, 32, &[]).unwrap();
    branch_net
        .verify(
            &branch_callee,
            &[vec![0, 5], vec![1, 5], vec![0x8000_0000, 0]],
        )
        .unwrap();

    let partial_branch_callee = module_from_src(
        "a b\n\nprocedure f\n  if a then b += 1 else skip fi b == 1\n\n\
         procedure main\n  uncall f\n",
    );
    let err = generate(&partial_branch_callee, 32, &[]).unwrap_err();
    assert!(err.contains("exit assertion"), "{err}");

    let mem_callee = module_from_src(
        "a\n\nprocedure f\n  a <=> m[0]\n\n\
         procedure main\n  call f\n",
    );
    let err = generate(&mem_callee, 32, &[]).unwrap_err();
    assert!(err.contains("memory"), "{err}");

    let park_callee = module_from_src(
        "a\n\nprocedure f\n  park a;\n  wake a\n\n\
         procedure main\n  call f\n",
    );
    let err = generate(&park_callee, 32, &[]).unwrap_err();
    assert!(err.contains("park"), "{err}");
}

#[test]
fn real_32bit_chacha_programs_verify_and_emit_structural_verilog() {
    let root = repo_root();
    let qr_path = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let (qr_src, qr_mod) = load_module(&qr_path).unwrap();
    let qr_runs = runs(&qr_src).unwrap();
    let qr_net = generate(&qr_mod, 32, &[]).unwrap();
    let qr_vecs: Vec<Vec<u32>> = qr_runs.iter().map(|r| r.start.clone()).collect();
    qr_net.verify(&qr_mod, &qr_vecs).unwrap();
    let qr_sched = schedule(&qr_net);
    assert!(qr_sched.depth() > MAX_DEPTH);
    assert_single_declaration_verilog(&qr_net, "chacha_quarter_round");

    let proc_path = root.join("spec/lang/examples/scoped/chacha_qr_proc.rc");
    let (proc_src, proc_mod) = load_module(&proc_path).unwrap();
    let proc_runs = runs(&proc_src).unwrap();
    assert_eq!(proc_runs.len(), 2);
    let out_idx = proc_mod.vars.iter().position(|v| v == "out").unwrap();
    let proc_net = generate(&proc_mod, 32, &[out_idx]).unwrap();
    let proc_vecs: Vec<Vec<u32>> = proc_runs.iter().map(|r| r.start.clone()).collect();
    proc_net.verify(&proc_mod, &proc_vecs).unwrap();
    for r in &proc_runs {
        let vals = proc_net.values(&r.start);
        assert_eq!(Outcome::Ok(proc_net.words(&proc_net.mid, &vals)), r.want);
    }
    let proc_sched = schedule(&proc_net);
    assert!(proc_sched.depth() > MAX_DEPTH);
    assert_single_declaration_verilog(&proc_net, "chacha_qr_proc");
}

#[test]
fn structural_checker_catches_violations_and_handles_wire_only_netlists() {
    let swap_m = module_from_src("a b\n\nprocedure main\n  a <=> b\n");
    let swap_net = generate(&swap_m, 4, &[]).unwrap();
    let swap_sched = schedule(&swap_net);
    let (v, st) = from_schedule(&swap_net, &swap_sched, "wire_swap").unwrap();
    assert_eq!(st.total_stages(), 0);
    assert_eq!(st.outputs, 0);
    assert_eq!(st.inputs, 8);
    assert!(v.contains("module wire_swap ("));

    let zero_m = module_from_src("a\n\nprocedure main\n  skip\n");
    let zero_net = generate(&zero_m, 4, &[0]).unwrap();
    let zero_sched = schedule(&zero_net);
    let (zv, zst) = from_schedule(&zero_net, &zero_sched, "empty_mod").unwrap();
    assert_eq!((zst.inputs, zst.outputs, zst.total_stages()), (0, 0, 0));
    assert!(zv.contains("module empty_mod (\n  input [7:0] phi\n);"));

    let add_m = module_from_src("a b\n\nprocedure main\n  b += a\n");
    let add_net = generate(&add_m, 4, &[]).unwrap();
    let add_sched = schedule(&add_net);
    let ch = structural_chain(&add_net, &add_sched);
    let outs = output_names(&add_net, &add_sched, &add_net.outputs());
    check_chain(&ch, &outs).unwrap();

    let mut bad_rev = ch.clone();
    let stg = bad_rev
        .signals
        .iter_mut()
        .find(|s| matches!(s.kind, Kind::Stage { .. }))
        .unwrap();
    if let Kind::Stage { fwd, rev, .. } = &mut stg.kind {
        rev[0] = fwd[0].clone();
    }
    assert!(
        check_chain(&bad_rev, &outs)
            .unwrap_err()
            .contains("reverse input")
    );

    let mut bad_fwd = ch.clone();
    let stg = bad_fwd
        .signals
        .iter_mut()
        .find(|s| matches!(s.kind, Kind::Stage { .. }))
        .unwrap();
    if let Kind::Stage { fwd, rev, .. } = &mut stg.kind {
        fwd[0] = rev[0].clone();
    }
    assert!(
        check_chain(&bad_fwd, &outs)
            .unwrap_err()
            .contains("forward input")
    );

    let mut bad_sel = ch.clone();
    let stg = bad_sel
        .signals
        .iter_mut()
        .find(|s| matches!(s.kind, Kind::Stage { .. }))
        .unwrap();
    if let Kind::Stage { op, .. } = &mut stg.kind {
        *op = Op::Select(2);
    }
    assert!(
        check_chain(&bad_sel, &outs)
            .unwrap_err()
            .contains("Op::Select")
    );

    let mut bad_load = ch.clone();
    bad_load.loads[0].ph = (bad_load.loads[0].ph + 1) % 8;
    assert!(check_chain(&bad_load, &outs).unwrap_err().contains("phase"));

    let driven_name = ch
        .signals
        .iter()
        .find(|s| s.kind == Kind::Driven)
        .unwrap()
        .name
        .clone();
    assert!(
        check_chain(&ch, &[driven_name])
            .unwrap_err()
            .contains("not a stage")
    );

    assert!(!is_top_module_name("123bad"));
    assert!(from_schedule(&add_net, &add_sched, "module").is_err());
    assert!(from_schedule(&add_net, &add_sched, "lal2_buf").is_err());
}
