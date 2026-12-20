//! Suite proof-strategy tables (`LONG`, `BY_PARTS`, `EXACT_FIRST`,
//! `SIM_FIRST`) and `prove` / `prove_cases` helpers, shared by `certs` and
//! `backend_audit`.

use super::demangled;
use recant_smt::cert::{self, Certificate, Claim, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_split;
use recant_smt::solver::{self, Z3};

/// The claims that keep the long limit [`solver::LONG_RLIMIT`] in place
/// of the fail-fast [`solver::ATTEMPT_RLIMIT`] (#160): each one proves, but
/// in neither form within the short limit, so that limit alone would make
/// it undecided, a weaker claim. One entry is there for headroom instead:
/// `arrays::huffman::count_lengths`'s `lift` proves within the short limit
/// (rlimit 87,200,751 from an empty cache), but at 87 % of it, so a small
/// change of its query could pass the limit (#403 looks for a cheaper
/// encoding). By certificate name and claim, with why. With the
/// cache warm they cost nothing.
pub const LONG: &[(&str, Claim, &str)] = &[
    (
        "lifted kernels::ops_signed",
        Claim::LiftSim,
        "its product-lemma form (#596) proves on x86-64 at rlimit 94,871,493 (95% of the attempt limit) and on RV32IM at rlimit 116,622,166 across its 6 claims",
    ),
    (
        "lifted kernels::ops_signed",
        Claim::Backend,
        "part 4 (CSWAP on signed min/max with five variable shifts) proves in its product-lemma form at rlimit 218,670,337 (40.7 s cold)",
    ),
    (
        "suite suite::arith::isqrt",
        Claim::BackendSim,
        "its abstract form proves in about 56 s (its whole-run backend claim is undecided even at the long limit)",
    ),
    (
        "suite suite::arith::isqrt",
        Claim::Lift,
        "its exact whole-run form proves at rlimit 248,024,969 (63.5 s cold, #607, matching whole_function_lift_certificates_agree_with_the_structural_check)",
    ),
    (
        "suite suite::arith::isqrt",
        Claim::LiftSim,
        "claim 4 of its 17 claims proves at rlimit 247,127,867 when split one check per claim (#607)",
    ),
    (
        "suite suite::checksum::crc32c_word",
        Claim::BackendSim,
        "eight unrolled CRC rounds by bits: about 41 s",
    ),
];

/// The claims proved by their parts (`cert_split::prove_by_cases_in`,
/// #500): the same claim, each conjunct under its antecedents checked
/// alone; an `invert` claim's parts also each by the cases of its first
/// branches (`cert::invert_cases`, `proofs::invert_certificates_on_the_real_programs`).
/// Each one is undecided as one query at the attempt limit, and every
/// part proves within it. By certificate name and claim, with why
/// (measured cold, #500).
pub const BY_PARTS: &[(&str, Claim, &str)] = &[
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Lift,
        "the two-word product (#496, #675): as one query it is undecided at the attempt limit in both forms on 10 of 10 Z3 seeds since #672 (before it, the abstract form proved on 5 of 10 seeds, at rlimit 64,980,215 to 87,151,101; `backend_audit` still proves it as one query at `LONG_RLIMIT` 2B); its 23 parts prove in their exact form (the parts 108,317 in all, excluding lemmas; largest check 32,311,209 on a lemma)",
    ),
    (
        "kernels::refused_wide",
        Claim::Lift,
        "the same function inlined (#496): as above",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Invert,
        "the two-word product (#496, #675): undecided as one query at the attempt limit (and after 20 min at the long limit before #672); since #672 each of its 168 parts (42 × 4 cases of the two first branches) proves in its exact form (largest case rlimit 5,034)",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::Invert,
        "the same function inlined (#496): as above",
    ),
    (
        "lifted kernels::ops_signed",
        Claim::Backend,
        "six 5-stage barrel shifters and lowered products (#596): undecided as one query; every part proves (part 4 in LONG at rlimit 218,670,337)",
    ),
    (
        "lifted kernels::ops_signed",
        Claim::BackendBack,
        "the backward form of ops_signed (#596): undecided as one query at 100,000,000; each of its 41 parts proves within it (most 99,412,507)",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Backend,
        "two-word product (#507): split by first branch guards of both sides (backend_cases), all 144 parts prove abstract at rlimit 60,828,092 within the attempt limit",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::Backend,
        "two-word product inlined (#507): as above",
    ),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::BackendBack,
        "two-word product (#507): split by forward branch guard (backend_back_cases), all 66 parts prove abstract at rlimit 10,614 within the attempt limit",
    ),
    (
        "lifted kernels::refused_wide",
        Claim::BackendBack,
        "two-word product inlined (#507): as above",
    ),
];

/// [`BY_PARTS`] entries tried in their [`cert::First::Abstract`] form
/// first without escalating to [`LONG`] (kept separate so [`BY_PARTS`]
/// keeps its homogeneous `&[(&str, Claim, &str)]` type).
pub const BY_PARTS_ABSTRACT: &[(&str, Claim)] = &[
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::Backend,
    ),
    ("lifted kernels::refused_wide", Claim::Backend),
    (
        "lifted kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::BackendBack,
    ),
    ("lifted kernels::refused_wide", Claim::BackendBack),
];

