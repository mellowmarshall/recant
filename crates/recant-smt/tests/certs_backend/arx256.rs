//! #1056: ARX-256, a **research-only** in-place reversible ARX block
//! permutation (recant-engine's `src/arx256.rs`, shared by `#[path]`; NOT
//! independently analysed, never for production security), compiled by
//! `recant-backend` (16 words in registers, no temporary, no memory).
//!
//! Tier 1: the certificates and the characteristic models are built, each
//! the same text twice; the hand-written inverse and its two broken forms
//! run as the reference says.
//!
//! Tier 3 (Z3): `backend`, `backend-back`, their simulation forms and
//! `lower` prove; piece by piece (each round, and the last key layer),
//! the inverse run of the R-MIR undoes the forward run (`invert`) and
//! the hand-written inverse undoes it both ways (`compose`), so
//! `decrypt(encrypt(x, k), k) = x` and `encrypt(decrypt(y, k), k) = y`;
//! an inverse that leaves out a key XOR, and one that rotates by 15 for
//! 7, are refuted (their counterexamples checked on the whole cipher). Differential bounds, single key, exact
//! (Lipmaa–Moriai at every addition): every characteristic of 1, 2 and 3
//! rounds with a nonzero input difference has at least 2, 6 and 8 active
//! additions, and one with exactly that many exists (each of its
//! additions' differentials realized by a pair, each linear step replayed
//! natively); 2 rounds have weight at least 2, and a weight-2
//! characteristic is followed by real pairs `(x, x ⊕ Δ)` of the 2-round
//! cipher. Two weakened permutations: all rotations of one quarter round
//! 0 does NOT lower the active-addition bounds (they count words, not
//! bits) but drops the 2-round weight bound to 0, a characteristic every
//! pair follows; no diagonal round drops the 2-round active bound to 5.

#[path = "../../../recant-engine/src/arx256.rs"]
mod arx;
#[path = "../../../recant-engine/src/cipher.rs"]
mod cipher;

use crate::support::{LIMIT, z3};
use arx::{Broken, Mutant, ROUNDS, WORDS};
use recant_backend::Compiled;
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_smt::cert::{self, Certificate, Claim, Outcome, Verdict};
use recant_smt::differential::{Model, Trail};
use recant_smt::differential_pair::{follows, pair};
use recant_smt::lower_cert::lower;
use recant_smt::rmir::Target;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{backend_cert, backend_struct, solver};

/// The key words: no difference (single key).
const KEY: [&str; WORDS] = ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7"];
/// The proved active-addition bounds by rounds 1, 2, 3.
const ACTIVE: [u32; 3] = [2, 6, 8];
/// The proved 2-round weight bound.
const WEIGHT_2: u32 = 2;

/// `text` parsed and lowered.
fn module(text: &str) -> Module {
    let p = recant_syntax::parse(text).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"))
}

/// `m` checked.
fn checked(m: &Module) -> Checked<'_> {
    wf::check(m).unwrap_or_else(|e| panic!("{e:?}"))
}

