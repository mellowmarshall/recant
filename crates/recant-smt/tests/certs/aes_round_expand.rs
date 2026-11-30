//! `aes128::round` and `aes128::expand_key` (#1031, S2 of #1025) in the
//! checker, on their real RV32IM IR in the whole `recant-workloads`
//! library: both readers walk the fixed arrays on their constants
//! (`recant_lift::fixed`, `recant_smt::llvm_fixed`, written apart) to the
//! same text byte for byte, on the real functions and on their IR
//! mutants; both read the same callee (`sbox`); the near misses are
//! refused by both readers by name; `lift-struct` (with `sbox`'s own) and
//! `lift-mem` are built the same twice; the lifted programs mutated at a
//! call site or in the procedure are refused by `lift-struct` by name. On
//! live Z3 every `lift-struct` and `lift-mem` and both whole-run `lift`s
//! (each site run as its effect, `recant_smt::rmir_scall`) prove, from a
//! cold cache that a guard removes when the test ends.

#[path = "../../../recant-lift/tests/support/aes_round_expand_ir.rs"]
pub(crate) mod aes_round_expand_ir;

use crate::key_gen_ir;
use crate::support::z3;
use aes_round_expand_ir as aes;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, solver};
use recant_syntax::ast::{ExprKind, Stmt, StmtKind};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The checker's reading and the lifted program of `aes128::<func>`.
fn both(ir: &str, func: &str) -> (Func, Lifted) {
    let s = aes::sym(ir, func);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {func}: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {func}: {e}"));
    (f, l)
}

/// Both walks' texts of `@sym` in `ir`, equal byte for byte.
pub(crate) fn walked(ir: &str, sym: &str) -> Vec<String> {
    let lifter = recant_lift::fixed::walked(ir, sym).map_err(|(n, e)| format!("line {n}: {e}"));
    let checker = recant_smt::llvm_fixed::walked(ir, sym);
    assert_eq!(lifter, checker, "{sym}");
    checker.expect("walks").expect("the walk takes it")
}

#[test]
fn both_walks_write_one_text_and_read_one_callee() {
    let ir = ir();
    for (func, lines, calls) in [("round", 276, 16), ("expand_key", 1405, 40)] {
        let text = walked(ir, &aes::sym(ir, func));
        let body = &text[1..];
        let sbox = format!("call noundef i8 @{}(", aes::sym(ir, "sbox"));
        assert_eq!(body.len(), lines, "{func}: lines written");
        assert_eq!(
            body.iter().filter(|l| l.contains(&sbox)).count(),
            calls,
            "{func}"
        );
        assert!(
            !body
                .iter()
                .any(|l| l.contains("null") || l.contains("alloca")),
            "{func}"
        );
        let (f, l) = both(ir, func);
        let read: Vec<&String> = f.callees.iter().map(|c| &c.name).collect();
        let lifted: Vec<&String> = l.callees.iter().map(|c| &c.symbol).collect();
        assert_eq!(
            (read, lifted),
            (vec![&aes::sym(ir, "sbox")], vec![&aes::sym(ir, "sbox")])
        );
    }
    assert_eq!(
        recant_smt::llvm_fixed::walked(ir, &aes::sym(ir, "sbox")),
        Ok(None)
    );
    for (what, func, m) in aes::mutants(ir) {
        let text = walked(&m, &aes::sym(&m, func));
        assert!(text.len() > 100, "{what}");
    }
}

#[test]
fn walk_near_misses_are_refused_by_both_readers_by_name() {
    for m in aes::near_misses(ir()) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
}

/// The `lift-struct` certificates of `round`, `expand_key` and `sbox`
/// alone and the `lift-mem` certificates of `round` and `expand_key`,
/// each built twice to the same text.
fn certificates(ir: &str) -> Vec<(&'static str, Certificate)> {
    let same = |a: &Certificate, b: &Certificate| {
        assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
        for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
            assert_eq!((&x.name, &x.query), (&y.name, &y.query));
        }
    };
    let mut out = Vec::new();
    for func in ["sbox", "round", "expand_key"] {
        let (f, l) = both(ir, func);
        let name = format!("aes128::{func}");
        let s = lift_struct::certificate(&f, &l, &name).unwrap_or_else(|e| panic!("{e}"));
        same(&s, &lift_struct::certificate(&f, &l, &name).expect("again"));
        out.push(("lift-struct", s));
        if func != "sbox" {
            let m = lift_mem::wrapper(&f, &l, &name).unwrap_or_else(|e| panic!("{e:?}"));
            same(&m, &lift_mem::wrapper(&f, &l, &name).expect("again"));
            out.push(("lift-mem", m));
        }
    }
    out
}

