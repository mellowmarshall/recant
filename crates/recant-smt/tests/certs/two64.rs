//! Two-word `i64` values (#496, `recant_smt::llvm_two64`) on the checker's
//! own reading of the real programs `fir::round_sat_q15` and
//! `iir::round_sat_q14` (the workloads crate's `fir.rs` and `iir.rs`): each
//! 64-bit instruction read as its group of 32-bit instructions, the `lift`
//! and `lift-struct` certificates built with the group lemmas and `lift-sim`
//! on the two-word reading (and, with Z3, proved), and the near misses, each refused or refuted by
//! name: rustc's IR with one line changed (the lifter's twins are in
//! recant-lift's `tests/two64.rs`), the lifted program with a constant
//! changed, and each group with one instruction changed.

use crate::support::two64_ir::{self, PATHS};
use crate::support::{ir, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64::{self, Group, REFUSED};
use recant_smt::{lift_struct, lift_two64, sim_lift};
use recant_syntax::ast::{ExprKind, Stmt, StmtKind};
use std::path::Path;

/// The crate `workloads` of `fir.rs` and `iir.rs` alone, compiled once.
fn dsp_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smt-workloads-dsp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = dir.join("lib.rs");
        std::fs::write(&src, two64_ir::root(env!("CARGO_MANIFEST_DIR"))).expect("the root");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

fn sym(path: &str) -> String {
    llvm_ir::defines(dsp_ir())
        .into_iter()
        .find(|s| crate::support::demangled(s) == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

fn both(path: &str) -> (Func, Lifted) {
    let s = sym(path);
    let f = llvm_ir::read(dsp_ir(), &s).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift(dsp_ir(), path).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

const RULES: [&str; 5] = ["add", "ashr", "smax", "smin", "trunc"];

/// The checker reads each real program's `i64` parameter as two words and
/// its five 64-bit instructions as their groups, and builds every lift
/// certificate, each with the five group lemmas.
#[test]
fn the_checker_reads_two_word_values_and_builds_the_certificates() {
    for path in PATHS {
        let (f, l) = both(path);
        let params: Vec<(&str, u32)> = f
            .params
            .iter()
            .map(|p| (p.name.as_str(), p.width))
            .collect();
        assert_eq!(params, [("acc.lo", 32), ("acc.hi", 32)], "{path}");
        let rules: Vec<String> = lift_two64::lemmas(&f)
            .expect("lemmas")
            .iter()
            .map(|c| c.name.clone())
            .collect();
        let want: Vec<String> = RULES
            .iter()
            .map(|r| format!("lift-rule two-word {r}"))
            .collect();
        let mut sorted = rules.clone();
        sorted.sort();
        assert_eq!(sorted, want, "{path}");
        let c = l.checked().expect("checked");
        let lift = cert_lift::lift(&f, &c, &Io::of(&l), path).expect("lift");
        assert_eq!(lift.lemmas.len(), 5, "{path}: lift");
        // lift-sim states the two-word reading; its group lemmas are
        // lift's and lift-struct's (a split query carries no lemma)
        let sim = sim_lift::lift(&f, &l, path).expect("lift-sim");
        assert!(sim.lemmas.is_empty(), "{path}: lift-sim");
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        for r in &want {
            assert!(st.lemmas.iter().any(|c| &c.name == r), "{path}: {r}");
        }
    }
}

/// `l` with the literal `from` changed to `to` in its `main`, both halves.
fn changed(l: &Lifted, from: u32, to: u32) -> Lifted {
    fn walk(e: &mut recant_syntax::ast::Expr, from: u32, to: u32, n: &mut usize) {
        match &mut e.kind {
            ExprKind::Lit(v) if *v == from => {
                *v = to;
                *n += 1;
            }
            ExprKind::Bin(_, a, b) => {
                walk(a, from, to, n);
                walk(b, from, to, n);
            }
            ExprKind::Shift(_, a, _) | ExprKind::Not(a) => walk(a, from, to, n),
            _ => {}
        }
    }
    let mut l = l.clone();
    let mut n = 0;
    for p in l.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        for s in &mut p.body {
            if let Stmt {
                kind: StmtKind::Update { e, .. },
                ..
            } = s
            {
                walk(e, from, to, &mut n);
            }
        }
    }
    assert_eq!(n, 2, "the step and its undo");
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

/// The lifted program with the low word of `2^14` changed is refused by
/// the structural check (no solver): its statement is not the group's.
#[test]
fn a_changed_group_statement_is_refused_by_the_structural_check() {
    let (f, l) = both(PATHS[0]);
    let e = lift_struct::check(&f, &changed(&l, 16384, 16385)).expect_err("refused");
    assert!(e.contains("instance") || e.contains("not"), "{e}");
}

/// The near misses on the checker's reading: each refused by the two-word
/// reading by name, and `read` keeps the first readings' refusal (the
/// two-word reading adds nothing to it). The 64-bit return word is refused
/// by the gate, as the 64-bit reading reads the signature (the form takes
/// a 64-bit result word only from a return slot's `store i64`, #998).
#[test]
fn near_misses_of_the_two_word_form_are_refused_by_the_checker() {
    let s = sym(PATHS[0]);
    let mut n = 0;
    for nm in two64_ir::near_misses(dsp_ir()) {
        let e = llvm_two64::read(&nm.ir, &s).expect_err(nm.what);
        assert!(
            e.contains(nm.checker)
                && (e.starts_with(REFUSED) || nm.checker == "type `i64`" || gated(nm.checker)),
            "{}: {:?} not in {e:?}",
            nm.what,
            nm.checker
        );
        let first = llvm_ir::read(&nm.ir, &s).expect_err(nm.what);
        assert!(!first.contains("two-word"), "{}: {first}", nm.what);
        n += 1;
    }
    assert_eq!(n, 14);
}

/// `g` with `change` on its instruction named `r.<name>` (or `r`).
fn edit(g: &Group, name: &str, change: &dyn Fn(&mut Kind)) -> Group {
    let mut g = g.clone();
    let v = g.wide.name.clone().expect("named");
    let want = if name.is_empty() {
        v
    } else {
        format!("{v}.{name}")
    };
    let i = g
        .words
        .iter_mut()
        .find(|i| i.name.as_deref() == Some(want.as_str()))
        .unwrap_or_else(|| panic!("no {want}"));
    change(&mut i.kind);
    g
}

/// Each group of `round_sat_q15` with one instruction changed, a near miss
/// of its rule: the high word's sum without the carry, a logical shift for
/// the high word, a signed compare of the low words (`smax`), the `smax`
/// compare in `smin`, and the high word truncated.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let of = |r: &str| {
        f.groups
            .iter()
            .find(|g| {
                matches!(&g.wide.kind,
                    Kind::Bin { op, .. } | Kind::Cast { op, .. } if op == r)
                    || matches!(&g.wide.kind, Kind::Intrinsic(n, _) if n == r)
            })
            .unwrap_or_else(|| panic!("no group {r}"))
    };
    let pred = |p: &'static str| {
        move |k: &mut Kind| {
            if let Kind::Icmp { pred, .. } = k {
                *pred = p.into();
            }
        }
    };
    vec![
        (
            "add without the carry",
            edit(of("add"), "hi", &|k| {
                if let Kind::Bin { b, .. } = k {
                    *b = Arg::Int(0);
                }
            }),
        ),
        (
            "ashr with lshr for the high word",
            edit(of("ashr"), "hi", &|k| {
                if let Kind::Bin { op, .. } = k {
                    *op = "lshr".into();
                }
            }),
        ),
        (
            "smax with a signed low compare",
            edit(of("smax"), "t3", &pred("sgt")),
        ),
        (
            "smin with smax's compare",
            edit(of("smin"), "t1", &pred("sgt")),
        ),
        (
            "trunc of the high word",
            edit(of("trunc"), "", &|k| {
                if let Kind::Cast {
                    a: Arg::Local(n), ..
                } = k
                {
                    *n = n.replace(".lo", ".hi");
                }
            }),
        ),
    ]
}

/// With Z3: for each real program, `lift` (with its group lemmas),
/// `lift-sim` and every `lift-struct` lemma prove; the lifted program
/// with the low word of `2^(s-1)` changed is refuted by `lift`; each
/// group with one instruction changed is refuted; and a group whose bits
/// are right but whose word is poison ([`poison_group`]) is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn round_sat_is_certified_and_its_near_misses_refuted() {
    let z3 = z3();
    let proved = |q: &recant_smt::cert::Certificate| {
        assert_eq!(
            prove(&z3, q).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            q.name
        );
    };
    for (k, path) in PATHS.iter().enumerate() {
        let (f, l) = both(path);
        let c = l.checked().expect("checked");
        proved(&cert_lift::lift(&f, &c, &Io::of(&l), path).expect("lift"));
        proved(&sim_lift::lift(&f, &l, path).expect("lift-sim"));
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        st.lemmas.iter().for_each(proved);
        let half = 1u32 << (14 - k);
        let bad = changed(&l, half, half + 1);
        let bc = bad.checked().expect("checked");
        let q = cert_lift::lift(&f, &bc, &Io::of(&bad), path).expect("built");
        let v = prove(&z3, &q).expect("z3").outcome;
        assert!(
            matches!(v, Outcome::Refuted(_)),
            "{path}: the changed constant: {v:?}"
        );
    }
    let (f, _) = both(PATHS[0]);
    for (what, g) in wrong_groups(&f) {
        let q = lift_two64::lemma(&g).expect("built");
        let v = prove(&z3, &q).expect("z3").outcome;
        assert!(matches!(v, Outcome::Refuted(_)), "{what}: {v:?}");
    }
    let q = lift_two64::lemma(&poison_group(&f)).expect("built");
    let v = prove(&z3, &q).expect("z3").outcome;
    assert!(
        matches!(v, Outcome::Refuted(_)),
        "a group that makes poison: {v:?}"
    );
}