/// ARX-256 as stated: its module and its program.
fn compiled() -> (Module, Compiled) {
    let m = module(&arx::source(ROUNDS, Mutant::None));
    let c = checked(&m);
    recant_mir::park::check(&c).expect("no SParked possible");
    let b = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// The characteristic model of `rounds` rounds of `mutant`.
fn model(rounds: usize, mutant: Mutant) -> Model {
    let m = module(&arx::source(rounds, mutant));
    Model::of(&checked(&m), &KEY).unwrap_or_else(|e| panic!("{e}"))
}

/// The whole cipher's certificates: `backend`, `backend-back`,
/// `backend-sim`, `backend-back-sim`, and `lower` (its R-MIR against its
/// core.bend terms, both ways).
fn certificates(c: &Checked, p: &Compiled) -> Vec<Certificate> {
    let name = "arx256::main";
    let e = |e: backend_cert::BackendError| panic!("{name}: {e}");
    let prog = recant_syntax::parse(&arx::source(ROUNDS, Mutant::None)).expect("parses");
    let terms = recant_ast::lower::lower(&prog).expect("core terms");
    vec![
        backend_cert::backend(c, p, name).unwrap_or_else(e),
        backend_cert::backend_back(p, name).unwrap_or_else(e),
        sim_backend::backend(c, p, name).unwrap_or_else(e),
        sim_backend::backend_back(c, p, name).unwrap_or_else(e),
        lower(&terms, c, Target::Main, name).unwrap_or_else(|e| panic!("{e:?}")),
    ]
}

/// Piece `i` of the cipher (round `i`, or the last key layer) and its
/// hand-written inverse with `broken`, as modules.
fn piece(i: usize, broken: Broken) -> (Module, Module) {
    let ps = arx::pieces(ROUNDS, Mutant::None);
    let fwd = arx::program(&format!("piece {i}"), &arx::statements(&ps[i]));
    let inv = arx::program(
        &format!("piece {i} inverse"),
        &arx::inverse_statements(&ps[i], broken),
    );
    (module(&fwd), module(&inv))
}

/// The inverse certificates of piece `i`: the R-MIR inverse run undoes it
/// (`invert`), and so does its hand-written inverse with `broken`
/// (`compose`, both ways).
fn inverse_certificates(i: usize, broken: Broken) -> [Certificate; 2] {
    let (f, g) = piece(i, broken);
    let (cf, cg) = (checked(&f), checked(&g));
    let name = format!("arx256 piece {i}");
    [
        cert::invert(&cf, Target::Main, &name).expect("encoded"),
        cert::compose(&cf, &cg, &format!("{name} and its inverse ({broken:?})")).expect("encoded"),
    ]
}

/// The piece whose hand-written inverse `broken` changes: the last key
/// layer for the key XOR, the last round for the rotation.
fn broken_piece(broken: Broken) -> usize {
    match broken {
        Broken::Rot15 => ROUNDS - 1,
        _ => ROUNDS,
    }
}

/// `broken`'s whole inverse is the pieces' inverses, last piece first,
/// with only [`broken_piece`]'s broken.
fn inverse_is_its_pieces(broken: Broken) {
    let ps = arx::pieces(ROUNDS, Mutant::None);
    let whole = arx::inverse_statements(&arx::steps(ROUNDS, Mutant::None), broken);
    let mut parts = Vec::new();
    for (i, p) in ps.iter().enumerate().rev() {
        let b = if i == broken_piece(broken) {
            broken
        } else {
            Broken::None
        };
        parts.extend(arx::inverse_statements(p, b));
    }
    assert_eq!(whole, parts, "{broken:?}");
}

/// The provenance, and the certificates and models built, each the same
/// text twice; the program runs the reference both ways, the hand-written
/// inverse undoes it, and the broken inverses do not.
#[test]
fn arx256_certificates_and_characteristic_models_are_built() {
    assert_eq!(arx::STATUS, cipher::CipherStatus::ResearchOnly);
    assert_eq!(
        (arx::STATUS.label(), cipher::CHACHA20.label()),
        ("research-only", "vetted")
    );
    assert_eq!(arx::STATUS.warning(), Some(cipher::RESEARCH_ONLY_WARNING));
    let (m, p) = compiled();
    let c = checked(&m);
    assert!(!p.uses_memory() && recant_backend::scratch::plain(&p.program));
    backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{e}"));
    let key: [u8; 32] = core::array::from_fn(|i| (7 * i) as u8);
    let k: [u32; WORDS] = arx::words(&key);
    let x = arx::ctr_block(1, &[0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0]);
    let s = arx::store(&x, &k);
    let end = match p.run(p.load(&s, EmuDir::Forward), LIMIT) {
        Emu::Done(end) => end,
        o => panic!("{o:?}"),
    };
    assert_eq!(arx::block(&end), arx::encrypt_block(x, &k));
    assert_eq!(
        p.run(p.load(&end, EmuDir::Backward), LIMIT),
        Emu::Done(s.clone())
    );
    for broken in [Broken::None, Broken::NoKeyXor, Broken::Rot15] {
        let inv = module(&arx::decrypt_source(broken));
        let back = run(&checked(&inv), Dir::Forward, 1, 1, &end).expect("runs");
        assert_eq!(back == s, broken == Broken::None, "{broken:?}");
    }
    assert_eq!(arx::decrypt_block(arx::block(&end), &k), x);
    let ct = arx::encrypt(&key, 1, &[0; 12], b"research-only");
    assert_eq!(arx::encrypt(&key, 1, &[0; 12], &ct), b"research-only");
    let ps = arx::pieces(ROUNDS, Mutant::None);
    assert_eq!(ps.len(), ROUNDS + 1);
    assert_eq!(
        arx::statements(&arx::steps(ROUNDS, Mutant::None)),
        arx::statements(&ps.concat())
    );
    for broken in [Broken::None, Broken::NoKeyXor, Broken::Rot15] {
        inverse_is_its_pieces(broken);
    }
    let mut a = certificates(&c, &p);
    let mut b = certificates(&c, &p);
    for i in [0, 1, ROUNDS] {
        a.extend(inverse_certificates(i, Broken::None));
        b.extend(inverse_certificates(i, Broken::None));
    }
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{:?}", x.claim);
        println!("{:?} {}: {} query bytes", x.claim, x.name, x.query.len());
    }
    for r in 1..=3 {
        let m = model(r, Mutant::None);
        assert_eq!(m.additions(), 8 * r);
        assert_eq!(
            m.active("arx256", 2).query,
            model(r, Mutant::None).active("arx256", 2).query
        );
        assert_eq!(m.weight("arx256", 1).claim, Claim::Differential);
    }
    let steps = arx::steps(1, Mutant::ColumnsOnly);
    assert_eq!(arx::run_back(&steps, arx::run(&steps, x, &k), &k), x);
}

