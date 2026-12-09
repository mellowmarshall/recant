//! Pure scalar module calls (#1026) in the checker, on real programs: the
//! RV32IM IR of the real `aes128.rs` (its `sbox` never inlined) with
//! callers of `sbox` and of a two-argument helper
//! (`recant-lift/tests/support/aes_call_src.rs`). Both readers inline
//! alike and leave each pure scalar call in place; the checker reads each
//! callee apart (`recant_smt::llvm_scall`) to the lifter's list of
//! callees; `lift-struct` of each caller checks its store, its procedures
//! (each callee's compute half) and each call site, and checks each
//! callee's own lift, keeping its lemmas; the certificates are built the
//! same twice. The near misses (recursion, a callee no function of the
//! module, arguments or a result not the callee's) are refused by both
//! readers by name, and the lifted programs mutated at a call site (the
//! wrong callee, swapped arguments, the copy dropped or into another
//! ancilla) or in a procedure are refused by `lift-struct` by name.
//! The whole-run `lift` of each loop-free caller runs each checked site as
//! its effect (`recant_smt::rmir_scall`), the callee's function
//! uninterpreted on both sides and the structural lemmas attached; a
//! site mutant has no checked site and is refused by name, and the loop
//! caller is refused as every lifter-unrolled function is (its reading
//! keeps its loop). On live Z3 every caller's and callee's `lift-struct`
//! and every loop-free caller's whole-run `lift` proves, from a cold cache
//! a guard removes when the test ends, failed or not. #1026's review
//! probes are among the callers: a call on one arm of a branch
//! (`cond_call`), one value for both parameters (`alias_mul`) and a call
//! of a call's result (`sbox_twice`).

#[path = "../../../recant-lift/tests/support/aes_call_ir.rs"]
pub(crate) mod aes_call_ir;

use crate::support::z3;
use aes_call_ir as aes;
use recant_ast::ast::{ExprKind, Stmt, StmtKind};
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_struct, solver};

/// The callers, each with its callees' functions in the module's
/// `calls`/`aes128` (in the lift's order).
const CALLERS: [(&str, &[&str]); 7] = [
    ("sub_word", &["sbox"]),
    ("rcon_chain", &["sbox"]),
    ("mix_row", &["mul"]),
    ("sub_mix", &["sbox", "mul", "sub_double"]),
    ("cond_call", &["sbox"]),
    ("alias_mul", &["mul"]),
    ("sbox_twice", &["sbox"]),
];

fn ir() -> &'static str {
    aes::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn gated_checker() -> &'static llvm_ir::Gated<'static> {
    static G: recant_meter::Once<llvm_ir::Gated<'static>> = recant_meter::Once::new();
    G.get_or_init(|| llvm_ir::gate(ir()).expect("gate checker"))
}

fn gated_lifter() -> &'static recant_lift::Gated<'static> {
    static G: recant_meter::Once<recant_lift::Gated<'static>> = recant_meter::Once::new();
    G.get_or_init(|| recant_lift::gate(ir()).expect("gate lifter"))
}

/// The symbol of `func`: `aes128::sbox`, or a function of `calls`.
fn sym(ir: &str, func: &str) -> String {
    match func {
        "sbox" => aes::sbox(ir),
        f => aes::call_sym(ir, f),
    }
}

/// The checker's reading and the lifted program of `sym` in `ir`.
fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    if std::ptr::eq(ir, self::ir()) {
        let f = llvm_ir::read_gated(gated_checker(), sym)
            .unwrap_or_else(|e| panic!("checker: {sym}: {e}"));
        let l = recant_lift::lift_gated(gated_lifter(), sym)
            .unwrap_or_else(|e| panic!("lifter: {sym}: {e}"));
        return (f, l);
    }
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker: {sym}: {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter: {sym}: {e}"));
    (f, l)
}

