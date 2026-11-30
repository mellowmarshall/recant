//! `aes128::inv_sbox` (#987) on its real program, the RV32IM IR of the
//! whole `recant-workloads` library, where the inverse S-box is the
//! inverse affine map then `ginv` (FIPS-197 §5.3.2): both readers take
//! it and inline it apart to the same text. Its loops are unrolled (the
//! lifter states each of `ginv`'s and `gmul`'s), so as for every lifted
//! function with a loop (#180, `target32`) `lift-struct` with its rule and
//! bound lemmas is the solver suite's certificate: deterministic, and on
//! live Z3 proved. `lift-mem` is refused by name (no arrays) and so is the
//! whole-run `lift` (the reading keeps its loops). The lifted programs of
//! the IR with affine constant `4` and with rotation `2` in place of `3`
//! are refused against the real IR's reading by `lift-struct`, by name.

use crate::key_gen::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, solver};

const NAME: &str = "aes128::inv_sbox";

/// The affine constant and the rotation by 3 of the inverse map, as the
/// IR writes them, each with its mutant and the value `lift-struct`'s
/// refusal names.
const MUTANTS: [(&str, &str, &str, &str); 2] = [
    (
        "affine constant 4",
        "= xor i8 %_3, 5",
        "= xor i8 %_3, 4",
        "`%_2`: not its rule xor's instance",
    ),
    (
        "rotation 2",
        "@llvm.fshl.i8(i8 %a, i8 %a, i8 3)",
        "@llvm.fshl.i8(i8 %a, i8 %a, i8 2)",
        "`%_4`: not its rule xor's instance",
    ),
];

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn sym(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "aes128", "inv_sbox")
}

/// The checker's reading and the lifted program of `inv_sbox` in `ir`.
fn both(ir: &str) -> (Func, Lifted) {
    let sym = sym(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// The whole-run `lift` of `l` against `f`: refused, since the reading
/// keeps `ginv`'s and `gmul`'s loops.
fn whole_run_is_refused(f: &Func, l: &Lifted) {
    let c = l.checked().expect("checked");
    let e = cert_lift::lift(f, &c, &Io::of(l), NAME).expect_err("a loop");
    let e = format!("{e:?}");
    assert!(
        e.contains("a cycle (a loop) that no cut point breaks"),
        "{e}"
    );
}

#[test]
fn inv_sbox_inlines_alike_and_reads_in_both_readers() {
    let ir = ir();
    let sym = sym(ir);
    let body = key_gen_ir::body(ir, &sym);
    for (what, needle, ..) in MUTANTS {
        assert_eq!(body.matches(needle).count(), 1, "{what}");
    }
    let lifter = recant_lift::inlined(ir, &sym).map_err(|(n, e)| format!("line {n}: {e}"));
    let checker = recant_smt::llvm_inline::inlined(ir, &sym);
    assert_eq!(lifter, checker);
    let text = checker.expect("inlines");
    assert!(!text.iter().any(|l| l.contains("call noundef i8 @_R")));
    let (f, l) = both(ir);
    assert_eq!(f.rets, vec![8], "one result byte");
    assert_eq!((l.inputs.as_slice(), l.outputs.len()), (&[8][..], 1));
    assert!(!l.unrolled.is_empty(), "the lifter unrolls its loops");
    let e = lift_mem::wrapper(&f, &l, NAME).expect_err("no arrays");
    assert!(
        format!("{e:?}").contains("do not both touch arrays"),
        "{e:?}"
    );
    whole_run_is_refused(&f, &l);
    let a = lift_struct::certificate(&f, &l, NAME).expect("lift-struct");
    let b = lift_struct::certificate(&f, &l, NAME).expect("lift-struct");
    assert!(!a.lemmas.is_empty(), "rule and bound lemmas");
    for (x, y) in std::iter::once((&a, &b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!(
            (&x.name, &x.query),
            (&y.name, &y.query),
            "{:?} is deterministic",
            x.claim
        );
    }
}

#[test]
fn inv_sbox_mutants_are_refused_by_lift_struct() {
    let ir = ir();
    let (f, _) = both(ir);
    for (what, needle, to, names) in MUTANTS {
        let mutant = key_gen_ir::edit(ir, &sym(ir), needle, |l| l.replacen(needle, to, 1));
        let (_, m) = both(&mutant);
        let e = lift_struct::certificate(&f, &m, what).expect_err("lift-struct refuses");
        assert!(e.contains(names), "{what}: {e}");
        whole_run_is_refused(&f, &m);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn inv_sbox_certificates_prove_with_z3() {
    let (f, l) = both(ir());
    let c = lift_struct::certificate(&f, &l, NAME).expect("lift-struct");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("inv-sbox-cache-{}", std::process::id()));
    let cache = Cache::at(&dir, &solver::pin());
    let v = cert::prove_in(&z3(), &cache, &c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
    println!(
        "{NAME} lift-struct {} ({} lemmas): {:?} in {:.3} s, rlimit {}",
        c.name,
        c.lemmas.len(),
        v.outcome,
        v.secs,
        v.rlimit
    );
    assert!(matches!(v.outcome, Outcome::Proved), "{:?}", v.outcome);
}
