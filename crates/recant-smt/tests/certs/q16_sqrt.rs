//! Production `recant_workloads::q16::sqrt_round` (with `q16::isqrt`
//! inlined) and `recant_workloads::q16::sqrt` (#1211) in the independent
//! checker. Tier 1: both readers lower each function to one text
//! (`wide128_arith::lowered`) on the whole crate at `debuginfo=0` and on
//! `q16.rs` alone at `debuginfo=0` and `2`, and on every semantic IR
//! mutant; the checker keeps a group of each new kind (`sub`, `icmp`,
//! `select`, `zext i1`, `zext i32`, the product of two values); both
//! readers refuse every near miss by name (the lifter alone where the
//! loop has no bound it can state: the checker reads the unrolling the
//! lifter states); `lift-struct` is deterministic.
//!
//! Tier 3, live Z3 5.3.3: `lift-struct` of both
//! functions (with the `lift-bound` lemma of the two loops unrolled 65
//! times each, every rule lemma and every `lift-wide128` lemma it rests
//! on) proves on the whole crate and on `q16.rs` alone at `debuginfo=2`;
//! the stated bound proves alone, and so does 64 for `sqrt_round`'s
//! second loop (its worst run, `v >= 2^126`, enters it 64 times; the first
//! loop's 65 are its run at `v = 0`); each semantic mutant is refused by
//! `lift-struct` against the real lifted program; each new group with a
//! field changed is refuted. Tier 1: a statement one iteration short is
//! refused by `lift-struct` (no copy of the program matches it).
//!
//! **Not decided, so not proved:** the whole-run `lift` takes no loop;
//! the unrolled program (9,344 and 9,398 instructions) makes `lift-sim`
//! one query of about 743 MB, and `backend-sim` and `backend-back-sim`
//! pass the PISA-T encoder's 128 MB query limit (`smtlib::MAX_QUERY_BYTES`)
//! before their first step. `lift-mem` has no memory to cover (both are
//! pure scalar functions). The `lift-bound` lemma one iteration short is
//! not refuted within the suite's 1 GB Z3 memory (on Z3 5.3.3 at the
//! attempt limit it is `unknown` after about 250 s, and out of memory
//! with the witness input pinned), so no test runs it.

#[path = "../../../recant-lift/tests/support/q16_sqrt_ir.rs"]
pub(crate) mod q16_sqrt_ir;

use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::{Lifted, Unrolled};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::{lift_marks, lift_struct, lift_wide128, llvm_summary, llvm_unroll, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn alone(dbg: u8) -> &'static str {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    match dbg {
        0 => q16_sqrt_ir::standalone_dbg0(m, t),
        _ => q16_sqrt_ir::standalone_dbg2(m, t),
    }
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn lowered(ir: &str, sym: &str) -> Vec<(usize, String)> {
    let a = recant_lift::wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|(n, e)| panic!("lifter lowered ({sym}) line {n}: {e}"));
    let b = recant_smt::llvm_wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|e| panic!("checker lowered ({sym}): {e}"));
    assert_eq!(a, b, "byte-for-byte wide128_arith::lowered parity ({sym})");
    a
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

/// The two functions of `ir`: name, symbol, result widths.
fn targets(ir: &str) -> [(&'static str, String, Vec<u32>); 2] {
    [
        ("q16::sqrt_round", q16_sqrt_ir::sqrt_round(ir), vec![32; 4]),
        ("q16::sqrt", q16_sqrt_ir::sqrt(ir), vec![8, 8, 32]),
    ]
}

#[test]
fn q16_sqrt_readers_agree_refuse_near_misses_and_build_lift_struct() {
    let ir = ir();
    for (name, sym, rets) in targets(ir) {
        let low = lowered(ir, &sym);
        assert!(
            !low.iter().any(|(_, l)| l.contains("i128")),
            "{name}: no i128 line left"
        );
        for dbg in [0, 2] {
            let other = alone(dbg);
            let osym = match rets.len() {
                4 => q16_sqrt_ir::sqrt_round(other),
                _ => q16_sqrt_ir::sqrt(other),
            };
            // the same instructions; `debuginfo=2` adds its debug records
            let code = |ls: &[(usize, String)]| {
                ls.iter()
                    .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
                    .count()
            };
            assert_eq!(
                code(&lowered(other, &osym)),
                code(&low),
                "{name} alone, debuginfo={dbg}"
            );
        }
        let (f, l) = both(ir, &sym);
        assert_eq!(f.rets, rets, "{name}: result layout");
        let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
        for (kind, has) in [
            ("sub", ops.iter().any(|o| matches!(o, Op::Sub(_)))),
            ("icmp", ops.iter().any(|o| matches!(o, Op::Icmp(..)))),
            ("select", ops.iter().any(|o| matches!(o, Op::Select(..)))),
            ("zext1", ops.iter().any(|o| matches!(o, Op::Zext1))),
            ("mul_gen", ops.iter().any(|o| matches!(o, Op::MulGen(_)))),
        ] {
            assert!(has, "{name}: a {kind} group");
        }
        let c = lift_struct::certificate(&f, &l, name).expect("lift-struct");
        same_cert(&c, &lift_struct::certificate(&f, &l, name).expect("again"));
        assert!(
            c.lemmas.iter().any(|m| m.name.starts_with("lift-bound ")),
            "{name}: the bound lemma"
        );
        // a statement one iteration short matches no copy of the program
        for k in 0..2 {
            let mut short = l.clone();
            short.unrolled[k].times -= 1;
            assert!(
                lift_struct::certificate(&f, &short, name).is_err(),
                "{name}: loop {k} one short"
            );
        }
    }
    let (fs, _) = both(ir, &q16_sqrt_ir::sqrt(ir));
    assert!(
        fs.wide.iter().any(|g| matches!(g.op, Op::Zext32)),
        "q16::sqrt: a zext32 group"
    );
    for m in q16_sqrt_ir::mutants(ir) {
        let _ = lowered(&m.ir, &m.sym);
    }
    for m in q16_sqrt_ir::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        match m.both {
            true => {
                let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
                assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
            }
            false => assert!(
                llvm_ir::read(&m.ir, &m.read).is_ok(),
                "checker reads {}",
                m.what
            ),
        }
    }
}

