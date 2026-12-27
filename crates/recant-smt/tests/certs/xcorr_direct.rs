use crate::support::z3;
use crate::xcorr_direct_ir::{
    edit, host_wide_slice, outer_counter, standalone, standalone_dbg2, symbol, whole, whole_dbg2,
};
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::{lift_mem, lift_struct, lift_two64, llvm_ir};

const NAME: &str = "xcorr::direct_into";
const BASELINE: [(&str, u32); 3] = [("x.0", 32), ("y.0", 16), ("out.0", 47)];
const LOOP_NEAR: [(&str, u32); 3] = [("x.0", 64), ("y.0", 32), ("out.0", 95)];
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

fn refused_by_lifter(ir: &str, caps: &[(&str, u32)], what: &str) -> String {
    match recant_lift::lift_with(ir, &symbol(ir), caps) {
        Err(e) => e.to_string(),
        Ok(l) => panic!(
            "lifter expected refusal `{what}`, got Ok(unrolled={}, stats={:?})",
            l.unrolled.len(),
            l.stats
        ),
    }
}

fn refused_by_checker_read(ir: &str, what: &str) -> String {
    llvm_ir::read_with(ir, &symbol(ir), &BASELINE)
        .map(|_| ())
        .expect_err(what)
}

fn refused_by_checker_struct(ir: &str, real: &Lifted, what: &str) -> String {
    let f =
        llvm_ir::read_with(ir, &symbol(ir), &BASELINE).unwrap_or_else(|e| panic!("checker: {e}"));
    lift_struct::check(&f, real).map(|_| ()).expect_err(what)
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_xcorr_direct_into_readers_agree_across_dbg0_dbg2_and_standalone() {
    for ir in [whole(), whole_dbg2(), standalone(), standalone_dbg2()] {
        let (f, l) = both(ir);
        assert_eq!(f.slices.len(), 3);
        assert_eq!(l.unrolled.len(), 1);
        assert_eq!(l.unrolled[0].times, 16);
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
        assert!(
            !lift_two64::lemmas(&f).expect("two64 lemmas").is_empty(),
            "two64 lemmas must cover the i64 accumulator"
        );
        lift_struct::certificate(&f, &l, NAME).expect("structural certificate");
        lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate");
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_xcorr_direct_into_near_misses_are_refused_by_both_readers() {
    let ir = whole();
    let (_, real) = both(ir);
    let (counter, next) = outer_counter(ir);
    let out_param = "%out.0, i32 noundef range(i32 0, 268435456)";

    let readonly = edit(ir, out_param, |line| {
        line.replacen("nonnull writeonly align 8", "nonnull readonly align 8", 1)
    });
    let wrong_range = edit(ir, out_param, |line| {
        line.replacen("range(i32 0, 268435456)", "range(i32 0, 134217728)", 1)
    });
    let range_four = edit(ir, out_param, |line| {
        line.replacen("range(i32 0, 268435456)", "range(i32 0, 536870912)", 1)
    });
    let no_noalias_out = edit(ir, out_param, |line| {
        line.replacen(
            "ptr noalias nofree noundef nonnull writeonly align 8 captures(none) %out.0",
            "ptr nofree noundef nonnull writeonly align 8 captures(none) %out.0",
            1,
        )
    });
    let bad_stride = edit(
        ir,
        "getelementptr inbounds nuw [8 x i8], ptr %out.0",
        |line| line.replacen("[8 x i8]", "[4 x i8]", 1),
    );
    let narrow_store = edit(ir, "store i64 ", |line| {
        let (lhs, rhs) = line.split_once(", ptr ").expect("store");
        let val = lhs.trim_start().strip_prefix("store ").expect("store val");
        format!("  %trunc.bad = trunc {val} to i32\n  store i32 %trunc.bad, ptr {rhs}")
    });
    let loaded_wide = edit(ir, "store i64 ", |line| {
        let (_, ptr_tail) = line.split_once(", ptr ").expect("store");
        let ptr = ptr_tail.split(',').next().expect("ptr");
        format!("  %bad.ld = load i64, ptr {ptr}, align 8\n{line}")
    });
    let loaded_wide = edit(&loaded_wide, out_param, |line| {
        line.replacen("nonnull writeonly align 8", "nonnull align 8", 1)
    });

    for (bad, lifter_want, checker_want) in [
        (
            &readonly,
            "a slice parameter `%out.0`",
            "slice parameter `%out.0`",
        ),
        (
            &wrong_range,
            "a mutable slice parameter `%out.0`",
            "mutable slice parameter `%out.0`",
        ),
        (
            &range_four,
            "a pointer into `%out.0`",
            "a pointer into array `ptr %out.0`",
        ),
        (
            &no_noalias_out,
            "`%out.0` that is not `noalias`",
            "`%out.0` is not `noalias`",
        ),
        (
            &bad_stride,
            "a pointer into `%out.0`",
            "a pointer into array `ptr %out.0`",
        ),
        (
            &narrow_store,
            "a pointer into `%out.0`",
            "into 8-byte slice `%out.0`",
        ),
        (
            &loaded_wide,
            "a pointer into `%out.0`",
            "load from 8-byte slice `%out.0`",
        ),
    ] {
        let l = refused_by_lifter(bad, &BASELINE, lifter_want);
        assert!(l.contains(lifter_want), "lifter `{lifter_want}`: {l}");
        let c = refused_by_checker_read(bad, checker_want);
        assert!(c.contains(checker_want), "checker `{checker_want}`: {c}");
    }

    let start_one = edit(ir, &format!("{counter} = phi i32 "), |line| {
        line.replacen("[ 0,", "[ 1,", 1)
    });
    let by_two = edit(
        ir,
        &format!("{next} = add nuw nsw i32 {counter}, 1"),
        |line| line.replacen(", 1", ", 2", 1),
    );
    let ule = edit(ir, &format!("icmp eq i32 {next},"), |line| {
        line.replacen("icmp eq", "icmp ule", 1)
    });
    let dup_store = edit(ir, "store i64 ", |line| format!("{line}\n{line}"));
    for (bad, lifter_want, checker_want) in [
        (&start_one, "does not start at 0", "does not start at 0"),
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
            &dup_store,
            "stores into `%out.0` twice",
            "stores into `%out.0` twice",
        ),
    ] {
        let l = refused_by_lifter(bad, &LOOP_NEAR, lifter_want);
        assert!(l.contains(lifter_want), "lifter `{lifter_want}`: {l}");
        let c = refused_by_checker_struct(bad, &real, checker_want);
        assert!(c.contains(checker_want), "checker `{checker_want}`: {c}");
    }

    let host_ir = host_wide_slice();
    let host_l = recant_lift::lift_with(host_ir, "write_wide", &[("out.0", 4)])
        .map(|_| ())
        .unwrap_err()
        .to_string();
    let host_c = llvm_ir::read_with(host_ir, "write_wide", &[("out.0", 4)])
        .map(|_| ())
        .unwrap_err();
    assert!(
        host_l.contains("a mutable slice parameter `%out.0`"),
        "{host_l}"
    );
    assert!(
        host_c.contains("mutable slice parameter `%out.0`"),
        "{host_c}"
    );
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
        "{what}: {:?}",
        verdict.outcome
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_xcorr_direct_into_certificates_prove_with_z3_and_refute_mutants() {
    let z3 = z3();
    for ir in [whole(), whole_dbg2(), standalone(), standalone_dbg2()] {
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
    let ir = whole();
    let (counter, _) = outer_counter(ir);
    let past = edit(
        ir,
        &format!("getelementptr inbounds nuw [8 x i8], ptr %out.0, i32 {counter}"),
        |line| {
            let (head, _) = line.rsplit_once(", i32 ").expect("store index");
            format!("  %idx.past = add i32 {counter}, 1\n{head}, i32 %idx.past")
        },
    );
    refuted(&past, "lift-loop access bound", "store to out[idx + 1]");

    let inner_step = crate::key_gen_ir::body(ir, &symbol(ir))
        .lines()
        .find(|l| l.contains("= add nuw nsw i32 %k.") && l.ends_with(", 1"))
        .expect("inner counter step")
        .trim()
        .to_string();
    let inner_by_two = edit(ir, &inner_step, |line| line.replacen(", 1", ", 2", 1));
    refuted(&inner_by_two, "lift-loop bound", "inner loop step k += 2");

    let wraps = edit(ir, &format!("{counter} = phi i32 "), |line| {
        let (_, tail) = line.split_once('[').expect("phi arm 1");
        let (arm1, _) = tail.split_once(']').expect("arm 1 end");
        let (_, latch) = arm1.split_once(',').expect("latch");
        let (_, rest) = line.split_once("], [").expect("phi arm 2");
        let (arm2, _) = rest.split_once(']').expect("arm 2 end");
        let (_, pre) = arm2.split_once(',').expect("preheader");
        format!(
            "  %zz = phi i32 [ %zz.next, {} ], [ -2, {} ]\n{line}",
            latch.trim(),
            pre.trim()
        )
    });
    let wraps = edit(
        &wraps,
        &format!("getelementptr inbounds nuw [8 x i8], ptr %out.0, i32 {counter}"),
        |line| {
            let store = line.replacen(&format!("i32 {counter}"), "i32 %zz.i", 1);
            format!("  %zz.next = add nuw i32 %zz, 1\n  %zz.i = add i32 %zz, 2\n{store}")
        },
    );
    refuted(
        &wraps,
        "lift-loop invariant",
        "counter from -2 wrapping under nuw",
    );
}
