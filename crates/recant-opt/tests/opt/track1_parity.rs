use recant_meter::{Unit, measure};
use recant_mir::interp::run;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, ShiftOp, UpdateOp, Value};
use recant_mir::parse::parse as parse_mir;
use recant_mir::wf;
use recant_opt::egraph::{EGraph, Node};
use recant_opt::extract::{self, Choice};
use recant_opt::pass::Place;
use recant_opt::rules::rules;
use recant_opt::saturate::{BOUNDS, Bounds, Stop, saturate_within};
use recant_opt::{cost, pipeline, region, updates};
use std::sync::Arc;

fn lower_rc(src: &str) -> recant_mir::ir::Module {
    let p = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|e| panic!("{e:?}"))
}

#[test]
fn updates_literal_fast_path_has_zero_egraph_drift_and_exact_choices() {
    let src = "\
x y z
procedure main
  x += 0;
  x += 5;
  y ^= 0;
  y ^= 7;
  z rotl= 32;
  z rotl= 3;
  z rotr= 64;
  z rotr= 5
";
    let m = lower_rc(src);
    let ((opt, log), work) = measure(|| updates::optimize(&m));
    assert_eq!(work.get(Unit::Egraph), 0);
    assert_eq!(log.len(), 8);
    assert!(
        log.iter()
            .all(|s| s.stop == Stop::Saturated && s.nodes == 1)
    );
    assert_eq!(
        log.iter()
            .filter(|s| s.choice == Some(Choice::Drop))
            .count(),
        4
    );
    assert_eq!(log.iter().filter(|s| s.accepted).count(), 4);
    assert_eq!(cost::rmir(&opt), 4);
    let c0 = wf::check(&m).expect("orig wf");
    let c1 = wf::check(&opt).expect("opt wf");
    for start in [[0, 0, 0], [1, 2, 3], [0xffff_fffe, 0x8000_0001, 42]] {
        let want = run(&c0, Dir::Forward, 32, 32, &start).expect("orig fwd");
        assert_eq!(run(&c1, Dir::Forward, 32, 32, &start), Ok(want.clone()));
        assert_eq!(run(&c1, Dir::Backward, 32, 32, &want), Ok(start.to_vec()));
    }
}

#[test]
fn updates_lazy_snapshot_preserves_parked_behavior() {
    let src = "\
x y z
procedure unchanged
  z += 1
procedure helper
  x += y ^ y;
  x += 3
procedure main
  parkz y;
  call unchanged;
  wakez y;
  call helper;
  x += z ^ z
";
    let m = lower_rc(src);
    let (opt, _) = pipeline::optimize(&m);
    let c0 = wf::check(&m).expect("orig wf");
    let c1 = wf::check(&opt).expect("opt wf");
    recant_mir::park::check(&c1).expect("park check");
    for start in [[10, 0, 5], [0x1234, 0, 99]] {
        let want = run(&c0, Dir::Forward, 32, 32, &start).expect("orig fwd");
        assert_eq!(run(&c1, Dir::Forward, 32, 32, &start), Ok(want.clone()));
        assert_eq!(run(&c1, Dir::Backward, 32, 32, &want), Ok(start.to_vec()));
    }
}

#[test]
fn fold_cursor_resume_handles_cascades_dropped_expr_and_renames() {
    let cascade = lower_rc(
        "\
x
procedure main
  x += 5;
  x += 3;
  x -= 8
",
    );
    let (opt_c, _) = pipeline::optimize(&cascade);
    assert_eq!(cost::rmir(&opt_c), 0);

    let nested = lower_rc(
        "\
x y
procedure main
  x += 1;
  x += y;
  x -= y;
  x -= 1
",
    );
    let (opt_n, _) = pipeline::optimize(&nested);
    assert_eq!(cost::rmir(&opt_n), 0);

    let dropped_expr = lower_rc(
        "\
u v
procedure main
  u += 1;
  v += u;
  v -= u;
  u -= 1
",
    );
    let (opt_d, _) = pipeline::optimize(&dropped_expr);
    assert_eq!(cost::rmir(&opt_d), 0);

    let rename_mir = "\
vars a b

proc main
begin(%0, %1)
  %2 := %1 += %0
  %3 := %0 += 7
  %4 := %3 -= 7
  %5 := %2 -= %4
  end(%4, %5)
";
    let m_ren = parse_mir(rename_mir).expect("parse rename mir");
    let (opt_r, _) = pipeline::optimize(&m_ren);
    assert_eq!(cost::rmir(&opt_r), 0);
    let c_r0 = wf::check(&m_ren).expect("orig wf");
    let c_r1 = wf::check(&opt_r).expect("opt wf");
    assert_eq!(
        run(&c_r0, Dir::Forward, 8, 8, &[11, 29]),
        run(&c_r1, Dir::Forward, 8, 8, &[11, 29])
    );

    let rej_before = lower_rc(
        "\
x y
procedure main
  x += 32767;
  x += 1;
  y += 1;
  y += 2
",
    );
    let (opt_rej, _) = pipeline::optimize(&rej_before);
    let c0 = wf::check(&rej_before).expect("rej orig wf");
    let c1 = wf::check(&opt_rej).expect("rej opt wf");
    assert_eq!(cost::rmir(&opt_rej), 3);
    assert!(cost::of(&opt_rej).unwrap().pisa <= cost::of(&rej_before).unwrap().pisa);
    for start in [[0, 0], [100, 200]] {
        let want = run(&c0, Dir::Forward, 32, 32, &start).expect("orig fwd");
        assert_eq!(run(&c1, Dir::Forward, 32, 32, &start), Ok(want.clone()));
        assert_eq!(run(&c1, Dir::Backward, 32, 32, &want), Ok(start.to_vec()));
    }
}

