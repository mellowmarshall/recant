//! Whole `aes128::encrypt_block` (#1025 S3) in the checker, on its real
//! RV32IM IR in the whole `recant-workloads` library: both readers inline
//! `expand_key` and `round` (its `i1` flag `false`, then computed) and
//! walk the fixed arrays (`recant_lift::fixed`, `recant_smt::llvm_fixed`,
//! written apart) to the same text byte for byte, on the real function
//! and on its IR mutants; both read the one callee `sbox`. In Tier 2 the
//! near misses of the four forms S3 reads are refused by both readers by
//! name, `lift-struct` and `lift-mem` are built the same twice, and the
//! lifted program mutated at a call site or in the procedure is refused
//! by `lift-struct` by name. On live Z3, from a cold cache a guard removes
//! when the test ends, `sbox`'s and `encrypt_block`'s `lift-struct` and
//! `encrypt_block`'s `lift-mem` prove. The whole-run `lift` (each S-box
//! site run as its effect, 1.28 MB, 38 lemmas) is undecided at the attempt
//! limit (Z3 5.3.3: rlimit 100,102,046); at the long limit it proves at
//! rlimit 1,929,195,940 (357 s), too near that limit to declare it long:
//! the test prints its outcome and fails on a refutation alone.

#[path = "../../../recant-lift/tests/support/aes_encrypt_ir.rs"]
pub(crate) mod aes_encrypt_ir;

use crate::aes_round_expand::{Cold, site_mutants_are_refused, walked};
use crate::aes_round_expand_ir::sym;
use crate::key_gen_ir;
use crate::support::z3;
use aes_encrypt_ir as enc;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

const NAME: &str = "aes128::encrypt_block";

/// The checker's reading and the lifted program of `encrypt_block` in `ir`.
fn both(ir: &str) -> (Func, Lifted) {
    let s = enc::encrypt(ir);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

#[test]
fn encrypt_walks_write_one_text_and_read_one_callee() {
    let ir = ir();
    let text = walked(ir, &enc::encrypt(ir));
    let body = &text[1..];
    let sbox = format!("call noundef i8 @{}(", sym(ir, "sbox"));
    assert_eq!(body.len(), 3176, "lines written");
    assert_eq!(body.iter().filter(|l| l.contains(&sbox)).count(), 200);
    assert_eq!(
        body.iter().filter(|l| l.ends_with(':')).count(),
        1,
        "one block"
    );
    // no niche, no `undef`, no local array, no intrinsic left
    let words = || body.iter().flat_map(|l| l.split([' ', ',', '(', ')']));
    for word in ["null", "undef", "alloca", "%keys", "%s"] {
        assert!(!words().any(|w| w == word), "{word}");
    }
    assert!(!words().any(|w| w.starts_with("@llvm.")));
    // the plaintext's 16 bytes read once each by the copy into the state:
    // byte 0 by `load i8, ptr %plaintext`, bytes 1 to 15 through a
    // `getelementptr` each
    let plain = body.iter().filter(|l| l.contains("%plaintext")).count();
    assert_eq!(plain, 16);
    let (f, l) = both(ir);
    let read: Vec<&String> = f.callees.iter().map(|c| &c.name).collect();
    let lifted: Vec<&String> = l.callees.iter().map(|c| &c.symbol).collect();
    assert_eq!(
        (read, lifted),
        (vec![&sym(ir, "sbox")], vec![&sym(ir, "sbox")])
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_encrypt_near_misses_and_mutants_in_both_readers() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    for m in enc::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
    for (what, m) in enc::mutants(ir) {
        let text = walked(&m, &enc::encrypt(&m));
        assert!(text.len() > 3000, "{what}");
    }
}

/// `sbox`'s and `encrypt_block`'s `lift-struct` and `encrypt_block`'s
/// `lift-mem`, each built twice to the same text.
fn certificates(ir: &str, (f, l): (&Func, &Lifted)) -> Vec<(&'static str, Certificate)> {
    let same = |a: &Certificate, b: &Certificate| {
        assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
        for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
            assert_eq!((&x.name, &x.query), (&y.name, &y.query));
        }
    };
    let s = sym(ir, "sbox");
    let sf = llvm_ir::read(ir, &s).expect("checker: sbox");
    let sl = recant_lift::lift(ir, &s).expect("lifter: sbox");
    let mut out = Vec::new();
    for (name, f, l) in [("aes128::sbox", &sf, &sl), (NAME, f, l)] {
        let c = lift_struct::certificate(f, l, name).unwrap_or_else(|e| panic!("{e}"));
        same(&c, &lift_struct::certificate(f, l, name).expect("again"));
        out.push(("lift-struct", c));
    }
    let m = lift_mem::wrapper(f, l, NAME).unwrap_or_else(|e| panic!("{e:?}"));
    same(&m, &lift_mem::wrapper(f, l, NAME).expect("again"));
    out.push(("lift-mem", m));
    out
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_encrypt_certificates_and_lifted_mutants() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    let (f, l) = both(ir);
    let certs = certificates(ir, (&f, &l));
    assert_eq!(certs.len(), 3, "two lift-struct, one lift-mem");
    for (kind, c) in &certs {
        println!(
            "{} {kind}: {} bytes, {} lemmas",
            c.name,
            c.query.len(),
            c.lemmas.len()
        );
    }
    site_mutants_are_refused(&f, &l, "encrypt_block");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn aes_encrypt_certificates_prove_with_z3() {
    let ir = ir();
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("aes-encrypt-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let (f, l) = both(ir);
    let certs = certificates(ir, (&f, &l));
    let start = std::time::Instant::now();
    let verdicts = recant_smt::cert_par::each(&certs, |(kind, c)| {
        let v = cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs");
        println!(
            "{} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (format!("{} {kind}", c.name), v.outcome)
    });
    println!(
        "{NAME}: {} certificates in {:.1} s",
        certs.len(),
        start.elapsed().as_secs_f64()
    );
    for (name, outcome) in verdicts {
        assert!(matches!(outcome, Outcome::Proved), "{name}: {outcome:?}");
    }
    // the whole-run `lift`, each S-box site run as its effect
    let c = l.checked().expect("checked");
    let w = cert_lift::lift(&f, &c, &Io::of(&l), NAME).unwrap_or_else(|e| panic!("{e:?}"));
    let v = cert::prove_in(&z3(), &cache, &w, solver::ATTEMPT_RLIMIT).expect("the solver runs");
    let shown: String = format!("{:?}", v.outcome).chars().take(120).collect();
    println!(
        "{NAME} lift ({} bytes, {} lemmas): {shown} in {:.3} s, rlimit {}",
        w.query.len(),
        w.lemmas.len(),
        v.secs,
        v.rlimit
    );
    assert!(
        !matches!(v.outcome, Outcome::Refuted(_)),
        "{NAME} lift refuted: {:?}",
        v.outcome
    );
}
