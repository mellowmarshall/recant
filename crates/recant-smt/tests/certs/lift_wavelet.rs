use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::{lift_mem, lift_struct, llvm_ir};

const SLICES: [(&str, u32); 1] = [("x.0", 64)];
const NAME: &str = "wavelet::d4_forward_int_inplace";

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "wavelet", "d4_forward_int_inplace")
}

fn both() -> (llvm_ir::Func, Lifted) {
    let ir = ir();
    let sym = symbol(ir);
    let f = llvm_ir::read_with(ir, &sym, &SLICES).expect("checker reads real D4 IR");
    let l = recant_lift::lift_with(ir, &sym, &SLICES).expect("lifter lifts real D4 IR");
    (f, l)
}

#[test]
#[ignore = "tier2"]
fn tier2_lift_wavelet_readers_agree_on_real_workloads_ir() {
    let ir = ir();
    let sym = symbol(ir);
    let lifter = recant_lift::gate(ir).expect("lifter IR gate");
    let checker = llvm_ir::gate(ir).expect("checker IR gate");
    let mut accepted = 0;
    let mut refused = 0;
    let mut mismatches = Vec::new();
    for name in ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| {
            let (_, tail) = l.split_once('@')?;
            Some(tail.split_once('(')?.0.trim_matches('"'))
        })
    {
        let slices: &[(&str, u32)] = if name == sym { &SLICES } else { &[] };
        let a = recant_lift::parse::function_with_gated(&lifter, name, slices);
        let b = llvm_ir::read_with_gated(&checker, name, slices);
        match (a, b) {
            (Ok(_), Ok(_)) => accepted += 1,
            (Err(_), Err(_)) => refused += 1,
            (a, b) => mismatches.push(format!("{name}: {:?} vs {:?}", a.err(), b.err())),
        }
    }
    println!(
        "whole library: {accepted} accepted, {refused} refused, {} mismatches",
        mismatches.len()
    );
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn lift_wavelet_structural_check_matches_all_three_passes() {
    let (f, l) = both();
    assert_eq!(f.rets, [32; 64]);
    assert_eq!(l.inputs, [32; 65]);
    assert_eq!(l.unrolled.len(), 3);
    lift_struct::check(&f, &l).expect("structural agreement across all three passes");
}

#[test]
fn lift_wavelet_refuses_readonly_store_and_detects_changed_coefficient() {
    let ir = ir();
    let sym = symbol(ir);
    let bad = key_gen_ir::edit(ir, &sym, "%x.0, i32 noundef range", |line| {
        line.replacen("nonnull align 4", "nonnull readonly align 4", 1)
    });
    let e = llvm_ir::read_with(&bad, &sym, &SLICES).unwrap_err();
    assert!(e.contains("store into slice"), "{e}");
    let (f, _) = both();
    let mutant = key_gen_ir::edit(ir, &sym, ", 113512", |line| {
        line.replace(", 113512", ", 113511")
    });
    let wrong = recant_lift::lift_with(&mutant, &sym, &SLICES).expect("valid IR mutant");
    let e = lift_struct::check(&f, &wrong).expect_err("detect changed multiply");
    assert!(e.contains("mul") || e.contains("instance"), "{e}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_wavelet_certificates_prove_with_z3() {
    let (f, l) = both();
    let z3 = z3();
    for c in [
        lift_struct::certificate(&f, &l, NAME).expect("structural certificate"),
        lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate"),
    ] {
        let verdict = cert::prove(&z3, &c).expect("live solver");
        println!(
            "{}: {:?}, {} lemmas, rlimit {}",
            c.name,
            verdict.outcome,
            c.lemmas.len(),
            verdict.rlimit
        );
        assert!(matches!(verdict.outcome, Outcome::Proved), "{verdict:?}");
    }
    let ir = ir();
    let sym = symbol(ir);
    let store = key_gen_ir::body(ir, &sym)
        .lines()
        .find(|line| line.trim_start().starts_with("store i32 "))
        .expect("a D4 store");
    let mutant = key_gen_ir::edit(ir, &sym, store, |line| {
        let (value, _) = line.split_once(", ptr ").expect("store pointer");
        format!(
            "  %wavelet.past = getelementptr [4 x i8], ptr %x.0, i32 %x.1\n{value}, ptr %wavelet.past, align 4"
        )
    });
    let bad_f = llvm_ir::read_with(&mutant, &sym, &SLICES).expect("mutant IR reads");
    let bad_l = recant_lift::lift_with(&mutant, &sym, &SLICES).expect("mutant IR lifts");
    let certificate = lift_struct::certificate(&bad_f, &bad_l, NAME).expect("mutant certificate");
    let bound = certificate
        .lemmas
        .iter()
        .find(|lemma| lemma.name == "lift-rule slice access bound")
        .expect("the read/write bound");
    let verdict = cert::prove(&z3, bound).expect("live solver");
    assert!(
        matches!(verdict.outcome, Outcome::Refuted(_)),
        "{verdict:?}"
    );
}

#[test]
fn lift_wavelet_r1_parity_zext_i8_const_load_and_offset_gt_32() {
    let ir = ir();
    let sym = symbol(ir);
    let first_sext = key_gen_ir::body(ir, &sym)
        .lines()
        .find(|line| line.contains(" = sext i32 "))
        .expect("a D4 sext i32 to i64");
    let zext_ir = key_gen_ir::edit(ir, &sym, first_sext, |line| {
        let (lhs, rhs) = line.split_once(" = sext i32 ").expect("sext");
        let src = rhs.split_once(" to i64").expect("to i64").0;
        format!("  %r1.b = trunc i32 {src} to i8\n{lhs} = zext i8 %r1.b to i64")
    });
    assert!(recant_lift::lift_with(&zext_ir, &sym, &SLICES).is_err());
    assert!(llvm_ir::read_with(&zext_ir, &sym, &SLICES).is_err());

    let first_load = key_gen_ir::body(ir, &sym)
        .lines()
        .find(|line| line.trim_start().contains(" = load i32, ptr %"))
        .expect("a D4 slice load");
    let const_load_ir = key_gen_ir::edit(ir, &sym, first_load, |line| {
        let (lhs, _) = line.split_once(" = load i32, ptr ").expect("load");
        format!("{lhs} = load i32, ptr %x.0, align 4")
    });
    let cf = llvm_ir::read_with(&const_load_ir, &sym, &SLICES)
        .expect("checker reads constant-offset RV32IM mutable-slice load");
    let cl = recant_lift::lift_with(&const_load_ir, &sym, &SLICES)
        .expect("lifter lifts constant-offset RV32IM mutable-slice load");
    lift_struct::check(&cf, &cl).expect("structural check agrees on constant-offset load");
    lift_struct::certificate(&cf, &cl, NAME).expect("certificate builds without 32-64 underflow");

    let offset_load_ir = key_gen_ir::edit(ir, &sym, first_load, |line| {
        let (lhs, _) = line.split_once(" = load i32, ptr ").expect("load");
        format!(
            "  %r1.p33 = getelementptr [4 x i8], ptr %x.0, i32 33\n{lhs} = load i32, ptr %r1.p33, align 4"
        )
    });
    let of = llvm_ir::read_with(&offset_load_ir, &sym, &SLICES)
        .expect("checker reads k=33 slice load under two64");
    let ol = recant_lift::lift_with(&offset_load_ir, &sym, &SLICES)
        .expect("lifter lifts k=33 slice load under two64");
    lift_struct::check(&of, &ol).expect("structural check agrees on k=33 offset load");
}
