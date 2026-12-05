//! Production `recant_workloads::harmonic::{power, exceeds, Detection::flags}`
//! (#1229) in the independent checker (`recant_smt`). Tier 1: byte-for-byte
//! `fixed` walk parity of both readers (neither walks straight-line code)
//! on the whole `recant-workloads` library (`debuginfo=0`), standalone
//! `harmonic.rs` + `fft.rs` (`debuginfo=0`, and `debuginfo=2` cut to each
//! function), and every semantic IR mutant; every
//! near miss refused by name by both readers; `power`'s wrapping return
//! `range` read as it is; `exceeds`' six two-word groups (three `zext i32`,
//! two `mul`, one `icmp ugt`); and every certificate built twice alike
//! (`lift-struct`, `lift`, `lift-sim`, `backend-sim`, `backend-back-sim`, and
//! `lift-mem` for `flags`) with zero backend fallbacks. Tier 3 (live Z3,
//! `Cache::standard()`): every certificate proved, every semantic IR mutant
//! refused by `lift-struct` and refuted whole-run, and the new two-word
//! groups (`zext i32`, `icmp ugt`) refuted with one instruction changed.

#[path = "../../../recant-lift/tests/support/harmonic_ir.rs"]
pub(crate) mod harmonic_ir;

use crate::key_gen_ir;
use crate::support::z3;
use harmonic_ir::Reading;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind, Range};
use recant_smt::llvm_two64::Group;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, lift_two64, sim_lift, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg0_ir() -> &'static str {
    harmonic_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    harmonic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

type Sym = fn(&str) -> String;

const TARGETS: [(&str, Sym); 3] = [
    ("harmonic::power", harmonic_ir::power),
    ("harmonic::exceeds", harmonic_ir::exceeds),
    ("harmonic::Detection::flags", harmonic_ir::flags),
];

/// Both walks (`recant_lift::fixed`, `recant_smt::llvm_fixed`) of `sym`:
/// the same text, or both not taking the function (straight-line code).
fn walk(ir: &str, sym: &str) -> Option<Vec<String>> {
    let lifter = recant_lift::fixed::walked(ir, sym).map_err(|(n, e)| format!("line {n}: {e}"));
    let checker = recant_smt::llvm_fixed::walked(ir, sym);
    assert_eq!(lifter, checker, "{sym}");
    checker.expect("walks")
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

/// Build with `make` twice: the same certificate both times.
fn twice<E: std::fmt::Display>(
    make: impl Fn() -> Result<Certificate, E>,
    kind: &str,
) -> Certificate {
    let c = make().unwrap_or_else(|e| panic!("{kind}: {e}"));
    same_cert(&c, &make().unwrap_or_else(|e| panic!("{kind} again: {e}")));
    c
}

/// Every certificate of `f` and `l`: the five of a scalar function, and
/// `lift-mem` too for one with memory (the backend's on the wrapper),
/// each built twice alike, with zero backend fallbacks both ways.
fn certificates(f: &Func, l: &Lifted, name: &str) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked R-MIR");
    let (run, pisa) = match &l.memory {
        Some(w) => {
            let c = recant_mir::wf::check(&w.module).expect("wrapper checked");
            let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
            (c, p)
        }
        None => {
            let c = l.checked().expect("checked");
            let p = recant_backend::compile(&c).expect("compiles");
            (c, p)
        }
    };
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&run, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "{name}: zero backend fallbacks (backward {back})"
        );
    }
    let mut out = vec![
        (
            "lift-struct",
            twice(|| lift_struct::certificate(f, l, name), "lift-struct"),
        ),
        (
            "lift",
            twice(|| cert_lift::lift(f, &checked, &Io::of(l), name), "lift"),
        ),
        ("lift-sim", twice(|| sim_lift::lift(f, l, name), "lift-sim")),
    ];
    if l.memory.is_some() {
        out.push((
            "lift-mem",
            twice(|| lift_mem::wrapper(f, l, name), "lift-mem"),
        ));
    }
    out.push((
        "backend-sim",
        twice(|| sim_backend::backend(&run, &pisa, name), "backend-sim"),
    ));
    out.push((
        "backend-back-sim",
        twice(
            || sim_backend::backend_back(&run, &pisa, name),
            "backend-back-sim",
        ),
    ));
    out
}

