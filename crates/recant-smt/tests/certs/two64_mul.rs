//! The two-word 64-bit product (#496, `recant_smt::lift_two64_mul`) on the
//! checker's own reading of `quant::saturating_rounding_doubling_high_mul`
//! (the kernels fixture's `kernels::quant` copy and `kernels::refused_wide`,
//! which inlines it): its eight 64-bit instructions read as their groups,
//! the `lift` and `lift-struct` certificates built with the group lemmas
//! (the product's with its plan), `lift-sim` on the two-word reading, and,
//! with Z3, proved; the
//! near misses, each refused or refuted by name: rustc's IR with one line
//! changed (the lifter's twins are in recant-lift's `tests/two64_mul.rs`),
//! and each new group with one instruction changed.

use crate::support::two64_ir;
use crate::support::{ir, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64::{self, Group, REFUSED};
use recant_smt::rmir_div::Chains;
use recant_smt::{lift_struct, lift_two64, lift_two64_mul, rmir_wide, sim_lift};

const PATHS: [&str; 2] = [
    "kernels::quant::saturating_rounding_doubling_high_mul",
    "kernels::refused_wide",
];

fn both(path: &str) -> (Func, Lifted) {
    let s = llvm_ir::defines(ir::ir_host())
        .into_iter()
        .find(|s| crate::support::demangled(s) == path)
        .unwrap_or_else(|| panic!("no {path}"));
    let f = llvm_ir::read(ir::ir_host(), &s).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift(ir::ir_host(), path).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The rules of the groups, one lemma each (the two `sext` groups share
/// one query).
const RULES: [&str; 7] = ["add", "icmp.sgt", "mul", "sdiv", "select", "sext", "trunc"];

/// The checker reads the program's eight 64-bit instructions as their
/// groups, and builds every lift certificate with the seven group lemmas;
/// the product's lemma carries the plan's four lemmas. `lift` and
/// `lift-sim` run the groups as their effect with all of the structural
/// check's lemmas (`recant_smt::rmir_wide`, #1237).
#[test]
fn the_checker_reads_the_product_and_builds_the_certificates() {
    for path in PATHS {
        let (f, l) = both(path);
        assert_eq!(f.groups.len(), 8, "{path}");
        let lemmas = lift_two64::lemmas(&f).expect("lemmas");
        let mut names: Vec<String> = lemmas.iter().map(|c| c.name.clone()).collect();
        names.sort();
        let want: Vec<String> = RULES
            .iter()
            .map(|r| format!("lift-rule two-word {r}"))
            .collect();
        assert_eq!(names, want, "{path}");
        let mul = lemmas
            .iter()
            .find(|c| c.name.ends_with(" mul"))
            .expect("mul");
        assert_eq!(mul.lemmas.len(), 4, "{path}: the plan");
        // 8 instances, in each of the two checks
        assert_eq!(
            mul.query.matches(":named plan_").count(),
            16,
            "{path}: the instances"
        );
        let c = l.checked().expect("checked");
        let lift = cert_lift::lift(&f, &c, &Io::of(&l), path).expect("lift");
        let sim = sim_lift::lift(&f, &l, path).expect("lift-sim");
        // the product's function runs its groups as their effect (#1237:
        // 4 walks, 6 outputs): both carry the check's lemmas, these among
        // them, each once
        let d = Chains::of(&f, &l).expect("the groups");
        let w = d.wide().expect("two-word groups");
        assert_eq!((w.len(), w.outputs()), (4, 6), "{path}: walks, outputs");
        for c in [&lift, &sim] {
            assert!(c.query.contains(rmir_wide::MARK), "{path}: {}", c.name);
            assert_eq!(c.lemmas.len(), 34, "{path}: {}", c.name);
            for r in &want {
                assert!(c.lemmas.iter().any(|m| &m.name == r), "{path}: {r}");
            }
        }
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        for r in &want {
            assert!(st.lemmas.iter().any(|c| &c.name == r), "{path}: {r}");
        }
    }
}

/// The near misses on the checker's reading, each refused by the two-word
/// reading by name (`srem` by the 64-bit reading itself); `read` keeps
/// the first readings' refusal.
#[test]
fn near_misses_of_the_product_are_refused_by_the_checker() {
    let s = llvm_ir::defines(ir::ir_host())
        .into_iter()
        .find(|s| crate::support::demangled(s) == PATHS[0])
        .expect("the symbol");
    let mut n = 0;
    for nm in two64_ir::mul_near_misses(ir::ir_host()) {
        let e = llvm_two64::read(&nm.ir, &s).expect_err(nm.what);
        assert!(
            e.contains(nm.checker)
                && (e.starts_with(REFUSED) || nm.what == "srem" || gated(nm.checker)),
            "{}: {:?} not in {e:?}",
            nm.what,
            nm.checker
        );
        let first = llvm_ir::read(&nm.ir, &s).expect_err(nm.what);
        assert!(!first.contains("two-word"), "{}: {first}", nm.what);
        n += 1;
    }
    assert_eq!(n, 9);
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

/// The group of `f` whose 64-bit value is `v`.
fn of<'f>(f: &'f Func, v: &str) -> &'f Group {
    f.groups
        .iter()
        .find(|g| g.wide.name.as_deref() == Some(v))
        .unwrap_or_else(|| panic!("no group {v}"))
}

/// Each new group with one instruction changed, a near miss of its rule.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let op = |o: &'static str| {
        move |k: &mut Kind| {
            if let Kind::Bin { op, .. } = k {
                *op = o.into();
            }
        }
    };
    vec![
        (
            "mul without a.lo * b.hi",
            edit(of(f, "ab"), "hi", &|k| {
                if let Kind::Bin { b, .. } = k {
                    *b = Arg::Int(0);
                }
            }),
        ),
        (
            "mul without the column's carry",
            edit(of(f, "ab"), "t18", &op("shl")),
        ),
        (
            "sdiv with a bias one bit short",
            edit(of(f, "_8"), "t2", &|k| {
                if let Kind::Bin { b, .. } = k {
                    *b = Arg::Int(2);
                }
            }),
        ),
        ("sext with add", edit(of(f, "_0.i1"), "hi", &op("add"))),
        (
            "select with the low words' mask in the high word",
            edit(of(f, "."), "hi", &|k| {
                if let Kind::Bin { a, .. } = k {
                    *a = Arg::Local("..t4".into());
                }
            }),
        ),
        (
            "icmp sgt with an unsigned high compare",
            edit(of(f, "_7"), "t1", &|k| {
                if let Kind::Icmp { pred, .. } = k {
                    *pred = "ugt".into();
                }
            }),
        ),
        (
            "trunc to 32 bits of the high word",
            edit(of(f, "2"), "", &|k| {
                if let Kind::Freeze(Arg::Local(n)) = k {
                    *n = n.replace(".lo", ".hi");
                }
            }),
        ),
    ]
}

