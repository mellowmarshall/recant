use recant_backend::compile;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::parse::parse as parse_mir;
use recant_mir::wf;
use recant_opt::{cost, pass, pipeline};

fn lower_rc(src: &str) -> recant_mir::ir::Module {
    let p = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|e| panic!("{e:?}"))
}

#[test]
fn linear_optimizer_handles_u32_max_ssa_id_without_panicking() {
    let mir = "\
vars a b

proc main
begin(%0, %1)
  %2 := %0 ^= %1
  %4294967295 := %2 ^= %1
  end(%4294967295, %1)
";
    let m = parse_mir(mir).expect("valid textual R-MIR");
    let c = wf::check(&m).expect("well formed");
    assert_eq!(run(&c, Dir::Forward, 8, 8, &[5, 7]), Ok(vec![5, 7]));

    let (p_opt, _) = pass::optimize(&m);
    let cp = wf::check(&p_opt).expect("pass output well formed");
    assert_eq!(run(&cp, Dir::Forward, 8, 8, &[5, 7]), Ok(vec![5, 7]));
    assert_eq!(run(&cp, Dir::Backward, 8, 8, &[5, 7]), Ok(vec![5, 7]));

    let non_id = "\
vars a b

proc main
begin(%0, %1)
  %2 := %0 ^= %1
  %3 := %1 ^= %2
  %4294967295 := %2 ^= %3
  end(%4294967295, %3)
";
    let m2 = parse_mir(non_id).expect("valid swap-like R-MIR");
    let c2 = wf::check(&m2).expect("well formed");
    let want2 = run(&c2, Dir::Forward, 8, 8, &[5, 7]).expect("orig");
    let (p_opt2, _) = pass::optimize(&m2);
    let cp2 = wf::check(&p_opt2).expect("pass output well formed");
    assert_eq!(run(&cp2, Dir::Forward, 8, 8, &[5, 7]), Ok(want2.clone()));
    assert_eq!(run(&cp2, Dir::Backward, 8, 8, &want2), Ok(vec![5, 7]));

    let (opt, _) = pipeline::optimize(&m);
    let co = wf::check(&opt).expect("pipeline output well formed");
    assert_eq!(run(&co, Dir::Forward, 8, 8, &[5, 7]), Ok(vec![5, 7]));
    assert_eq!(run(&co, Dir::Backward, 8, 8, &[5, 7]), Ok(vec![5, 7]));
    assert_eq!(cost::rmir(&opt), 0, "fold cancels %2 ^= %1 pair cleanly");
}

#[test]
fn fold_cancels_inverse_pairs_and_folds_constant_updates() {
    let src = "\
x y z
procedure main
  x += y;
  z ^= 3;
  x -= y;
  z ^= 5;
  y += 1;
  y += 2;
  y += 2;
  x rotl= 7;
  x rotr= 7;
  x <=> z;
  x <=> z;
  y += 0
";
    let m = lower_rc(src);
    let (opt, _) = pipeline::optimize(&m);
    let c0 = wf::check(&m).expect("orig wf");
    let c1 = wf::check(&opt).expect("opt wf");
    assert_eq!(
        cost::rmir(&opt),
        2,
        "only `z ^= 6` and `y += 5` should remain; got:\n{}",
        recant_mir::print::print(&opt)
    );
    let b0 = compile(&c0).expect("orig compiles");
    let b1 = compile(&c1).expect("opt compiles");
    assert!(
        b1.program.machine.prog.len() < b0.program.machine.prog.len(),
        "PISA-T size must drop"
    );
    for start in [[0, 0, 0], [1, 2, 3], [0xffff_fffe, 0x8000_0001, 42]] {
        let want = run(&c0, Dir::Forward, 32, 32, &start).expect("orig fwd");
        assert_eq!(run(&c1, Dir::Forward, 32, 32, &start), Ok(want.clone()));
        assert_eq!(run(&c1, Dir::Backward, 32, 32, &want), Ok(start.to_vec()));
    }
}