/// The 64-bit instruction kind of group `g`.
fn kind_of(g: &Group) -> String {
    match &g.wide.kind {
        Kind::Cast { op, from, .. } => format!("{op} i{from}"),
        Kind::Bin { op, .. } => op.clone(),
        Kind::Icmp { pred, .. } => format!("icmp {pred}"),
        other => format!("{other:?}"),
    }
}

#[test]
fn harmonic_readers_agree_refuse_near_misses_and_build_certificates() {
    let (ir, s0, s2) = (ir(), dbg0_ir(), dbg2_ir());
    for (name, sym) in TARGETS {
        let whole = llvm_ir::read(s2, &sym(s2)).expect_err(name);
        assert!(whole.contains(harmonic_ir::DBG2_SWITCH), "{name}: {whole}");
        let (cut, s2_sym) =
            harmonic_ir::dbg2_cut(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), sym);
        let w = walk(ir, &sym(ir));
        assert_eq!(walk(s0, &sym(s0)), w, "{name}: whole crate vs dbg0");
        assert_eq!(walk(&cut, &s2_sym).map(|w| w.len()), w.map(|w| w.len()));
        let (f, l) = both(ir, &sym(ir));
        let (f0, _) = both(s0, &sym(s0));
        let (f2, _) = both(&cut, &s2_sym);
        for g in [&f0, &f2] {
            assert_eq!(
                (&g.rets, g.groups.len()),
                (&f.rets, f.groups.len()),
                "{name}"
            );
        }
        let certs = certificates(&f, &l, name);
        assert_eq!(certs.len(), 5 + usize::from(l.memory.is_some()), "{name}");
    }

    let (f, _) = both(ir, &harmonic_ir::power(ir));
    let r = f.ret_range.expect("power's return range");
    assert_eq!(
        r,
        Range {
            lo: 0x8001_0000,
            hi: 0x8000_0001
        }
    );
    assert!(
        r.lo > r.hi,
        "a wrapping range: [0, 2^31] and [2^31 + 2^16, 2^32)"
    );

    let (f, _) = both(ir, &harmonic_ir::exceeds(ir));
    assert_eq!(f.rets, [1], "exceeds returns a `zeroext i1`");
    assert_eq!(
        f.groups.iter().map(kind_of).collect::<Vec<_>>(),
        ["zext i32", "mul", "zext i32", "zext i32", "mul", "icmp ugt"]
    );
    // one lemma per distinct query: `zext i32`, `mul` (its `nuw` only adds
    // poison), `icmp ugt`
    assert_eq!(lift_two64::lemmas(&f).expect("lemmas").len(), 3);

    let mutants = harmonic_ir::mutants(ir);
    assert_eq!(mutants.len(), 7);
    for m in mutants {
        walk(&m.ir, &m.sym);
        both(&m.ir, &m.sym);
    }

    let near = harmonic_ir::near_misses(ir);
    assert_eq!(near.len(), 15);
    for m in near {
        let whole = llvm_ir::read(&m.ir, &m.sym).expect_err(m.what);
        let named = match m.reading {
            Reading::Whole => whole,
            Reading::TwoWord => {
                assert!(whole.contains("type `i64`"), "{}: {whole}", m.what);
                recant_smt::llvm_two64::read(&m.ir, &m.sym).expect_err(m.what)
            }
        };
        assert!(
            named.contains(m.names(true)),
            "checker, {}: {named}",
            m.what
        );
        let lifter = recant_lift::lift(&m.ir, &m.sym)
            .expect_err(m.what)
            .to_string();
        let lifter = match m.reading {
            Reading::Whole => lifter,
            Reading::TwoWord => recant_lift::two64::read(&m.ir, &m.sym)
                .expect_err(m.what)
                .to_string(),
        };
        assert!(
            lifter.contains(m.names(false)),
            "lifter, {}: {lifter}",
            m.what
        );
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): harmonic::{power, exceeds, Detection::flags} certificates"]
fn harmonic_certificates_prove_with_z3() {
    let cache = Cache::standard();
    let ir = ir();
    let start = std::time::Instant::now();
    let mut all = Vec::new();
    for (name, sym) in TARGETS {
        let (f, l) = both(ir, &sym(ir));
        for (kind, c) in certificates(&f, &l, name) {
            all.push((name, kind, c));
        }
    }
    let verdicts = recant_smt::cert_par::each(&all, |(name, kind, c)| {
        let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{name} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (*name, *kind, v.outcome)
    });
    for (name, kind, outcome) in &verdicts {
        assert!(
            matches!(outcome, Outcome::Proved),
            "{name} {kind}: {outcome:?}"
        );
    }
    assert_eq!(
        verdicts.len(),
        16,
        "5 power + 5 exceeds + 6 flags certificates"
    );
    println!(
        "harmonic::{{power, exceeds, Detection::flags}}: all {} certificates proved in {:.2} s",
        verdicts.len(),
        start.elapsed().as_secs_f64()
    );
}