/// With Z3: the plan's four lemmas, each group lemma, `lift-sim` (its
/// exact form first, `EXACT_FIRST`), every `lift-struct` lemma and the
/// whole-run `lift` (by its parts, `BY_PARTS`, #500) prove for both
/// copies, each within the attempt limit; each new group with one
/// instruction changed is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_doubling_high_mul_is_certified_and_its_near_misses_refuted() {
    let z3 = z3();
    let proved = |q: &recant_smt::cert::Certificate| {
        let v = prove(&z3, q).expect("z3");
        eprintln!("rlimit {} {}", q.name, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{}", q.name);
    };
    lift_two64_mul::lemmas().iter().for_each(proved);
    for path in PATHS {
        let (f, l) = both(path);
        lift_two64::lemmas(&f)
            .expect("lemmas")
            .iter()
            .for_each(proved);
        proved(&sim_lift::lift(&f, &l, path).expect("lift-sim"));
        let st = lift_struct::check(&f, &l).expect("lift-struct");
        st.lemmas.iter().for_each(proved);
        let c = l.checked().expect("checked");
        proved(&cert_lift::lift(&f, &c, &Io::of(&l), path).expect("lift"));
    }
    let (f, _) = both(PATHS[0]);
    for (what, g) in wrong_groups(&f) {
        let q = lift_two64::lemma(&g).expect("built");
        let v = prove(&z3, &q).expect("z3").outcome;
        assert!(matches!(v, Outcome::Refuted(_)), "{what}: {v:?}");
    }
}

/// Is `want` a refusal of the gate (#509), which comes before the
/// two-word reading: a line of no production, or a name outside the
/// alphabet?
fn gated(want: &str) -> bool {
    want.starts_with("a line of no allowed shape") || want.starts_with("a name outside")
}

/// Synthetic constant-multiplier `i64` modules covering every `#672` branch:
/// `Const * Const`, `0`, `1`, `2..=0xffff` (`mul_u16`), `> 0xffff` with
/// `khi == 0` and `khi != 0`, and swapped `Const * Var`.
fn const_mul_cases() -> Vec<(String, String)> {
    const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;
    let mk = |lhs: &str, rhs: &str| {
        format!(
            "{DL}\ndefine noundef i32 @m(i64 noundef %x, i1 noundef %hi) unnamed_addr {{\nstart:\n  %r = mul i64 {lhs}, {rhs}\n  %s1 = lshr i64 %r, 16\n  %s2 = lshr i64 %s1, 16\n  %rhi = trunc i64 %s2 to i32\n  %rlo = trunc i64 %r to i32\n  %out = select i1 %hi, i32 %rhi, i32 %rlo\n  ret i32 %out\n}}\n"
        )
    };
    let mut out = vec![(
        "const*const".into(),
        mk("1311768467463790320", "-81985529216486896"),
    )];
    for k in [
        0u64,
        1,
        2,
        5,
        0xffff,
        0x1_0000,
        0xdead_beef,
        0x1_0000_0000,
        0x1111_1111_1111_1111,
        0xdead_beef_cafe_babe,
        u64::MAX,
    ] {
        let lit = (k as i64).to_string();
        out.push((format!("var*{k:#x}"), mk("%x", &lit)));
        out.push((format!("{k:#x}*var"), mk(&lit, "%x")));
    }
    out
}