/// The claims whose exact form is tried first ([`cert::First::Exact`],
/// #196): each has products, and its abstract form costs far more than
/// its exact one. By certificate name and claim, with why.
pub const EXACT_FIRST: &[(&str, Claim, &str)] = &[
    (
        "suite suite::arith::isqrt",
        Claim::BackendBack,
        "its exact form proves in 0.04 s (rlimit 35,982), its abstract form in about 119 s at the long limit",
    ),
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        Claim::LiftSim,
        "the two-word product (#496) as one query: its exact form proves in 0.14 s (rlimit 930,158), its abstract form spends the attempt limit (17 s)",
    ),
    (
        "kernels::refused_wide",
        Claim::LiftSim,
        "the same function inlined (#496): as above",
    ),
];

/// The suite's claims whose simulation form is tried before their
/// whole-run form (#220): the whole-run form is undecided at the rlimit,
/// and the simulation form proves. Either form, proved, proves the claim,
/// and the whole-run form is still tried where the simulation form is
/// not proved, so only the order, so the cost, changes. By the whole-run
/// certificate's name and claim, with why (measured cold, #220).
pub const SIM_FIRST: &[(&str, Claim, &str)] = &[
    (
        "suite suite::bits::nlz",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 33.7 s; its simulation form proves in 0.36 s (rlimit 987)",
    ),
    (
        "suite suite::bits::ilog2",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 36.1 s; its simulation form proves in 0.13 s (rlimit 1,011)",
    ),
    (
        "suite suite::arith::fix16_mul",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 102 s since its straight-line updates are in place (#258; 0.94 s before); its simulation form proves in 0.04 s (rlimit 2,099)",
    ),
    (
        "suite suite::bits::ntz",
        Claim::BackendBack,
        "its whole-run form is undecided (sat, unknown) after 29.1 s since its straight-line updates are in place (#258; 12.3 s before); its simulation form proves in 0.04 s (rlimit 1,055)",
    ),
];

/// The name a table lists `c` by: a bound lemma's by its function's Rust
/// path.
fn listed_as(c: &Certificate) -> String {
    match c.name.strip_prefix("lift-bound ") {
        Some(sym) => format!("lift-bound {}", demangled(sym)),
        None => c.name.clone(),
    }
}

/// The `each_check` claims proved one check per claim
/// (`cert_split::prove_in`, #607): undecided as one merged `(push)`/`(pop)`
/// script at the attempt limit, and decided when each claim runs alone.
pub const BY_CLAIMS: &[(&str, Claim, &str)] = &[
    (
        "suite suite::arith::icbrt",
        Claim::LiftSim,
        "9 claims: undecided as one (push)/(pop) script at rlimit 100,008,459; one check per claim proves within the attempt limit (most 90,154,656, kept off LONG like ops_signed BackendBack at 99,412,507 so BY_CLAIMS also exercises the short-limit route, #607)",
    ),
    (
        "suite suite::arith::isqrt",
        Claim::LiftSim,
        "17 claims: undecided as one (push)/(pop) script at rlimit 100,018,879; one check per claim at the long limit proves (rlimit 247,127,867, #607)",
    ),
    (
        "lifted kernels::q16::mul",
        Claim::LiftSim,
        "15 claims with 4-mul32 sext32 product: undecided as one (push)/(pop) script at rlimit 200,056,723; one check per claim proves within the attempt limit (#1193)",
    ),
];

/// Decide `c` as [`cert::prove`] does, but with the long limit when it or
/// one of its lemmas is in [`LONG`], its exact form first when it is in
/// [`EXACT_FIRST`], one check per claim when it is in [`BY_CLAIMS`], and by
/// its parts when it is in [`BY_PARTS`].
pub fn prove(z3: &Z3, c: &Certificate) -> Result<Verdict, String> {
    prove_cases(z3, c, &[])
}

/// [`prove`], a claim in [`BY_PARTS`] by its parts, each by the cases of
/// `terms`.
pub fn prove_cases(z3: &Z3, c: &Certificate, terms: &[String]) -> Result<Verdict, String> {
    let is = |c: &Certificate, t: &[(&str, Claim, &str)]| {
        t.iter()
            .any(|(n, k, _)| *n == listed_as(c) && *k == c.claim)
    };
    let listed = |t: &[(&str, Claim, &str)]| is(c, t);
    let secs = if listed(LONG) || c.lemmas.iter().any(|l| is(l, LONG)) {
        solver::LONG_RLIMIT
    } else {
        solver::ATTEMPT_RLIMIT
    };
    if listed(BY_CLAIMS) {
        return cert_split::prove_in(z3, &Cache::standard(), c, secs);
    }
    if listed(BY_PARTS) {
        let name = listed_as(c);
        let abs = BY_PARTS_ABSTRACT
            .iter()
            .any(|(n, k)| *n == name && *k == c.claim);
        let first = match abs || (listed(LONG) && !listed(EXACT_FIRST)) {
            true => cert::First::Abstract,
            false => cert::First::Exact,
        };
        let by = cert_split::prove_by_cases_first_in(z3, &Cache::standard(), c, terms, secs, first);
        return by.map(|(v, _)| v);
    }
    let first = match listed(EXACT_FIRST) {
        true => cert::First::Exact,
        false => cert::First::Abstract,
    };
    cert::prove_first(z3, &Cache::standard(), c, secs, first)
}
