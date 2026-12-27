#![doc = "Law L13 `QF_BV` formal certificates for bounded SPSC FIFO channel reversibility, Kahn stall-invariance confluence, spatial isolation, and commit horizon non-reversibility."]

#[path = "spatial_l13_mutants.rs"]
pub mod mutants;

use crate::cert::{self, Certificate, Claim, First, Verdict, two_checks};
use crate::cert_cache::Cache;
use crate::smtlib::{Script, Sort, and, eq, not};
use crate::solver::{ATTEMPT_RLIMIT, Z3};
use crate::spatial_l13_fifo::{
    RecvFault, SendFault, UnsendFault, bv_ugt, bv_ult, declare_fifo, fifo_eq, fifo_wf,
    flip_head_state, idx_lit, step_commit, step_recv, step_send, step_unrecv, step_unsend,
    word_lit,
};
use crate::spatial_l13_region::{
    RegionFault, declare_region_state, region_eq, step_region_a, step_region_b,
};

/// Default channel payload width in bits for Law L13 certificates.
pub const DEFAULT_WORD_BITS: u32 = 32;

/// Maximum bounded ring-buffer capacity supported by Law L13 `QF_BV` certificates.
pub const MAX_CAPACITY: usize = 64;

/// Configuration for a bounded SPSC channel certificate in `QF_BV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FifoConfig {
    /// Ring-buffer slot capacity `N` (`1 <= N <= MAX_CAPACITY`).
    pub capacity: usize,
    /// Bit-vector width of each channel word (`1 <= word_bits <= 64`).
    pub word_bits: u32,
}

impl FifoConfig {
    /// Construct a `32`-bit channel configuration with capacity `capacity`.
    pub const fn new(capacity: usize) -> Self {
        Self {
            capacity,
            word_bits: DEFAULT_WORD_BITS,
        }
    }

    /// Construct a channel configuration with explicit `capacity` and `word_bits`.
    pub const fn with_word_bits(capacity: usize, word_bits: u32) -> Self {
        Self {
            capacity,
            word_bits,
        }
    }

    pub(crate) fn validate(self, min_capacity: usize) -> Result<(), String> {
        if self.capacity < min_capacity || self.capacity > MAX_CAPACITY {
            return Err(format!(
                "Law L13 channel capacity {} out of range [{min_capacity}, {MAX_CAPACITY}]",
                self.capacity
            ));
        }
        if self.word_bits == 0 || self.word_bits > 64 {
            return Err(format!(
                "Law L13 word width {} out of range [1, 64]",
                self.word_bits
            ));
        }
        Ok(())
    }
}

pub(crate) fn make_cert(
    name: String,
    premises: &Script,
    query: &Script,
    inputs: Vec<String>,
) -> Certificate {
    Certificate {
        claim: Claim::SpatialL13,
        name,
        query: two_checks(premises, query),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }
}

pub(crate) fn build_send_unsend(
    cfg: FifoConfig,
    label: &str,
    send_fault: SendFault,
    unsend_fault: UnsendFault,
) -> Result<Certificate, String> {
    let min_cap = match unsend_fault {
        UnsendFault::None => 1,
        UnsendFault::SkipTailRetreat => 2,
    };
    cfg.validate(min_cap)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 {label}: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (q0, mut inputs) = declare_fifo(&mut s, "q", cfg);
    let x_in = s.declare("x_in", Sort::Bv(cfg.word_bits));
    inputs.push(x_in.clone());

    let wf0 = fifo_wf(&mut s, "wf0", &q0, cfg);
    s.assert_named("fifo_wf_start", &wf0);
    if send_fault != SendFault::DropCapacityGuard {
        let cap = idx_lit(cfg.capacity);
        s.assert_named("fifo_not_full", &bv_ult(&q0.count, &cap));
    }
    let premises = s.clone();

    let (q1, x_mid) = step_send(&mut s, "send", &q0, &x_in, cfg, send_fault);
    let wf1 = fifo_wf(&mut s, "wf1", &q1, cfg);
    let (q2, x_out) = step_unsend(&mut s, "unsend", &q1, &x_mid, cfg, unsend_fault);
    let wf2 = fifo_wf(&mut s, "wf2", &q2, cfg);

    let zero_word = word_lit(cfg.word_bits, 0);
    let claim = and(&[
        wf1,
        wf2,
        eq(&x_mid, &zero_word),
        fifo_eq(&q2, &q0),
        eq(&x_out, &x_in),
    ]);
    s.assert_named("send_unsend_fails", &not(&claim));
    Ok(make_cert(
        format!("{label}(N={},w={})", cfg.capacity, cfg.word_bits),
        &premises,
        &s,
        inputs,
    ))
}