#[test]
fn calls_inline_alike_and_both_readers_read_the_same_callees() {
    let ir = ir();
    for (caller, callees) in CALLERS {
        let s = sym(ir, caller);
        let lifter = recant_lift::inlined(ir, &s).map_err(|(n, e)| format!("line {n}: {e}"));
        let checker = recant_smt::llvm_inline::inlined(ir, &s);
        assert_eq!(lifter, checker, "{caller}");
        let calls = aes::body(ir, &s).matches(" call noundef ").count();
        let kept = checker
            .expect("inlines")
            .iter()
            .filter(|l| l.contains(" call noundef "))
            .count();
        assert_eq!(kept, calls, "{caller}: every pure scalar call stays");
        let (f, l) = both(ir, &s);
        let want: Vec<String> = callees.iter().map(|c| sym(ir, c)).collect();
        let read: Vec<&String> = f.callees.iter().map(|c| &c.name).collect();
        let lifted: Vec<&String> = l.callees.iter().map(|c| &c.symbol).collect();
        assert_eq!(
            (read.clone(), lifted),
            (want.iter().collect(), want.iter().collect())
        );
    }
}

#[test]
fn call_near_misses_are_refused_by_both_readers_by_name() {
    for m in aes::near_misses(ir()) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
}

/// The `lift-struct` certificates of every caller and of every callee
/// alone, each built twice to the same text.
fn certificates(ir: &str) -> Vec<Certificate> {
    let mut out: Vec<Certificate> = Vec::new();
    for (caller, callees) in CALLERS {
        for func in callees.iter().chain([&caller]) {
            let name = format!("aes_call::{func}");
            if out.iter().any(|c| c.name == name) {
                continue;
            }
            let (f, l) = both(ir, &sym(ir, func));
            let a = lift_struct::certificate(&f, &l, &name).unwrap_or_else(|e| panic!("{e}"));
            let b = lift_struct::certificate(&f, &l, &name).expect("again");
            assert_eq!(a.lemmas.len(), b.lemmas.len(), "{name}");
            for (x, y) in std::iter::once((&a, &b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
                assert_eq!((&x.name, &x.query), (&y.name, &y.query), "{name}");
            }
            out.push(a);
        }
    }
    out
}

#[test]
fn lift_struct_certificates_are_built_the_same_twice() {
    let certs = certificates(ir());
    assert_eq!(certs.len(), 10, "seven callers, three callees");
    for c in &certs {
        assert!(!c.lemmas.is_empty(), "{}: rule lemmas", c.name);
    }
}

/// `l` with `main`'s statements changed by `edit`, its module lowered
/// again.
fn mutant(l: &Lifted, edit: impl FnOnce(&mut Vec<Stmt>)) -> Lifted {
    let mut m = l.clone();
    let main = m.program.procs.last_mut().expect("main");
    edit(&mut main.body);
    m.module = recant_mir::lower::lower(&m.program).expect("lowers");
    m
}

/// The index of the first statement of `body` that `ok` takes.
fn find(body: &[Stmt], ok: impl Fn(&StmtKind) -> bool) -> usize {
    body.iter().position(|s| ok(&s.kind)).expect("a statement")
}

fn update_of(s: &StmtKind) -> Option<&str> {
    match s {
        StmtKind::Update { x, .. } => Some(x.text.as_str()),
        _ => None,
    }
}

#[test]
fn lifted_mutants_at_call_sites_are_refused_by_lift_struct_by_name() {
    let ir = ir();
    let refused = |f: &Func, m: &Lifted, what: &str, names: &str| {
        let e = lift_struct::certificate(f, m, what).expect_err(what);
        assert!(e.contains(names), "{what}: {e}");
    };
    let (f, l) = both(ir, &sym(ir, "sub_mix"));
    let sbox = recant_lift::scall::proc_name(&sym(ir, "sbox"));
    let wrong = mutant(&l, |b| {
        let k = find(b, |s| matches!(s, StmtKind::Call(_)));
        let j = find(b, |s| matches!(s, StmtKind::Uncall(_)));
        for at in [k, j] {
            if let StmtKind::Call(n) | StmtKind::Uncall(n) = &mut b[at].kind {
                n.text = sbox.clone();
            }
        }
    });
    refused(&f, &wrong, "the wrong callee", "not its call site of");
    let (f, l) = both(ir, &sym(ir, "mix_row"));
    let swapped = mutant(&l, |b| {
        // `mul(a, 2)`'s two argument copies in, exchanged
        let k = find(b, |s| update_of(s).is_some_and(|x| x.ends_with("__in0")));
        let (StmtKind::Update { e: e0, .. }, StmtKind::Update { e: e1, .. }) =
            (b[k].kind.clone(), b[k + 1].kind.clone())
        else {
            panic!("two argument copies")
        };
        for (at, e) in [(k, e1), (k + 1, e0)] {
            if let StmtKind::Update { e: x, .. } = &mut b[at].kind {
                *x = e;
            }
        }
    });
    refused(&f, &swapped, "swapped arguments", "not its call site of");
    let (f, l) = both(ir, &sym(ir, "sub_word"));
    let copy_at = |b: &[Stmt]| find(b, |s| matches!(s, StmtKind::Call(_))) + 1;
    let dropped = mutant(&l, |b| drop(b.remove(copy_at(b))));
    refused(&f, &dropped, "the copy dropped", "not its call site of");
    let other = mutant(&l, |b| {
        let k = copy_at(b);
        let first = b
            .iter()
            .find_map(|s| update_of(&s.kind).filter(|x| x.starts_with('t')));
        let first = first.expect("an ancilla").to_string();
        if let StmtKind::Update { x, .. } = &mut b[k].kind {
            assert_ne!(x.text, first);
            x.text = first;
        }
    });
    refused(
        &f,
        &other,
        "the copy into another ancilla",
        "not its call site of",
    );
    let mut body = l.clone();
    let proc = &mut body.program.procs[0].body;
    let lit = proc.iter_mut().find_map(|s| match &mut s.kind {
        StmtKind::Update { e, .. } => match &mut e.kind {
            ExprKind::Bin(_, _, b) => match &mut b.kind {
                ExprKind::Lit(v) => Some(v),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    *lit.expect("a literal operand") ^= 1;
    body.module = recant_mir::lower::lower(&body.program).expect("lowers");
    refused(&f, &body, "a procedure's literal", "compute half");
}

/// The loop-free callers, whose whole-run `lift` is built: a call on one
/// arm of a branch, one value for both of a callee's parameters and a
/// call's result the next call's argument among them (#1026's review).
const LOOP_FREE: [&str; 6] = [
    "sub_word",
    "mix_row",
    "sub_mix",
    "cond_call",
    "alias_mul",
    "sbox_twice",
];

/// The whole-run `lift` certificate of `func`.
fn whole(ir: &str, func: &str) -> Result<Certificate, String> {
    let (f, l) = both(ir, &sym(ir, func));
    let c = l.checked().expect("checked");
    cert_lift::lift(&f, &c, &Io::of(&l), &format!("aes_call::{func}")).map_err(|e| format!("{e:?}"))
}

#[test]
fn whole_run_lift_runs_each_checked_site_as_its_effect() {
    let ir = ir();
    for func in LOOP_FREE {
        let (a, b) = (whole(ir, func).expect(func), whole(ir, func).expect(func));
        assert_eq!(
            (&a.query, a.lemmas.len()),
            (&b.query, b.lemmas.len()),
            "{func}"
        );
        assert!(a.query.starts_with("(set-logic QF_UFBV)"), "{func}");
        assert!(a.query.contains("(declare-fun scall."), "{func}");
        assert!(!a.lemmas.is_empty(), "{func}: the structural lemmas");
        println!(
            "aes_call::{func} lift: {} bytes, {} lemmas",
            a.query.len(),
            a.lemmas.len()
        );
    }
    let e = whole(ir, "rcon_chain").expect_err("a loop");
    assert!(
        e.contains("a cycle (a loop) that no cut point breaks"),
        "{e}"
    );
    // a site's arguments exchanged: no structurally checked site
    let (f, l) = both(ir, &sym(ir, "mix_row"));
    let m = mutant(&l, |b| {
        let k = find(b, |s| update_of(s).is_some_and(|x| x.ends_with("__in0")));
        b.swap(k, k + 1);
    });
    let c = m.checked().expect("checked");
    let e = cert_lift::lift(&f, &c, &Io::of(&m), "swapped").expect_err("refused");
    assert!(
        format!("{e:?}").contains("a call with no structurally checked site"),
        "{e:?}"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn call_certificates_prove_with_z3() {
    let ir = ir();
    let cache = Cache::standard();
    let z3 = z3();
    for c in certificates(ir) {
        let v = cert::prove_in(&z3, &cache, &c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{} lift-struct ({} lemmas): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
    for func in LOOP_FREE {
        let c = whole(ir, func).expect(func);
        let v = cert::prove_in(&z3, &cache, &c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{} lift ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
}
