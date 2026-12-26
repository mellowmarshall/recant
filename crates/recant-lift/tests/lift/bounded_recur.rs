//! End-to-end tests for input-bounded loops and bounded self-recursive call
//! trees (#483): unsigned/signed bounded loops, `range(iW lo, hi)` metadata
//! countdown loops, linear/binary-tree/tail-eliminated/halving self-recursion,
//! and fail-closed refusal of unbounded and mutual recursion.

use crate::alloca_arrays::ir_rv32;
use crate::arrays_recur_src as native;
use crate::edit::edited;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::trips::Form;
use recant_mir::cost::infer as infer_cost;
use recant_mir::interp::run;
use recant_mir::ir::Dir;

fn check_parity(l: &Lifted, cases: &[Vec<u32>], want: impl Fn(&[u32]) -> u32) {
    let c = l.checked().expect("wf::check");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "park::check");
    let pisa = recant_backend::compile(&c).expect("pisa compile");
    let fuel = l.fuel();
    for args in cases {
        let start = l.store(args);
        let end = run(&c, Dir::Forward, fuel, 128, &start)
            .unwrap_or_else(|e| panic!("forward {args:?}: {e:?}"));
        assert_eq!(end[l.out()], want(args), "value mismatch on {args:?}");
        let n = l.inputs.len();
        assert_eq!(end[..n], start[..n], "inputs mutated on {args:?}");
        assert!(
            end[n + 1..].iter().all(|&v| v == 0),
            "ancillas dirty on {args:?}"
        );
        assert_eq!(
            run(&c, Dir::Backward, fuel, 128, &end),
            Ok(start.clone()),
            "backward parity on {args:?}"
        );
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 500_000) {
                Outcome::Done(got) => assert_eq!(&got[..], to, "pisa {dir:?} on {args:?}"),
                other => panic!("pisa {dir:?} on {args:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn input_bounded_unsigned_and_signed_loops_lift_with_trip_bounds_and_parity() {
    let ir = ir_rv32();

    let lu = recant_lift::lift(ir, "arrays_recur::k::bounded_u_loop")
        .unwrap_or_else(|e| panic!("bounded_u_loop: {e}"));
    assert_eq!(lu.trips.len(), 1);
    let cu = lu.trips[0].passes.as_ref().expect("unsigned trip bound");
    assert_eq!(cu.n, 16);
    assert!(
        matches!(&cu.form, Form::InputBound { cap: 16, .. }),
        "expected InputBound(16), got {:?}",
        cu.form
    );
    let u_cases: Vec<Vec<u32>> = [0u32, 1, 2, 7, 15, 16, 17, 100, u32::MAX]
        .into_iter()
        .map(|n| vec![0x1234_5678, 0x9e37_79b9, n])
        .collect();
    check_parity(&lu, &u_cases, |a| native::bounded_u_loop(a[0], a[1], a[2]));

    let ls = recant_lift::lift(ir, "arrays_recur::k::bounded_s_loop")
        .unwrap_or_else(|e| panic!("bounded_s_loop: {e}"));
    assert_eq!(ls.trips.len(), 1);
    let cs = ls.trips[0].passes.as_ref().expect("signed trip bound");
    assert_eq!(cs.n, 12);
    assert!(
        matches!(&cs.form, Form::InputBound { cap: 12, .. }),
        "expected InputBound(12), got {:?}",
        cs.form
    );
    let s_cases: Vec<Vec<u32>> = [i32::MIN, -100, -1, 0, 1, 5, 11, 12, 13, 500, i32::MAX]
        .into_iter()
        .map(|n| vec![0x55aa_1122, (-7i32) as u32, n as u32])
        .collect();
    check_parity(&ls, &s_cases, |a| {
        native::bounded_s_loop(a[0], a[1] as i32, a[2] as i32)
    });
}

#[test]
fn range_metadata_countdown_loop_lifts_and_matches_native() {
    let ir = ir_rv32();
    let range_sym = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("13rec_tri_inner"))
        .and_then(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s.to_string())
        .expect("rec_tri_inner symbol");
    let l = recant_lift::lift(ir, &range_sym).unwrap_or_else(|e| panic!("rec_tri_inner: {e}"));
    assert!(
        l.unrolled.iter().any(|u| u.times == 16),
        "expected 16-iteration range countdown unroll: {:?}",
        l.unrolled
    );
    let cases: Vec<Vec<u32>> = (0..16).map(|n| vec![n]).collect();
    check_parity(&l, &cases, |a| native::rec_tri_driver(a[0]));
}

