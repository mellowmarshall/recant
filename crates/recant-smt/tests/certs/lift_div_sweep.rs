//! The reciprocal's lemmas across divisors (#366): every `udiv` and `urem`
//! by a constant that `recant_lift::rules::div_const` lifts as one
//! expression, at 8 and 16 bits, for every divisor up to 256 and a spread
//! of larger 16-bit ones, proves (a `urem`: its quotient lemma and its end
//! lemma), and the worst rlimit is printed with its share of
//! `ATTEMPT_RLIMIT`. A form near the limit could be refused in a real
//! program where the chain proves it, so the worst share is pinned.

use recant_lift::ops::{self, Arg};
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_rules;
use recant_smt::llvm_ir;
use recant_smt::solver::ATTEMPT_RLIMIT;

/// The divisors swept at width `w`: every one up to 256 below `2^w`, and
/// at 16 bits a spread of larger ones (primes, `2^k +- 1`, the top).
fn divisors(w: u32) -> Vec<u32> {
    let top = (1u32 << w) - 1;
    let mut cs: Vec<u32> = (2..=256).collect();
    cs.extend([
        257, 300, 641, 1000, 1023, 1025, 4095, 4097, 10_000, 32_767, 32_769, 65_521, 65_535,
    ]);
    cs.retain(|&c| c <= top);
    cs
}

/// The divisor `c` of `i{w}` as LLVM prints it: signed, in the type's
/// range (`129` at `i8` is `-127`); the reader's gate refuses any other
/// form (#574).
fn printed(c: u32, w: u32) -> i64 {
    let c = i64::from(c);
    match c >= 1 << (w - 1) {
        true => c - (1 << w),
        false => c,
    }
}

/// The worst share of the attempt limit any reciprocal lemma may take.
const WORST_SHARE: f64 = 0.25;

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh (the reciprocal sweep, by hand)"]
fn opt_in_every_reciprocal_lemma_proves_well_inside_the_limit() {
    let z3 = crate::support::z3();
    let mut certs = Vec::new();
    for w in [8u32, 16] {
        let x = Arg {
            e: ops::var("x0"),
            k: None,
        };
        for c in divisors(w) {
            if c.is_power_of_two() {
                continue;
            }
            for op in ["udiv", "urem"] {
                let one = recant_lift::rules::div_const(
                    if op == "udiv" {
                        recant_lift::llvm::Div::Udiv
                    } else {
                        recant_lift::llvm::Div::Urem
                    },
                    w,
                    &x,
                    c,
                );
                if one.is_none() {
                    continue;
                }
                let k = printed(c, w);
                let ir = format!(
                    "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef i{w} @f(i{w} noundef %a) unnamed_addr {{\nstart:\n  %q = {op} i{w} %a, {k}\n  ret i{w} %q\n}}\n"
                );
                let f = llvm_ir::read(&ir, "f").expect("read");
                let i = &f.blocks[0].insts[0];
                let m = lift_rules::matched(i).expect("matched");
                // the reader takes the printed constant as the divisor `c`
                let read = lift_rules::placeholders(&m.args)[1].k;
                let mask = ((1u64 << w) - 1) as u32;
                assert_eq!(read.map(|k| k & mask), Some(c), "i{w} {op} by {k}");
                for l in lift_rules::lemmas(i, &m).expect("built") {
                    assert!(l.name.contains("by a constant"), "{}", l.name);
                    let what = l.name.trim_start_matches("lift-div ").to_string();
                    certs.push((format!("i{w} by {c}: {what}"), l));
                }
            }
        }
    }
    // four solvers at once: a shared host's memory, not cert_par's one per core
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<_> = certs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((_, c)) = certs.get(k) else { break };
                    *out[k].lock().expect("unpoisoned") = Some(cert::prove(&z3, c));
                }
            }));
        }
    });
    let verdicts = out
        .into_iter()
        .map(|v| v.into_inner().expect("unpoisoned").expect("run"));
    let mut worst = (0u64, String::new());
    for ((name, _), v) in certs.iter().zip(verdicts) {
        let v = v.unwrap_or_else(|e| panic!("{name}: {e}"));
        println!(
            "lift-div-sweep: {name:<20} {:?} rlimit {}",
            v.outcome, v.rlimit
        );
        assert_eq!(v.outcome, Outcome::Proved, "{name}");
        if v.rlimit > worst.0 {
            worst = (v.rlimit, name.clone());
        }
    }
    let share = worst.0 as f64 / ATTEMPT_RLIMIT as f64;
    println!(
        "lift-div-sweep: {} lemmas; worst {} at rlimit {} ({:.1}% of the attempt limit)",
        certs.len(),
        worst.1,
        worst.0,
        share * 100.0
    );
    assert!(share < WORST_SHARE, "{} at {:.1}%", worst.1, share * 100.0);
}