pub(crate) fn build_recv_unrecv(
    cfg: FifoConfig,
    label: &str,
    recv_fault: RecvFault,
) -> Result<Certificate, String> {
    cfg.validate(1)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 {label}: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (q0, mut inputs) = declare_fifo(&mut s, "q", cfg);
    let dst_in = s.declare("dst_in", Sort::Bv(cfg.word_bits));
    inputs.push(dst_in.clone());

    let wf0 = fifo_wf(&mut s, "wf0", &q0, cfg);
    s.assert_named("fifo_wf_start", &wf0);
    s.assert_named("fifo_not_empty", &bv_ugt(&q0.count, &idx_lit(0)));
    s.assert_named("dst_zero_start", &eq(&dst_in, &word_lit(cfg.word_bits, 0)));
    let premises = s.clone();

    let (q1, dst_mid) = step_recv(&mut s, "recv", &q0, &dst_in, cfg, recv_fault);
    let wf1 = fifo_wf(&mut s, "wf1", &q1, cfg);
    let (q2, dst_out) = step_unrecv(&mut s, "unrecv", &q1, &dst_mid, cfg);
    let wf2 = fifo_wf(&mut s, "wf2", &q2, cfg);

    let zero_word = word_lit(cfg.word_bits, 0);
    let claim = and(&[wf1, wf2, fifo_eq(&q2, &q0), eq(&dst_out, &zero_word)]);
    s.assert_named("recv_unrecv_fails", &not(&claim));
    Ok(make_cert(
        format!("{label}(N={},w={})", cfg.capacity, cfg.word_bits),
        &premises,
        &s,
        inputs,
    ))
}

pub(crate) fn build_kahn_commute(
    cfg: FifoConfig,
    label: &str,
    require_not_full: bool,
) -> Result<Certificate, String> {
    cfg.validate(2)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 {label}: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (q0, mut inputs) = declare_fifo(&mut s, "q", cfg);
    let x_in = s.declare("x_in", Sort::Bv(cfg.word_bits));
    let y_in = s.declare("y_in", Sort::Bv(cfg.word_bits));
    inputs.push(x_in.clone());
    inputs.push(y_in.clone());

    let wf0 = fifo_wf(&mut s, "wf0", &q0, cfg);
    let zero_word = word_lit(cfg.word_bits, 0);
    s.assert_named("fifo_wf_start", &wf0);
    s.assert_named("fifo_not_empty", &bv_ugt(&q0.count, &idx_lit(0)));
    if require_not_full {
        s.assert_named("fifo_not_full", &bv_ult(&q0.count, &idx_lit(cfg.capacity)));
    }
    s.assert_named("y_zero_start", &eq(&y_in, &zero_word));
    let premises = s.clone();

    let (q_sr_mid, x_sr) = step_send(&mut s, "sr_send", &q0, &x_in, cfg, SendFault::None);
    let (q_sr, y_sr) = step_recv(&mut s, "sr_recv", &q_sr_mid, &y_in, cfg, RecvFault::None);
    let wf_sr = fifo_wf(&mut s, "wf_sr", &q_sr, cfg);

    let (q_rs_mid, y_rs) = step_recv(&mut s, "rs_recv", &q0, &y_in, cfg, RecvFault::None);
    let (q_rs, x_rs) = step_send(&mut s, "rs_send", &q_rs_mid, &x_in, cfg, SendFault::None);
    let wf_rs = fifo_wf(&mut s, "wf_rs", &q_rs, cfg);

    let claim = and(&[
        wf_sr,
        wf_rs,
        fifo_eq(&q_sr, &q_rs),
        eq(&x_sr, &zero_word),
        eq(&x_rs, &zero_word),
        eq(&y_sr, &y_rs),
    ]);
    s.assert_named("kahn_commute_fails", &not(&claim));
    Ok(make_cert(
        format!("{label}(N={},w={})", cfg.capacity, cfg.word_bits),
        &premises,
        &s,
        inputs,
    ))
}