/// The `lift-bound` lemma of `f` unrolled `times` (per loop, as `l`
/// states its loops).
fn bound(f: &Func, l: &Lifted, times: [usize; 2]) -> Certificate {
    let stated: Vec<Unrolled> = l
        .unrolled
        .iter()
        .zip(times)
        .map(|(u, times)| Unrolled {
            block: u.block.clone(),
            times,
            steps: None,
        })
        .collect();
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("bound lemma")
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::sqrt_round and q16::sqrt lift-struct"]
fn q16_sqrt_lift_struct_proves_with_z3() {
    let cache = Cache::standard();
    let start = std::time::Instant::now();
    let mut proved = 0;
    for (label, ir) in [
        ("whole crate, debuginfo=0", ir()),
        ("q16.rs, debuginfo=2", alone(2)),
    ] {
        for (name, sym, _) in targets(ir) {
            let (f, l) = both(ir, &sym);
            let c = lift_struct::certificate(&f, &l, name).expect("lift-struct");
            let v = cert::prove_in(&z3(), &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
            println!(
                "{name} ({label}) lift-struct ({} lemmas): {:?} in {:.3} s, rlimit {}",
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "{name} ({label})");
            proved += 1;
        }
    }
    assert_eq!(proved, 4);
    println!(
        "q16::{{sqrt_round,sqrt}}: {proved} lift-struct certificates proved in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}

/// `g` with `change` made to it.
fn bad(
    f: &Func,
    what: &str,
    pick: impl Fn(&Group) -> bool,
    change: impl Fn(&mut Group),
) -> (String, Group) {
    let mut g = f
        .wide
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("{what}"))
        .clone();
    change(&mut g);
    (what.to_string(), g)
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::sqrt bounds, mutants and group refutations"]
fn q16_sqrt_bounds_prove_and_mutants_and_bad_groups_refute_with_z3() {
    let cache = Cache::standard();
    let solver = z3();
    let ir = ir();
    let prove = |c: &Certificate| {
        cert::prove_in(&solver, &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs")
    };
    let (fr, lr) = both(ir, &q16_sqrt_ir::sqrt_round(ir));
    let (fs, ls) = both(ir, &q16_sqrt_ir::sqrt(ir));

    // 1. the stated bound proves, and 64 iterations of `sqrt_round`'s
    //    second loop are enough
    for (name, f, l, times) in [
        ("q16::sqrt_round", &fr, &lr, [65, 65]),
        ("q16::sqrt_round", &fr, &lr, [65, 64]),
        ("q16::sqrt", &fs, &ls, [65, 65]),
    ] {
        let v = prove(&bound(f, l, times));
        println!(
            "{name} lift-bound {times:?}: {:?} in {:.3} s",
            v.outcome, v.secs
        );
        assert_eq!(v.outcome, Outcome::Proved, "{name} {times:?}");
    }

    // 2. each semantic IR mutant is refused against the real lifted program
    for m in q16_sqrt_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let real = match m.fn_name {
            "q16::sqrt_round" => &lr,
            _ => &ls,
        };
        let e = lift_struct::certificate(&f_bad, real, m.what).expect_err(m.what);
        println!("semantic mutant `{}`: lift-struct refused ({e})", m.what);
    }

    // 3. each new group with one field changed is refuted
    let groups = [
        bad(
            &fr,
            "mul_gen: word 1 of the wrong second word",
            |g| matches!(g.op, Op::MulGen(_)),
            |g| g.words[1].c = 2,
        ),
        bad(
            &fr,
            "mul_gen: column 2 from word 3",
            |g| matches!(g.op, Op::MulGen(_)),
            |g| g.words[2].from = format!("{}.w3", g.operand),
        ),
        bad(
            &fr,
            "sub: word 2 drops its borrow",
            |g| matches!(g.op, Op::Sub(_)),
            |g| g.words[2].c = 0,
        ),
        bad(
            &fr,
            "icmp ult: word 1 of the wrong first word",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "ult"),
            |g| g.words[1].from = format!("{}.w2", g.operand),
        ),
        bad(
            &fr,
            "icmp eq 0: a constant word 1",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "eq"),
            |g| g.words[0].c = 1,
        ),
        bad(
            &fr,
            "select: a constant arm word 1",
            |g| matches!(g.op, Op::Select(..)),
            |g| g.words[2].off = 1,
        ),
        bad(
            &fr,
            "zext1: word 0 zeroed",
            |g| matches!(g.op, Op::Zext1),
            |g| g.words[0].off = 32,
        ),
        bad(
            &fs,
            "zext32: word 1 the operand",
            |g| matches!(g.op, Op::Zext32),
            |g| g.words[1].off = 0,
        ),
    ];
    for (what, g) in groups {
        let c = lift_wide128::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = prove(&c);
        println!(
            "bad group `{what}`: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}
