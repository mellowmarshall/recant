use crate::fir_filter_ir::{edit, standalone, symbol, whole};
use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::{lift_mem, lift_struct, llvm_ir};

const NAME: &str = "fir::filter_into as a loop";

const BASELINE: [(&str, u32); 3] = [("taps.0", 16), ("x.0", 64), ("y.0", 64)];

const LOOP_LEMMAS: [&str; 3] = [
    "lift-loop invariant",
    "lift-loop bound",
    "lift-loop access bound",
];

fn both(ir: &str) -> (llvm_ir::Func, Lifted) {
    let sym = symbol(ir);
    let f = llvm_ir::read_with(ir, &sym, &BASELINE).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift_with(ir, &sym, &BASELINE).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

fn next_of_n(ir: &str) -> String {
    key_gen_ir::body(ir, &symbol(ir))
        .lines()
        .find(|line| line.contains(" = add nuw nsw i32 %n."))
        .and_then(|line| line.split_once(" = "))
        .map(|(lhs, _)| lhs.trim().to_string())
        .expect("the outer counter's next value")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_as_a_loop_readers_agree_at_the_baseline_profile() {
    for ir in [whole(), standalone()] {
        let (f, l) = both(ir);
        assert_eq!(l.unrolled.len(), 1);
        let found = lift_struct::check(&f, &l).expect("structural agreement");
        for name in LOOP_LEMMAS {
            assert!(found.lemmas.iter().any(|c| c.name == name), "{name}");
        }
        assert!(
            !found
                .lemmas
                .iter()
                .any(|c| c.name.starts_with("lift-bound"))
        );
        lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate");
    }
}

fn refused_by_the_checker(ir: &str, l: &Lifted) -> String {
    let f =
        llvm_ir::read_with(ir, &symbol(ir), &BASELINE).unwrap_or_else(|e| panic!("checker: {e}"));
    lift_struct::check(&f, l).map(|_| ()).unwrap_err()
}

fn refused_by_the_lifter(ir: &str) -> String {
    let sym = symbol(ir);
    recant_lift::lift_with(ir, &sym, &BASELINE)
        .map(|_| ())
        .unwrap_err()
        .to_string()
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_as_a_loop_near_misses_are_refused_by_both_readers() {
    let (_, real) = both(whole());
    let next = next_of_n(whole());
    let by_two = edit(whole(), &format!("{next} = add nuw nsw i32 %n."), |line| {
        line.replacen(", 1", ", 2", 1)
    });
    let ule = edit(whole(), &format!("icmp eq i32 {next},"), |line| {
        line.replacen("icmp eq", "icmp ule", 1)
    });
    let loaded = edit(whole(), "ptr %x.0, i32 %_25", |line| {
        line.replacen("ptr %x.0, i32 %_25", "ptr %y.0, i32 %_25", 1)
    });
    let loaded = edit(&loaded, "%y.0, i32 noundef range", |line| {
        line.replacen("nonnull writeonly align 2", "nonnull align 2", 1)
    });
    let start = edit(whole(), "= phi i32 [ %_12, %bb13 ], [ 0,", |line| {
        line.replacen("[ 0,", "[ 1,", 1)
    });
    for (ir, lifter, checker) in [
        (&start, "does not start at 0", "does not start at 0"),
        (
            &by_two,
            "no 32-bit counter from a constant by 1",
            "no 32-bit counter from an integer by 1",
        ),
        (
            &ule,
            "no trip-count bound the lifter can state",
            "exit test is not `icmp eq`",
        ),
        (
            &loaded,
            "the function also loads or stores elsewhere",
            "the function loads or stores elsewhere",
        ),
    ] {
        let lifter_said = refused_by_the_lifter(ir);
        assert!(lifter_said.contains(lifter), "{lifter_said}");
        let checker_said = refused_by_the_checker(ir, &real);
        assert!(checker_said.contains(checker), "{checker_said}");
    }
    for param in ["y.0", "x.0"] {
        let attrs = if param == "y.0" {
            "writeonly"
        } else {
            "readonly"
        };
        let full =
            format!("ptr noalias nofree noundef nonnull {attrs} align 2 captures(none) %{param}");
        let aliased = edit(whole(), "%y.0, i32 noundef range", |line| {
            line.replacen(&full, &full.replacen("noalias ", "", 1), 1)
        });
        let lifter = refused_by_the_lifter(&aliased);
        assert!(
            lifter.contains(&format!("`%{param}` that is not `noalias`")),
            "{lifter}"
        );
        let checker = llvm_ir::read_with(&aliased, &symbol(&aliased), &BASELINE)
            .map(|_| ())
            .unwrap_err();
        assert!(
            checker.contains(&format!("`%{param}` is not `noalias`")),
            "{checker}"
        );
    }
}

fn refuted(mutant: &str, lemma: &str, what: &str) {
    let (f, l) = both(mutant);
    let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{what}: {e}"));
    let c = found
        .lemmas
        .iter()
        .find(|c| c.name == lemma)
        .unwrap_or_else(|| panic!("{what}: no lemma {lemma}"));
    let verdict = cert::prove(&z3(), c).expect("live solver");
    println!(
        "{what}: {lemma} {:?}, rlimit {}",
        verdict.outcome, verdict.rlimit
    );
    assert!(
        matches!(verdict.outcome, Outcome::Refuted(_)),
        "{what}: {verdict:?}"
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_fir_filter_into_as_a_loop_certificates_prove_with_z3() {
    let z3 = z3();
    for ir in [whole(), standalone()] {
        let (f, l) = both(ir);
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
    }
    let off_by_one = edit(whole(), "@llvm.umin.i32(i32 %taps.1", |line| {
        let limit = line.replacen("(i32 %taps.1,", "(i32 %fir.over,", 1);
        format!("  %fir.over = add i32 %taps.1, 1\n{limit}")
    });
    refuted(
        &off_by_one,
        "lift-loop access bound",
        "inner limit taps.len() + 1",
    );
    let next = next_of_n(whole());
    let past = edit(whole(), "ptr %y.0, i32 %n.", |line| {
        let (head, _) = line.rsplit_once(", i32 ").expect("the store index");
        format!("{head}, i32 {next}")
    });
    refuted(&past, "lift-loop access bound", "store to y[n + 1]");
    let wraps = edit(whole(), "%n.sroa.0.022 = phi i32", |line| {
        format!("  %zz = phi i32 [ %zz.next, %bb13 ], [ -2, %bb3.preheader ]\n{line}")
    });
    let wraps = edit(&wraps, "ptr %y.0, i32 %n.sroa.0.022", |line| {
        let store = line.replacen("i32 %n.sroa.0.022", "i32 %zz.i", 1);
        format!("  %zz.next = add nuw i32 %zz, 1\n  %zz.i = add i32 %zz, 2\n{store}")
    });
    refuted(
        &wraps,
        "lift-loop invariant",
        "a counter from -2 that wraps under nuw",
    );
}
