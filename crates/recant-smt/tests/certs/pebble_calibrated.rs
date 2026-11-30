//! `Claim::Pebble` certificates (`recant_smt::pebble::forward_equiv`) for
//! Pass 2 priced by the CALIBRATED `stage2-10MHz` set (#1000, closing #26)
//! on the stdlib v0 kernels, the call-pair examples and the lifted CRC
//! kernels (`pebble_fixtures`, shared with recant-opt's tests).
//!
//! At every η of the set and both ends of its range, Pass 2 picks the same
//! module per kernel. Each kernel's certificate is built once from it:
//! QF_BV (QF_ABV with data memory) for a kernel the encoding takes, or the
//! encoding's refusal (a loop) for one it does not. Tier 3 (`#[ignore]`)
//! proves each certificate in Z3.

use super::pebble::pebble_fixtures::{STEP_ZERO, TWO_ZERO, call_pairs, stdlib, step, two};
use crate::support::z3;
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_opt::pebble::calibrated;
use recant_opt::pebble::pebble;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::pebble::forward_equiv;
use recant_smt::rmir::EncodeError;
use recant_syntax::runs::Run;

/// Each kernel's name, burns at every calibrated point, and whether the
/// encoding takes it (a loop refused otherwise).
const WANT: [(&str, usize, bool); 16] = [
    ("crc32_byte", 0, false),
    ("pid_struct", 0, false),
    ("siphash_round", 0, false),
    ("fft_bfly_q15", 0, true),
    ("iir_biquad_q14", 0, false),
    ("chacha20_block", 0, false),
    ("q16_sat", 0, true),
    ("bitonic8", 0, true),
    ("ekf_1d_q16", 0, false),
    ("fir", 0, false),
    ("fir_array", 0, false),
    ("dot_product", 1, true),
    ("nested_locals", 1, true),
    ("arx_hash", 2, false),
    ("lifted_crc_step", 0, true),
    ("lifted_crc_two", 0, true),
];

/// Every kernel, its module, its contract and its stated runs (none for
/// the lifted kernels, whose runs recant-opt's tests take from
/// `recant_workloads::crc32`).
fn corpus() -> Vec<(&'static str, Module, Vec<u32>, Vec<Run>)> {
    let parse = |s: String| recant_mir::parse::parse(&s).expect("parses");
    let ks = stdlib().into_iter().chain(call_pairs());
    let mut out: Vec<_> = ks.map(|k| (k.name, k.module, k.zero, k.runs)).collect();
    let (s, t) = (parse(step(POLY)), parse(two(POLY, POLY)));
    out.push(("lifted_crc_step", s, STEP_ZERO.to_vec(), Vec::new()));
    out.push(("lifted_crc_two", t, TWO_ZERO.to_vec(), Vec::new()));
    out
}

/// Pass 2 on each kernel at every calibrated point: the one module it
/// picks (the same at every point), and its certificate or the refusal.
fn certs() -> Vec<(&'static str, Result<Certificate, EncodeError>)> {
    let pts = calibrated::default_points().expect("CALIBRATED");
    let kernels = corpus();
    assert_eq!(kernels.len(), WANT.len());
    let mut out = Vec::new();
    for ((name, m, zero, runs), (want, burns, takes)) in kernels.into_iter().zip(WANT) {
        assert_eq!(name, want);
        let picks: Vec<Module> = pts
            .iter()
            .map(|pt| {
                let (o, r) = pebble(&m, &zero, &pt.cost);
                assert_eq!(r.burns, burns, "{name} at {pt:?}: {r:?}");
                assert!(r.cost <= r.all_recant.min(r.all_burn), "{name}: {r:?}");
                o
            })
            .collect();
        assert!(picks.windows(2).all(|w| w[0] == w[1]), "{name}");
        let (a, b) = (
            wf::check(&m).expect("wf"),
            wf::check(&picks[0]).expect("wf"),
        );
        for r in &runs {
            let at = |c| run(c, Dir::Forward, r.fuel, r.budget, &r.start);
            assert_eq!(at(&a), at(&b), "{name}: from {:?}", r.start);
        }
        let c = forward_equiv(&a, &b, &zero, name);
        match &c {
            Ok(c) => {
                assert!(takes, "{name}: taken");
                assert_eq!(c.claim, Claim::Pebble, "{name}");
                assert_eq!(c.query.matches("(check-sat)\n").count(), 2, "{name}");
            }
            Err(e) => assert!(
                !takes && matches!(e, EncodeError::Loop { .. }),
                "{name}: {e:?}"
            ),
        }
        out.push((name, c));
    }
    out
}

#[test]
fn calibrated_pass_2_certificates_are_built_or_refused_for_a_loop() {
    assert_eq!(certs().len(), WANT.len());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn calibrated_pass_2_certificates_prove_in_z3() {
    let solver = z3();
    for (name, c) in certs() {
        let Ok(c) = c else {
            println!("pebble calibrated {name}: refused (loop)");
            continue;
        };
        let v = cert::prove(&solver, &c).expect("decided");
        assert_eq!(v.outcome, Outcome::Proved, "{name}: {v:?}");
        println!("pebble calibrated Z3 PROVED {name} in {:.3} s", v.secs);
    }
}