/// Decide `cert` from the cache or Z3, printing its verdict.
fn decide(z3: &recant_smt::solver::Z3, cert: &Certificate, rlimit: u64) -> Verdict {
    let cache = recant_smt::cert_cache::Cache::standard();
    let v =
        cert::prove_in(z3, &cache, cert, rlimit).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
    println!(
        "{:?} {}: {}, {:.2} s, rlimit {}",
        cert.claim,
        cert.name,
        match &v.outcome {
            Outcome::Proved => "proved".to_string(),
            Outcome::Refuted(_) => "refuted".to_string(),
            o => format!("{o:?}"),
        },
        v.secs,
        v.rlimit
    );
    v
}

/// The characteristic a refuted bound's counterexample gives, replayed.
fn witness(m: &Model, v: &Verdict) -> Trail {
    let Outcome::Refuted(cex) = &v.outcome else {
        panic!("not refuted: {:?}", v.outcome);
    };
    m.replay(cex).unwrap_or_else(|e| panic!("{e}"))
}

/// Each active addition's differential is realized by a pair of words.
fn realized(t: &Trail) {
    for &(a, b, g) in t.adds.iter().filter(|(a, b, _)| *a != 0 || *b != 0) {
        let (x, y) = pair(a, b, g).expect("a valid differential has a pair");
        assert!(follows(x, y, a, b, g));
    }
}

/// Of `n` pairs `(x, x ⊕ Δ)` of `rounds` rounds of `mutant` under random
/// keys, how many end with the trail's output difference.
fn pairs_following(t: &Trail, rounds: usize, mutant: Mutant, n: u32) -> u32 {
    let steps = arx::steps(rounds, mutant);
    let dx: [u32; WORDS] = t.input[WORDS..].try_into().expect("block differences");
    let dy: [u32; WORDS] = t.output[WORDS..].try_into().expect("block differences");
    assert_eq!(&t.input[..WORDS], &[0; WORDS], "single key");
    let mut s = 0x1234_5678u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let mut hits = 0;
    for _ in 0..n {
        let k: [u32; WORDS] = core::array::from_fn(|_| next());
        let x: [u32; WORDS] = core::array::from_fn(|_| next());
        let x2: [u32; WORDS] = core::array::from_fn(|i| x[i] ^ dx[i]);
        let (y, y2) = (arx::run(&steps, x, &k), arx::run(&steps, x2, &k));
        hits += u32::from((0..WORDS).all(|i| y[i] ^ y2[i] == dy[i]));
    }
    hits
}

/// Z3 proves the four backend certificates (the simulation forms with no
/// fallback) and `lower`; and for each of the 13 pieces (12 rounds and
/// the last key layer) that its R-MIR inverse run and its hand-written
/// inverse each undo it, both ways: the cipher is the pieces in order and
/// its inverse their inverses last first (Tier 1), so `decrypt(encrypt(x,
/// k), k) = x` and `encrypt(decrypt(y, k), k) = y` for every block and
/// key. (Z3 does not decide the whole 392-statement round trip in one
/// query within the attempt's limit.) An inverse with its first key XOR
/// left out, and one whose first rotation is by 15 for 7, are refuted at
/// their piece, and from each counterexample the whole broken inverse
/// fails on a block the true one gives back.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn arx256_is_certified_and_its_inverse_is_proved() {
    let (m, p) = compiled();
    let c = checked(&m);
    let z3 = z3();
    let mut certs = certificates(&c, &p);
    for i in 0..=ROUNDS {
        certs.extend(inverse_certificates(i, Broken::None));
    }
    let verdicts = recant_smt::cert_par::each(&certs, |x| decide(&z3, x, solver::ATTEMPT_RLIMIT));
    for (x, v) in certs.iter().zip(&verdicts) {
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{:?} {}",
            x.claim,
            x.name
        );
    }
    let most = verdicts.iter().map(|v| v.rlimit).max().unwrap_or(0);
    println!("{} certificates proved, most rlimit {most}", certs.len());
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&c, &p, back).expect("fallbacks"),
            Fallbacks::default()
        );
    }
    let good = module(&arx::decrypt_source(Broken::None));
    let good = checked(&good);
    let ps = arx::pieces(ROUNDS, Mutant::None);
    for broken in [Broken::NoKeyXor, Broken::Rot15] {
        let at = broken_piece(broken);
        let [_, wrong] = inverse_certificates(at, broken);
        let v = decide(&z3, &wrong, solver::ATTEMPT_RLIMIT);
        let Outcome::Refuted(cex) = v.outcome else {
            panic!("{broken:?} is not refuted: {:?}", v.outcome);
        };
        let z: Vec<u32> = (0..2 * WORDS)
            .map(|i| crate::proof_helpers::word(&cex, i))
            .collect();
        let k: [u32; WORDS] = z[..WORDS].try_into().expect("key");
        let x = arx::run_back(&ps[..at].concat(), arx::block(&z), &k);
        let start = arx::store(&x, &k);
        let bad = module(&arx::decrypt_source(broken));
        let bad = checked(&bad);
        let y = run(&c, Dir::Forward, 1, 1, &start).expect("runs");
        assert_eq!(arx::block(&y), arx::encrypt_block(x, &k));
        assert_eq!(run(&good, Dir::Forward, 1, 1, &y), Ok(start.clone()));
        let fails = run(&bad, Dir::Forward, 1, 1, &y) != Ok(start.clone())
            || run(
                &c,
                Dir::Forward,
                1,
                1,
                &run(&bad, Dir::Forward, 1, 1, &start).expect("runs"),
            ) != Ok(start.clone());
        assert!(fails, "{broken:?}: the whole broken inverse fails there");
    }
}