/// `g` with `change` on its instruction named `r.<name>` (or `r`).
fn edit(g: &Group, name: &str, change: &dyn Fn(&mut Kind)) -> Group {
    let mut g = g.clone();
    let v = g.wide.name.clone().expect("named");
    let want = match name {
        "" => v,
        n => format!("{v}.{n}"),
    };
    let i = g
        .words
        .iter_mut()
        .find(|i| i.name.as_deref() == Some(want.as_str()))
        .unwrap_or_else(|| panic!("no {want}"));
    change(&mut i.kind);
    g
}

/// The new two-word groups of `exceeds` (`zext i32`, `icmp ugt`), each
/// with one instruction changed: a near miss of its lemma.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let of = |want: &str| {
        f.groups
            .iter()
            .find(|g| kind_of(g) == want)
            .unwrap_or_else(|| panic!("a `{want}` group"))
    };
    let (zext, ugt) = (of("zext i32"), of("icmp ugt"));
    let pred = |p: &'static str| {
        move |k: &mut Kind| {
            if let Kind::Icmp { pred, .. } = k {
                *pred = p.into();
            }
        }
    };
    vec![
        (
            "zext i32 with a high word of 1",
            edit(zext, "hi", &|k| *k = Kind::Freeze(Arg::Int(1))),
        ),
        (
            "zext i32 with its low word 0",
            edit(zext, "lo", &|k| *k = Kind::Freeze(Arg::Int(0))),
        ),
        (
            "icmp ugt with a signed high compare",
            edit(ugt, "t1", &pred("sgt")),
        ),
        (
            "icmp ugt with `uge` on the low words",
            edit(ugt, "t3", &pred("uge")),
        ),
        (
            "icmp ugt without the high words' equality",
            edit(ugt, "t2", &pred("ne")),
        ),
    ]
}