/// Tier 1: every constant-multiplier `two64` `mul` specialization builds
/// cleanly in both readers, passes `lift_struct::check`, and emits the
/// expected `lift_two64` lemma and proof plan.
#[test]
fn constant_multiplier_groups_and_plans_build() {
    for (tag, ir) in const_mul_cases() {
        let f = llvm_ir::read(&ir, "m").unwrap_or_else(|e| panic!("{tag}: read: {e}"));
        let l = recant_lift::lift(&ir, "m").unwrap_or_else(|e| panic!("{tag}: lift: {e}"));
        let st = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{tag}: struct: {e}"));
        assert!(
            st.lemmas.iter().any(|c| c.name == "lift-rule two-word mul"),
            "{tag}: missing two-word mul lemma"
        );
    }
}

/// Tier 3 (with Z3): every constant-multiplier `two64` `mul` specialization
/// (`Const * Const`, `0`, `1`, `2..=0xffff`, `> 0xffff` with `khi == 0` and
/// `khi != 0`, both operand orders) proves end-to-end (`lift-struct` + two64
/// group lemma + plan), and corrupted `mul_u16` and `mul_const_wide` groups
/// are refuted by Z3.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn constant_multiplier_groups_prove_and_near_misses_are_refuted() {
    let z3 = z3();
    for (tag, ir) in const_mul_cases() {
        let f = llvm_ir::read(&ir, "m").unwrap_or_else(|e| panic!("{tag}: read: {e}"));
        let l = recant_lift::lift(&ir, "m").unwrap_or_else(|e| panic!("{tag}: lift: {e}"));
        let st = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{tag}: struct: {e}"));
        for c in &st.lemmas {
            let v = prove(&z3, c).expect("z3");
            assert_eq!(v.outcome, Outcome::Proved, "{tag}: {}", c.name);
        }
    }

    // Corrupted constant-multiplier groups must be refuted by Z3:
    // 1. `mul_u16` (`k = 0xffff`): drop the carry into `hi` (`t9 -> 0`).
    let u16_ir = const_mul_cases()
        .into_iter()
        .find(|(t, _)| t == "var*0xffff")
        .expect("var*0xffff")
        .1;
    let f_u16 = llvm_ir::read(&u16_ir, "m").expect("read u16");
    let bad_u16 = edit(of(&f_u16, "r"), "hi", &|k| {
        if let Kind::Bin { a, .. } = k {
            *a = Arg::Int(0);
        }
    });
    let v = prove(&z3, &lift_two64::lemma(&bad_u16).expect("lemma"))
        .expect("z3")
        .outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "bad mul_u16: {v:?}");
    // the high word's product of the low word (`t10 = vl * k`, #1006)
    let low_u16 = edit(of(&f_u16, "r"), "t10", &|k| {
        if let Kind::Bin {
            a: Arg::Local(n), ..
        } = k
        {
            *n = n.replace(".hi", ".lo");
        }
    });
    let v = prove(&z3, &lift_two64::lemma(&low_u16).expect("lemma"))
        .expect("z3")
        .outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "mul_u16 t10 of vl: {v:?}");

    // 2. `mul_const_wide` (`khi == 0`, `k = 0xdead_beef`): corrupt `t18` carry.
    let lo_ir = const_mul_cases()
        .into_iter()
        .find(|(t, _)| t == "var*0xdeadbeef")
        .expect("var*0xdeadbeef")
        .1;
    let f_lo = llvm_ir::read(&lo_ir, "m").expect("read khi==0");
    let bad_lo = edit(of(&f_lo, "r"), "t18", &|k| {
        if let Kind::Bin { op, .. } = k {
            *op = "shl".into();
        }
    });
    let v = prove(&z3, &lift_two64::lemma(&bad_lo).expect("lemma"))
        .expect("z3")
        .outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "bad khi==0: {v:?}");

    // 3. `mul_const_wide` (`khi != 0`, swapped `0xdead_beef_cafe_babe * var`):
    //    drop `vl * khi` (`t23`) in `hi`.
    let hi_ir = const_mul_cases()
        .into_iter()
        .find(|(t, _)| t == "0xdeadbeefcafebabe*var")
        .expect("swapped wide")
        .1;
    let f_hi = llvm_ir::read(&hi_ir, "m").expect("read khi!=0");
    let bad_hi = edit(of(&f_hi, "r"), "hi", &|k| {
        if let Kind::Bin { b, .. } = k {
            *b = Arg::Int(0);
        }
    });
    let v = prove(&z3, &lift_two64::lemma(&bad_hi).expect("lemma"))
        .expect("z3")
        .outcome;
    assert!(matches!(v, Outcome::Refuted(_)), "bad khi!=0: {v:?}");
}