/// `round_sat_q15`'s `ashr` group as `ashr i64 a, 0`: `lo = (a.lo >> 0) |
/// (a.hi << 32)`, `hi = a.hi >>s 0`. Its bits are the 64-bit `ashr`'s (an
/// oversized shift reads as 0), but `a.hi << 32` is poison in LLVM where
/// the 64-bit `ashr` by 0 is not: the lemma claims the words not poison,
/// so it refutes this group (the composition rests on that claim: a group
/// that makes poison from words that are not would widen the lift
/// certificates' poison waiver).
fn poison_group(f: &Func) -> Group {
    let mut g = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "ashr"))
        .expect("the ashr group")
        .clone();
    let set = |k: &mut Kind, n: u64| {
        if let Kind::Bin { b, .. } = k {
            *b = Arg::Int(n);
        }
    };
    set(&mut g.wide.kind, 0);
    let v = g.wide.name.clone().expect("named");
    for i in &mut g.words {
        let n = match i.name.as_deref().and_then(|n| n.strip_prefix(&v)) {
            Some(".t1") | Some(".hi") => 0,
            Some(".t2") => 32,
            _ => continue,
        };
        set(&mut i.kind, n);
    }
    g
}

/// Is `want` a refusal of the gate (#509, #566), which comes before the
/// two-word reading: a line of no production, a name outside the
/// alphabet, or a local name used at another type than its definition's?
fn gated(want: &str) -> bool {
    want.starts_with("a line of no allowed shape")
        || want.starts_with("a name outside")
        || want.starts_with("a `%` with no name")
        || want.starts_with("a local name used at another type")
}