#[test]
fn fold_does_not_cross_stopping_barriers_or_worsen_pisa_t() {
    let mem_barrier = "\
x a y
procedure main
  x += 1;
  y <=> m[a];
  x -= 1
";
    let m = lower_rc(mem_barrier);
    let (opt, _) = pipeline::optimize(&m);
    assert_eq!(
        cost::rmir(&opt),
        cost::rmir(&m),
        "must not cancel across potentially-stopping memory instruction"
    );
    let c0 = wf::check(&m).expect("orig wf");
    let c1 = wf::check(&opt).expect("opt wf");
    assert_eq!(run(&c0, Dir::Forward, 8, 8, &[0, 5, 0]), Err(Stop::Mem));
    assert_eq!(run(&c1, Dir::Forward, 8, 8, &[0, 5, 0]), Err(Stop::Mem));

    let wide = "\
x
procedure main
  x += 32767;
  x += 1
";
    let mw = lower_rc(wide);
    let (ow, _) = pipeline::optimize(&mw);
    let c_before = cost::of(&mw).expect("before cost");
    let c_after = cost::of(&ow).expect("after cost");
    assert!(
        c_after.pisa <= c_before.pisa,
        "must not worsen PISA-T instruction count: before={c_before:?} after={c_after:?}"
    );
}

#[test]
fn fold_preserves_park_flag_discipline() {
    let src = "\
x y
procedure main
  parkz y;
  x += 1;
  x += 4;
  wakez y
";
    let m = lower_rc(src);
    let (opt, _) = pipeline::optimize(&m);
    let c0 = wf::check(&m).expect("orig wf");
    let c1 = wf::check(&opt).expect("opt wf");
    recant_mir::park::check(&c1).expect("park check passes");
    assert_eq!(cost::rmir(&opt), 1, "x += 1; x += 4 folds to x += 5");
    assert_eq!(
        run(&c0, Dir::Forward, 8, 8, &[10, 0]),
        run(&c1, Dir::Forward, 8, 8, &[10, 0])
    );
    assert_eq!(run(&c0, Dir::Forward, 8, 8, &[10, 1]), Err(Stop::Null));
    assert_eq!(run(&c1, Dir::Forward, 8, 8, &[10, 1]), Err(Stop::Null));
}

#[test]
fn fold_scales_cleanly_on_long_chains_and_distinct_variables() {
    let mut chain = String::from("x\nprocedure main\n");
    for idx in 0..512 {
        if idx > 0 {
            chain.push_str(";\n");
        }
        chain.push_str("  x += 1");
    }
    chain.push('\n');
    let m_chain = lower_rc(&chain);
    let (opt_chain, rep_chain) = pipeline::optimize(&m_chain);
    assert_eq!(rep_chain.folds, 511);
    assert_eq!(cost::rmir(&opt_chain), 1);
    let c_chain = wf::check(&opt_chain).expect("folded chain wf");
    assert_eq!(run(&c_chain, Dir::Forward, 32, 32, &[10]), Ok(vec![522]));
    assert_eq!(run(&c_chain, Dir::Backward, 32, 32, &[522]), Ok(vec![10]));

    let mut distinct = String::new();
    for idx in 0..256 {
        if idx > 0 {
            distinct.push(' ');
        }
        distinct.push_str(&format!("v{idx}"));
    }
    distinct.push_str("\nprocedure main\n");
    for idx in 0..256 {
        if idx > 0 {
            distinct.push_str(";\n");
        }
        distinct.push_str(&format!("  v{idx} += 1"));
    }
    distinct.push('\n');
    let m_distinct = lower_rc(&distinct);
    let mut calls = 0usize;
    let (opt_distinct, rep_distinct) = pipeline::optimize_checked(&m_distinct, &mut |_, _| {
        calls += 1;
        true
    });
    assert_eq!(rep_distinct.folds, 0);
    assert_eq!(calls, 0);
    assert_eq!(cost::rmir(&opt_distinct), 256);
}