#[test]
fn bounded_self_recursive_linear_tree_fib_and_halve_parity() {
    let ir = ir_rv32();

    let lin = recant_lift::lift(ir, "arrays_recur::k::rec_linear")
        .unwrap_or_else(|e| panic!("rec_linear: {e}"));
    assert_eq!(lin.callees.len(), 8);
    assert!(
        infer_cost(&lin.module).main.is_ok(),
        "finite cost for rec_linear"
    );
    let lin_cases: Vec<Vec<u32>> = [0, 1, 2, 5, 8, 9, 100, u32::MAX]
        .into_iter()
        .map(|n| vec![n, 0x1357_2468])
        .collect();
    check_parity(&lin, &lin_cases, |a| native::rec_linear(a[0], a[1]));

    let tree = recant_lift::lift(ir, "arrays_recur::k::rec_tree")
        .unwrap_or_else(|e| panic!("rec_tree: {e}"));
    assert_eq!(tree.callees.len(), 4);
    assert!(
        infer_cost(&tree.module).main.is_ok(),
        "finite cost for rec_tree"
    );
    let tree_cases: Vec<Vec<u32>> = [0, 1, 2, 3, 4, 5, 42]
        .into_iter()
        .map(|n| vec![n, 0x2233_4455])
        .collect();
    check_parity(&tree, &tree_cases, |a| native::rec_tree(a[0], a[1]));

    let fib = recant_lift::lift(ir, "arrays_recur::k::rec_fib")
        .unwrap_or_else(|e| panic!("rec_fib: {e}"));
    assert_eq!(fib.callees.len(), 7);
    assert!(
        infer_cost(&fib.module).main.is_ok(),
        "finite cost for rec_fib"
    );
    let fib_cases: Vec<Vec<u32>> = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 25]
        .into_iter()
        .map(|n| vec![n])
        .collect();
    check_parity(&fib, &fib_cases, |a| native::rec_fib(a[0]));

    let halve = recant_lift::lift(ir, "arrays_recur::k::rec_halve")
        .unwrap_or_else(|e| panic!("rec_halve: {e}"));
    assert_eq!(halve.callees.len(), 8);
    assert!(
        infer_cost(&halve.module).main.is_ok(),
        "finite cost for rec_halve"
    );
    let halve_cases: Vec<Vec<u32>> = [0, 1, 2, 7, 15, 64, 128, 255, 256, 1000]
        .into_iter()
        .map(|n| vec![n, 0xabcd_ef01])
        .collect();
    check_parity(&halve, &halve_cases, |a| native::rec_halve(a[0], a[1]));
}

#[test]
fn unbounded_missing_base_and_mutual_recursion_are_refused() {
    let ir = ir_rv32();

    let no_upper = edited(
        ir,
        "10rec_linear",
        "%_3 = icmp ugt i32 %n, 8",
        "%_3 = icmp eq i32 %n, -1",
    );
    let e = recant_lift::lift(&no_upper, "arrays_recur::k::rec_linear")
        .expect_err("unbounded self-recursion must be refused")
        .to_string();
    assert!(e.contains("a recursive call of"), "{e}");

    let no_base = edited(
        ir,
        "10rec_linear",
        "%0 = icmp eq i32 %n, 0",
        "%0 = icmp ugt i32 %n, 9",
    );
    let e = recant_lift::lift(&no_base, "arrays_recur::k::rec_linear")
        .expect_err("self-recursion without base guard must be refused")
        .to_string();
    assert!(e.contains("a recursive call of"), "{e}");

    let non_dec = edited(
        ir,
        "10rec_linear",
        "%_0.i2 = add nsw i32 %n, -1",
        "%_0.i2 = add nsw i32 %n, 0",
    );
    let e = recant_lift::lift(&non_dec, "arrays_recur::k::rec_linear")
        .expect_err("non-decreasing self-recursion must be refused")
        .to_string();
    assert!(e.contains("a recursive call of"), "{e}");

    let e = recant_lift::lift(ir, "arrays_recur::k::mut_a")
        .expect_err("mutual recursion must be refused")
        .to_string();
    assert!(e.contains("a recursive call of"), "{e}");
}