pub(crate) fn build_spatial_isolation(
    cfg: FifoConfig,
    label: &str,
    fault: RegionFault,
) -> Result<Certificate, String> {
    cfg.validate(1)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 {label}: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (st0, mut inputs) = declare_region_state(&mut s, "r", cfg.word_bits);
    let (cab0, cab_in) = declare_fifo(&mut s, "cab", cfg);
    inputs.extend(cab_in);

    let wf_cab0 = fifo_wf(&mut s, "wf_cab0", &cab0, cfg);
    s.assert_named("cab_wf_start", &wf_cab0);
    s.assert_named("cab_not_full", &bv_ult(&cab0.count, &idx_lit(cfg.capacity)));
    let premises = s.clone();

    let (st1, cab1) = step_region_a(&mut s, "reg_a", &st0, &cab0, cfg, fault);
    let wf_cab1 = fifo_wf(&mut s, "wf_cab1", &cab1, cfg);
    let zero_word = word_lit(cfg.word_bits, 0);

    let claim = and(&[
        wf_cab1,
        eq(&st1.words[1], &zero_word),
        eq(&st1.words[2], &st0.words[2]),
        eq(&st1.words[3], &st0.words[3]),
    ]);
    s.assert_named("spatial_isolation_fails", &not(&claim));
    Ok(make_cert(
        format!("{label}(N={},w={})", cfg.capacity, cfg.word_bits),
        &premises,
        &s,
        inputs,
    ))
}

/// Prove that `send(q, x)` followed by `unsend(q', 0)` restores every slot,
/// `head`, `tail`, `count`, and `x` bit-for-bit across all reachable non-full states.
pub fn send_unsend_involution(cfg: FifoConfig) -> Result<Certificate, String> {
    build_send_unsend(
        cfg,
        "send_unsend_involution",
        SendFault::None,
        UnsendFault::None,
    )
}

/// Prove that `recv(q, 0)` followed by `unrecv(q', dst)` restores every slot,
/// `head`, `tail`, `count`, and `dst == 0` bit-for-bit across all reachable non-empty states.
pub fn recv_unrecv_involution(cfg: FifoConfig) -> Result<Certificate, String> {
    build_recv_unrecv(cfg, "recv_unrecv_involution", RecvFault::None)
}

/// Prove Kahn stall-invariance confluence on a single channel: whenever
/// `0 < count < N` (`N >= 2`), `send; recv` and `recv; send` yield bit-identical
/// ring-buffer state, pointers, `count`, `x_out == 0`, and `y_out`.
pub fn kahn_send_recv_commute(cfg: FifoConfig) -> Result<Certificate, String> {
    build_kahn_commute(cfg, "kahn_send_recv_commute", true)
}

/// Prove that two disjoint spatial regions (`Region A` local state + channel
/// `c_ab` write side, `Region B` local state + channel `c_bc` write side)
/// commute identically across both schedule orderings.
pub fn disjoint_regions_commute(cfg: FifoConfig) -> Result<Certificate, String> {
    cfg.validate(1)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 disjoint_regions_commute: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (st0, mut inputs) = declare_region_state(&mut s, "r", cfg.word_bits);
    let (cab0, cab_in) = declare_fifo(&mut s, "cab", cfg);
    let (cbc0, cbc_in) = declare_fifo(&mut s, "cbc", cfg);
    inputs.extend(cab_in);
    inputs.extend(cbc_in);

    let wf_cab0 = fifo_wf(&mut s, "wf_cab0", &cab0, cfg);
    let wf_cbc0 = fifo_wf(&mut s, "wf_cbc0", &cbc0, cfg);
    let cap = idx_lit(cfg.capacity);
    s.assert_named("cab_wf_start", &wf_cab0);
    s.assert_named("cab_not_full", &bv_ult(&cab0.count, &cap));
    s.assert_named("cbc_wf_start", &wf_cbc0);
    s.assert_named("cbc_not_full", &bv_ult(&cbc0.count, &cap));
    let premises = s.clone();

    let (st_ab_mid, cab_ab) = step_region_a(&mut s, "ab_a", &st0, &cab0, cfg, RegionFault::None);
    let (st_ab, cbc_ab) = step_region_b(&mut s, "ab_b", &st_ab_mid, &cbc0, cfg);
    let wf_cab_ab = fifo_wf(&mut s, "wf_cab_ab", &cab_ab, cfg);
    let wf_cbc_ab = fifo_wf(&mut s, "wf_cbc_ab", &cbc_ab, cfg);

    let (st_ba_mid, cbc_ba) = step_region_b(&mut s, "ba_b", &st0, &cbc0, cfg);
    let (st_ba, cab_ba) = step_region_a(&mut s, "ba_a", &st_ba_mid, &cab0, cfg, RegionFault::None);
    let wf_cab_ba = fifo_wf(&mut s, "wf_cab_ba", &cab_ba, cfg);
    let wf_cbc_ba = fifo_wf(&mut s, "wf_cbc_ba", &cbc_ba, cfg);

    let zero_word = word_lit(cfg.word_bits, 0);
    let claim = and(&[
        wf_cab_ab,
        wf_cbc_ab,
        wf_cab_ba,
        wf_cbc_ba,
        region_eq(&st_ab, &st_ba),
        fifo_eq(&cab_ab, &cab_ba),
        fifo_eq(&cbc_ab, &cbc_ba),
        eq(&st_ab.words[1], &zero_word),
        eq(&st_ab.words[3], &zero_word),
    ]);
    s.assert_named("disjoint_regions_commute_fails", &not(&claim));
    Ok(make_cert(
        format!(
            "disjoint_regions_commute(N={},w={})",
            cfg.capacity, cfg.word_bits
        ),
        &premises,
        &s,
        inputs,
    ))
}