#[test]
fn extract_best_preserves_shift_ge32_guard_and_low_cost_operands() {
    let shift32 = Expr::Shift(ShiftOp::Left, Box::new(Expr::Val(Value(0))), 32);
    let mut g0 = EGraph::new();
    let root0 = g0.add_expr(&shift32);
    saturate_within(&mut g0, rules(), &Bounds { iters: 0, ..BOUNDS });
    let old_one = Expr::Val(Value(1));
    assert_eq!(
        extract::best(&g0, root0, 2, UpdateOp::Xor, &old_one),
        Some(Choice::Operand(shift32))
    );

    let shr32 = Expr::Shift(ShiftOp::Right, Box::new(Expr::Val(Value(0))), 32);
    let not_not_shr32 = Expr::Not(Box::new(Expr::Not(Box::new(shr32))));
    let mut g_nn = EGraph::new();
    let root_nn = g_nn.add_expr(&not_not_shr32);
    saturate_within(&mut g_nn, rules(), &Bounds { iters: 0, ..BOUNDS });
    assert_ne!(g_nn.facts(root_nn).zeros, u32::MAX);
    assert_eq!(
        extract::best(&g_nn, root_nn, 2, UpdateOp::Xor, &old_one),
        Some(Choice::Operand(not_not_shr32))
    );

    let mut g_shl = EGraph::new();
    let va = g_shl.add(Node::Val(Value(0)));
    let k32 = g_shl.add(Node::Lit(32));
    let root_shl = g_shl.add(Node::Bin(BinOp::Shl, va, k32));
    assert_eq!(
        extract::best(&g_shl, root_shl, 2, UpdateOp::Xor, &old_one),
        Some(Choice::Operand(Expr::Shift(
            ShiftOp::Left,
            Box::new(Expr::Val(Value(0))),
            32
        )))
    );

    let simple = Expr::Bin(
        BinOp::And,
        Box::new(Expr::Val(Value(0))),
        Box::new(Expr::Val(Value(1))),
    );
    let mut g_simple = EGraph::new();
    let root_s = g_simple.add_expr(&simple);
    saturate_within(&mut g_simple, rules(), &BOUNDS);
    assert_eq!(
        extract::best(&g_simple, root_s, 3, UpdateOp::Xor, &simple),
        None
    );
}

#[test]
fn costed_incremental_rmir_matches_full_rmir() {
    let m0 = Arc::new(lower_rc(
        "\
x y
procedure helper
  x += 1;
  y ^= x
procedure main
  call helper;
  x += 2
",
    ));
    let base = cost::costed(&m0).expect("costed m0");
    assert_eq!(base.cost.rmir, cost::rmir(&m0));

    let same = base.changed(&m0, Place::Proc(0)).expect("same").cost.rmir;
    assert_eq!(same, cost::rmir(&m0));

    let mut m1 = (*m0).clone();
    let b = Arc::make_mut(&mut m1.procs[0].blocks[0]);
    let Instr::Update { dst, .. } = b.body[0] else {
        panic!("expected update");
    };
    b.body.push(Instr::Update {
        op: UpdateOp::Xor,
        dst: Value(99),
        src: dst,
        e: Expr::Lit(3),
    });
    if let recant_mir::ir::Link::Ends(vs) = &mut b.tail {
        let mut vals = vs.to_vec();
        let pos = vals.iter().position(|&v| v == dst).expect("dst in tail");
        vals[pos] = Value(99);
        *vs = vals.into();
    }
    let m1 = Arc::new(m1);
    let c1 = base.changed(&m1, Place::Proc(0)).expect("local path");
    assert_eq!(c1.cost.rmir, cost::rmir(&m1));

    let m2 = Arc::new(lower_rc(
        "\
x y
procedure helper
  if x == 0 then
    y ^= 1
  else
    y ^= 2;
    y ^= 3
  fi x == 0
procedure main
  call helper;
  x += 2
",
    ));
    let c2 = base.changed(&m2, Place::Proc(0)).expect("whole path");
    assert_eq!(c2.cost.rmir, cost::rmir(&m2));
}

#[test]
fn region_sparse_matches_meaning_under_with_entry_contract() {
    let m = lower_rc(
        "\
x y z
procedure main
  x ^= (y ^ 128) < 128;
  z ^= x << 3;
  z rotl= 5;
  x <=> z
",
    );
    let zero = [0, 0xffff_ff00, 0];
    let regions = region::find_under(&m.main, m.vars.len(), &zero);
    assert_eq!(regions.len(), 1);
    let r = &regions[0];
    let body = &m.main.blocks[r.block].body[r.start..r.end];
    let want = region::meaning_under(body, &r.inputs, &r.outputs, &r.zero).expect("meaning_under");
    assert_eq!(r.map, want);
}