#[test]
fn certificates_are_built_the_same_twice() {
    let certs = certificates(ir());
    assert_eq!(certs.len(), 5, "three lift-struct, two lift-mem");
    for (kind, c) in &certs {
        println!(
            "{} {kind}: {} bytes, {} lemmas",
            c.name,
            c.query.len(),
            c.lemmas.len()
        );
    }
}

/// `l` with `main`'s statements changed by `edit`, lowered again.
fn mutant(l: &Lifted, edit: impl FnOnce(&mut Vec<Stmt>)) -> Lifted {
    let mut m = l.clone();
    let main = m.program.procs.last_mut().expect("main");
    edit(&mut main.body);
    m.module = recant_mir::lower::lower(&m.program).expect("lowers");
    m
}

fn update_of(s: &StmtKind) -> Option<&str> {
    match s {
        StmtKind::Update { x, .. } => Some(x.text.as_str()),
        _ => None,
    }
}

/// The lifted programs of `func` (read `f`, lifted `l`) mutated at a
/// call site of `sbox` (two sites' bytes exchanged, a copy dropped, a copy
/// into another ancilla) or in the procedure (a literal of its compute
/// half), each refused by `lift-struct` by name. #1025 S3 runs it on
/// `encrypt_block` too.
pub(crate) fn site_mutants_are_refused(f: &Func, l: &Lifted, func: &str) {
    let refused = |m: &Lifted, what: &str, names: &str| {
        let e = lift_struct::certificate(f, m, what).expect_err(what);
        assert!(e.contains(names), "{func}, {what}: {e}");
    };
    let call = |b: &[Stmt]| {
        b.iter()
            .position(|s| matches!(s.kind, StmtKind::Call(_)))
            .expect("a call")
    };
    // two sites' arguments into the procedure exchanged
    let swapped = mutant(l, |b| {
        let first = call(b);
        let second = first + 1 + call(&b[first + 1..]);
        let (StmtKind::Update { e: a, .. }, StmtKind::Update { e: c, .. }) =
            (b[first - 1].kind.clone(), b[second - 1].kind.clone())
        else {
            panic!("two argument copies")
        };
        assert_ne!(a, c);
        for (at, e) in [(first - 1, c), (second - 1, a)] {
            if let StmtKind::Update { e: x, .. } = &mut b[at].kind {
                *x = e;
            }
        }
    });
    refused(
        &swapped,
        "two sites' bytes exchanged",
        "not its call site of",
    );
    let dropped = mutant(l, |b| drop(b.remove(call(b) + 1)));
    refused(&dropped, "the copy dropped", "not its call site of");
    let other = mutant(l, |b| {
        let k = call(b) + 1;
        let to = update_of(&b[k].kind).expect("the copy").to_string();
        let first = b
            .iter()
            .find_map(|s| update_of(&s.kind).filter(|x| x.starts_with('t') && *x != to));
        let first = first.expect("another ancilla").to_string();
        if let StmtKind::Update { x, .. } = &mut b[k].kind {
            x.text = first;
        }
    });
    refused(
        &other,
        "the copy into another ancilla",
        "not its call site of",
    );
    let mut body = l.clone();
    let lit = body.program.procs[0]
        .body
        .iter_mut()
        .find_map(|s| match &mut s.kind {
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
    refused(&body, "the S-box procedure's literal", "compute half");
}

#[test]
fn lifted_mutants_are_refused_by_lift_struct_by_name() {
    let ir = ir();
    for func in ["round", "expand_key"] {
        let (f, l) = both(ir, func);
        site_mutants_are_refused(&f, &l, func);
    }
}

/// A cold certificate cache, removed when the test ends (passed or not).
pub(crate) struct Cold(pub(crate) std::path::PathBuf);

impl Drop for Cold {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn round_and_expand_key_certificates_prove_with_z3() {
    let ir = ir();
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("aes-round-expand-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let z3 = z3();
    for (kind, c) in certificates(ir) {
        let v = cert::prove_in(&z3, &cache, &c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{} {kind}: {:?}",
            c.name,
            v.outcome
        );
    }
    // the whole-run `lift`, each S-box site run as its effect
    for func in ["round", "expand_key"] {
        let (f, l) = both(ir, func);
        let c = l.checked().expect("checked");
        let name = format!("aes128::{func}");
        let w = cert_lift::lift(&f, &c, &Io::of(&l), &name).unwrap_or_else(|e| panic!("{e:?}"));
        let v = cert::prove_in(&z3, &cache, &w, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{name} lift ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            w.query.len(),
            w.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{name} lift: {:?}",
            v.outcome
        );
    }
}