/// Prove that an operation on Region A leaves Region B's local state bit-identical.
pub fn spatial_isolation(cfg: FifoConfig) -> Result<Certificate, String> {
    build_spatial_isolation(cfg, "spatial_isolation", RegionFault::None)
}

/// Prove that an external `commit` (erasing/exporting the head word without
/// storing it in reversible state) is universally non-injective: every reachable
/// non-empty state `q` has a distinct well-formed partner `q_alt != q` mapping
/// to the bit-identical post-commit channel state (`needs(Horizon)` justification).
pub fn commit_horizon_irreversible(cfg: FifoConfig) -> Result<Certificate, String> {
    cfg.validate(1)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 commit_horizon_irreversible: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (q0, inputs) = declare_fifo(&mut s, "q", cfg);
    let wf0 = fifo_wf(&mut s, "wf0", &q0, cfg);
    s.assert_named("fifo_wf_start", &wf0);
    s.assert_named("fifo_not_empty", &bv_ugt(&q0.count, &idx_lit(0)));
    let premises = s.clone();

    let q_alt = flip_head_state(&mut s, "alt", &q0, cfg);
    let wf_alt = fifo_wf(&mut s, "wf_alt", &q_alt, cfg);
    let post0 = step_commit(&mut s, "c0", &q0, cfg);
    let post_alt = step_commit(&mut s, "c1", &q_alt, cfg);
    let wf_post = fifo_wf(&mut s, "wf_post", &post0, cfg);

    let claim = and(&[
        wf_alt,
        wf_post,
        not(&fifo_eq(&q_alt, &q0)),
        fifo_eq(&post_alt, &post0),
    ]);
    s.assert_named("commit_horizon_irreversible_fails", &not(&claim));
    Ok(make_cert(
        format!(
            "commit_horizon_irreversible(N={},w={})",
            cfg.capacity, cfg.word_bits
        ),
        &premises,
        &s,
        inputs,
    ))
}

/// Build all positive Law L13 theorem certificates applicable to `cfg`.
pub fn suite_for_capacity(cfg: FifoConfig) -> Result<Vec<Certificate>, String> {
    let mut out = vec![send_unsend_involution(cfg)?, recv_unrecv_involution(cfg)?];
    if cfg.capacity >= 2 {
        out.push(kahn_send_recv_commute(cfg)?);
    }
    out.push(disjoint_regions_commute(cfg)?);
    out.push(spatial_isolation(cfg)?);
    out.push(commit_horizon_irreversible(cfg)?);
    Ok(out)
}

/// Decide a Law L13 certificate using the live pinned Z3 solver at [`ATTEMPT_RLIMIT`].
pub fn decide(z3: &Z3, cert: &Certificate) -> Result<Verdict, String> {
    decide_with_rlimit(z3, cert, ATTEMPT_RLIMIT)
}

/// Decide a Law L13 certificate using the live pinned Z3 solver at `rlimit`.
pub fn decide_with_rlimit(z3: &Z3, cert: &Certificate, rlimit: u64) -> Result<Verdict, String> {
    cert::prove_first(z3, &Cache::live(), cert, rlimit, First::Exact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cert::Outcome;

    #[test]
    fn make_cert_detects_vacuous_contradictory_premises_in_live_z3() {
        let z3 = Z3::from_env().expect("pinned Z3");
        let mut s = Script::new();
        let x = s.declare("x", Sort::Bv(32));
        s.assert_named("x_zero", &eq(&x, &word_lit(32, 0)));
        s.assert_named("x_one", &eq(&x, &word_lit(32, 1)));
        let premises = s.clone();
        s.assert_named("trivial_neg", &not(&eq(&x, &x)));
        let cert = make_cert("vacuous_probe".into(), &premises, &s, vec![x]);
        let verdict = decide(&z3, &cert).expect("z3 decides");
        assert_eq!(verdict.outcome, Outcome::Vacuous);
    }
}