/// What a certificate of a mutant does: refused by name when built, or
/// proved, or refuted by Z3.
#[derive(Clone, Copy, Debug)]
enum Want {
    Proved,
    Refuted,
    Refused(&'static str),
}

/// Build `built` and check it does what `want` says, printing the verdict.
fn verdict<E: std::fmt::Display>(
    solver: &recant_smt::solver::Z3,
    cache: &Cache,
    what: &str,
    kind: &str,
    built: Result<Certificate, E>,
    want: Want,
) {
    let c = match (built, want) {
        (Err(e), Want::Refused(name)) => {
            let e = e.to_string();
            println!("mutant `{what}` {kind}: refused ({e})");
            return assert!(e.contains(name), "{what} {kind}: {e}");
        }
        (Ok(c), Want::Proved | Want::Refuted) => c,
        (got, _) => panic!(
            "{what} {kind}: want {want:?}, got {:?}",
            got.err().map(|e| e.to_string())
        ),
    };
    let v = cert::prove_in(solver, cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
    println!(
        "mutant `{what}` {kind}: {:?} in {:.3} s, rlimit {}",
        v.outcome, v.secs, v.rlimit
    );
    match want {
        Want::Proved => assert_eq!(v.outcome, Outcome::Proved, "{what} {kind}"),
        _ => assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what} {kind}: {:?}",
            v.outcome
        ),
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): harmonic mutant and group refutation"]
fn harmonic_mutants_and_wrong_groups_refute_with_z3() {
    let cache = Cache::standard();
    let solver = z3();
    let ir = ir();
    let real: Vec<(&str, Func, Lifted)> = TARGETS
        .iter()
        .map(|(n, sym)| {
            let (f, l) = both(ir, &sym(ir));
            (*n, f, l)
        })
        .collect();
    // per mutant: what `lift-struct` names refusing it against the real
    // lifted program (`None`: the same instructions on another field), and
    // the whole-run `lift` and, with memory, `lift-mem` verdicts
    use Want::{Proved, Refused, Refuted};
    let wants: [(Option<&str>, Want, Option<Want>); 7] = [
        (
            Some("`%_0`: the lifter cites Some(\"add\"), the rule is or"),
            Refuted,
            None,
        ),
        (
            Some("the lifter cites Some(\"sext\"), the rule is zext"),
            Refuted,
            None,
        ),
        (Some("not its rule icmp.ugt's instance"), Refuted, None),
        (
            Some("the lifter cites Some(\"icmp.ugt\"), the rule is icmp.sgt"),
            Refuted,
            None,
        ),
        (
            Some("the lifter cites Some(\"or\"), the rule is add"),
            Refuted,
            None,
        ),
        (
            Some("the lifter cites Some(\"or\"), the rule is xor"),
            Refuted,
            Some(Proved),
        ),
        (
            None,
            Proved,
            Some(Refused(
                "[(0, 20, 32, false), (0, 24, 8, false)] (msize Some(32)) is not the checker's [(\"self\", 32, 8, 0, None, None, false)] [(0, 16, 32, false), (0, 24, 8, false)]",
            )),
        ),
    ];
    let mutants = harmonic_ir::mutants(ir);
    assert_eq!(mutants.len(), wants.len());
    for (m, (name, lift, mem)) in mutants.into_iter().zip(wants) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let (_, _, l) = real
            .iter()
            .find(|(n, _, _)| n.ends_with(m.fn_name))
            .expect("the mutant's function");
        let structural = lift_struct::certificate(&f_bad, l, m.what);
        match (name, &structural) {
            (Some(want), Err(e)) => assert!(e.contains(want), "{}: {e}", m.what),
            (None, Ok(_)) => {}
            (want, got) => panic!("{}: want {want:?}, got {got:?}", m.what),
        }
        println!("mutant `{}`: lift-struct {:?}", m.what, structural.err());
        let checked = l.checked().expect("checked");
        let whole = cert_lift::lift(&f_bad, &checked, &Io::of(l), m.what);
        verdict(&solver, &cache, m.what, "lift", whole, lift);
        assert_eq!(l.memory.is_some(), mem.is_some(), "{}", m.what);
        if let Some(want) = mem {
            let c = lift_mem::wrapper(&f_bad, l, m.what);
            verdict(&solver, &cache, m.what, "lift-mem", c, want);
        }
        assert!(
            name.is_some() || matches!(mem, Some(Refused(_))),
            "{}: some certificate tells it apart",
            m.what
        );
    }

    let (_, f, _) = &real[1];
    for c in lift_two64::lemmas(f).expect("lemmas") {
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{}: {:?} in {:.3} s, rlimit {}",
            c.name, v.outcome, v.secs, v.rlimit
        );
        assert_eq!(v.outcome, Outcome::Proved, "{}", c.name);
    }
    for (what, g) in wrong_groups(f) {
        let c = lift_two64::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{what}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}
