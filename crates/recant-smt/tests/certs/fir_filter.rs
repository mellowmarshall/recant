use crate::fir_filter_ir::{UMIN_ARGS, edit, standalone, symbol, whole};
use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::{lift_mem, lift_struct, llvm_ir};

const NAME: &str = "fir::filter_into";

const CAPS: [[(&str, u32); 3]; 3] = [
    [("taps.0", 1), ("x.0", 1), ("y.0", 1)],
    [("taps.0", 2), ("x.0", 3), ("y.0", 3)],
    [("taps.0", 4), ("x.0", 8), ("y.0", 8)],
];

const Y_PARAM: &str = "%y.0, i32 noundef range";

fn both(ir: &str, caps: &[(&str, u32)]) -> (llvm_ir::Func, Lifted) {
    let sym = symbol(ir);
    let f = llvm_ir::read_with(ir, &sym, caps).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift_with(ir, &sym, caps).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

fn edited(needle: &str, f: impl FnOnce(&str) -> String) -> String {
    edit(whole(), needle, f)
}

fn refused(ir: &str) -> (String, String) {
    let sym = symbol(ir);
    let caps = &CAPS[1];
    let lifter = recant_lift::lift_with(ir, &sym, caps)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    let checker = llvm_ir::read_with(ir, &sym, caps).map(|_| ()).unwrap_err();
    (lifter, checker)
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_readers_agree_on_real_rv32_ir() {
    for (ir, caps) in [
        (whole(), &CAPS[0]),
        (whole(), &CAPS[1]),
        (standalone(), &CAPS[1]),
    ] {
        let (f, l) = both(ir, caps);
        assert_eq!(f.slices.len(), 3);
        assert_eq!(l.unrolled.len(), 1 + caps[1].1 as usize);
        lift_struct::check(&f, &l).expect("structural agreement");
        lift_struct::certificate(&f, &l, NAME).expect("structural certificate");
        lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate");
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_near_misses_are_refused_by_both_readers() {
    for (param, attrs) in [("y.0", "writeonly"), ("x.0", "readonly")] {
        let full =
            format!("ptr noalias nofree noundef nonnull {attrs} align 2 captures(none) %{param}");
        let aliased = edited(Y_PARAM, |line| {
            line.replacen(&full, &full.replacen("noalias ", "", 1), 1)
        });
        let (lifter, checker) = refused(&aliased);
        assert!(
            lifter.contains(&format!("`%{param}` that is not `noalias`")),
            "{lifter}"
        );
        assert!(
            checker.contains(&format!("`%{param}` is not `noalias`")),
            "{checker}"
        );
    }
    let readonly = edited(Y_PARAM, |line| {
        line.replacen("nonnull writeonly align 2", "nonnull readonly align 2", 1)
    });
    let (_, checker) = refused(&readonly);
    assert!(checker.contains("a store into slice `%y.0`"), "{checker}");
    let bytes = edited(Y_PARAM, |line| {
        let (head, tail) = line.split_once("%y.0, ").expect("the y pair");
        let tail = tail.replacen("range(i32 0, 1073741824)", "range(i32 0, -2147483648)", 1);
        format!("{head}%y.0, {tail}")
    });
    let (lifter, checker) = refused(&bytes);
    assert!(
        lifter.contains("a mutable slice parameter `%y.0`"),
        "{lifter}"
    );
    assert!(
        checker.contains("mutable slice parameter `%y.0`"),
        "{checker}"
    );
    for to in [
        "@llvm.umin.i32(i32 range(i64 0, 1073741824) %x.1",
        "@llvm.umax.i32(i32 range(i32 0, 1073741824) %x.1",
    ] {
        let bad = edit(standalone(), UMIN_ARGS, |line| {
            line.replacen(UMIN_ARGS, to, 1)
        });
        let (lifter, checker) = refused(&bad);
        assert!(lifter.contains("a line of no allowed shape"), "{lifter}");
        assert!(checker.contains("a line of no allowed shape"), "{checker}");
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_changed_rounding_is_caught_by_the_structural_check() {
    let ir = whole();
    let caps = &CAPS[1];
    let (f, _) = both(ir, caps);
    let mutant = edited(", 16384", |line| line.replace(", 16384", ", 16383"));
    let wrong = recant_lift::lift_with(&mutant, &symbol(ir), caps).expect("valid IR mutant");
    lift_struct::check(&f, &wrong).expect_err("a changed rounding constant");
}

fn access_bound_refuted(mutant: &str, what: &str) {
    let sym = symbol(mutant);
    let caps = &CAPS[1];
    let (f, l) = both(mutant, caps);
    lift_struct::check(&f, &l).expect("the mutant reads and lifts alike");
    let certificate = lift_struct::certificate(&f, &l, what).expect("mutant certificate");
    let bound = certificate
        .lemmas
        .iter()
        .find(|lemma| lemma.name == "lift-rule slice access bound")
        .unwrap_or_else(|| panic!("{what}: the access bound of `{sym}`"));
    let verdict = cert::prove(&z3(), bound).expect("live solver");
    assert!(
        matches!(verdict.outcome, Outcome::Refuted(_)),
        "{what}: {verdict:?}"
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_certificates_prove_with_z3() {
    let ir = whole();
    let z3 = z3();
    let runs = CAPS
        .iter()
        .map(|caps| (ir, caps))
        .chain([(standalone(), &CAPS[2])]);
    for (ir, caps) in runs {
        let (f, l) = both(ir, caps);
        for c in [
            lift_struct::certificate(&f, &l, NAME).expect("structural certificate"),
            lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate"),
        ] {
            let verdict = cert::prove(&z3, &c).expect("live solver");
            println!(
                "{caps:?} {}: {:?}, {} lemmas, rlimit {}",
                c.name,
                verdict.outcome,
                c.lemmas.len(),
                verdict.rlimit
            );
            assert!(matches!(verdict.outcome, Outcome::Proved), "{verdict:?}");
        }
    }
    let off_by_one = edited("@llvm.umin.i32(i32 %taps.1", |line| {
        let limit = line.replacen("(i32 %taps.1,", "(i32 %fir.over,", 1);
        format!("  %fir.over = add i32 %taps.1, 1\n{limit}")
    });
    access_bound_refuted(&off_by_one, "inner limit taps.len() + 1");
    let next = key_gen_ir::body(ir, &symbol(ir))
        .lines()
        .find(|line| line.contains(" = add nuw nsw i32 %n."))
        .and_then(|line| line.split_once(" = "))
        .map(|(lhs, _)| lhs.trim().to_string())
        .expect("the outer counter's next value");
    let wrong_index = edited("ptr %y.0, i32 %n.", |line| {
        let (head, _) = line.rsplit_once(", i32 ").expect("the store index");
        format!("{head}, i32 {next}")
    });
    access_bound_refuted(&wrong_index, "store to y[n + 1]");
}