/// Z3 proves the active-addition bounds of 1, 2 and 3 rounds and the
/// 2-round weight bound, and refutes each one higher with a
/// characteristic at the bound, checked natively (module docs); the two
/// weakened permutations are refuted where the module docs say.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn arx256_differential_bounds_are_proved_and_weakened_rotations_drop_them() {
    let z3 = z3();
    let r = solver::ATTEMPT_RLIMIT;
    let proved = |v: &Verdict| matches!(v.outcome, Outcome::Proved);
    for (i, &b) in ACTIVE.iter().enumerate() {
        let rounds = i + 1;
        let m = model(rounds, Mutant::None);
        assert!(proved(&decide(
            &z3,
            &m.active(&format!("arx256 {rounds} rounds"), b),
            r
        )));
        let t = witness(
            &m,
            &decide(&z3, &m.active(&format!("arx256 {rounds} rounds"), b + 1), r),
        );
        assert_eq!(t.active() as u32, b, "a characteristic at the bound");
        realized(&t);
        println!(
            "{rounds} rounds: {b} active additions; a witness of weight {}: {t:?}",
            t.weight()
        );
        let lane = model(rounds, Mutant::LaneRotZero);
        let v = decide(
            &z3,
            &lane.active(&format!("lane-rot-0 {rounds} rounds"), b),
            r,
        );
        assert!(
            proved(&v),
            "one quarter round's rotations do not change the word count"
        );
    }
    let m = model(2, Mutant::None);
    assert!(proved(&decide(
        &z3,
        &m.weight("arx256 2 rounds", WEIGHT_2),
        r
    )));
    let t = witness(
        &m,
        &decide(&z3, &m.weight("arx256 2 rounds", WEIGHT_2 + 1), r),
    );
    assert_eq!(t.weight(), WEIGHT_2);
    realized(&t);
    let hits = pairs_following(&t, 2, Mutant::None, 4096);
    println!("2 rounds, weight {WEIGHT_2}: {hits} of 4096 pairs follow {t:?}");
    assert!(hits > 0);
    let lane = model(2, Mutant::LaneRotZero);
    let t = witness(
        &lane,
        &decide(&z3, &lane.weight("lane-rot-0 2 rounds", 1), r),
    );
    assert_eq!(t.weight(), 0, "a characteristic of probability 1");
    assert_eq!(
        pairs_following(&t, 2, Mutant::LaneRotZero, 4096),
        4096,
        "every pair follows it"
    );
    assert!(pairs_following(&t, 2, Mutant::None, 4096) < 4096);
    let cols = model(2, Mutant::ColumnsOnly);
    let t = witness(
        &cols,
        &decide(&z3, &cols.active("columns-only 2 rounds", ACTIVE[1]), r),
    );
    assert!(
        (t.active() as u32) < ACTIVE[1],
        "no diagonal round: {}",
        t.active()
    );
    realized(&t);
}

/// The 4-round bound, 12 active additions: proved, about 30 s of Z3 on
/// the reference host (offline: too slow for the solver suite).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: ARX-256 4-round active-addition bound (about 30 s of Z3)"]
fn opt_in_arx256_four_round_active_bound() {
    let z3 = z3();
    let m = model(4, Mutant::None);
    let v = decide(&z3, &m.active("arx256 4 rounds", 12), solver::LONG_RLIMIT);
    assert!(matches!(v.outcome, Outcome::Proved));
    let t = witness(
        &m,
        &decide(&z3, &m.active("arx256 4 rounds", 13), solver::LONG_RLIMIT),
    );
    assert_eq!(t.active(), 12);
    realized(&t);
}
