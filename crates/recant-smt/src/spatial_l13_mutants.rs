#![doc = "Negative Law L13 mutant and commit-injectivity refutation certificates that must yield `Outcome::Refuted(_)` with concrete Z3 counterexamples."]

use crate::cert::Certificate;
use crate::smtlib::{Script, and, not};
use crate::spatial_l13_cert::{
    FifoConfig, build_kahn_commute, build_recv_unrecv, build_send_unsend, build_spatial_isolation,
    make_cert,
};
use crate::spatial_l13_fifo::{
    RecvFault, SendFault, UnsendFault, bv_ugt, declare_fifo, fifo_eq, fifo_wf, idx_lit, step_commit,
};
use crate::spatial_l13_region::RegionFault;

/// Negative injectivity claim for `commit`: asserts that `commit(q1) == commit(q2)`
/// implies `q1 == q2`. Live Z3 refutes this (`Outcome::Refuted`) with a concrete
/// witness pair `(q1 != q2)` mapping to the same post-commit state.
pub fn commit_injectivity_claim(cfg: FifoConfig) -> Result<Certificate, String> {
    cfg.validate(1)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt Law L13 commit_injectivity_claim: capacity={} word_bits={}",
        cfg.capacity, cfg.word_bits
    ));
    let (q1, mut inputs) = declare_fifo(&mut s, "q1", cfg);
    let (q2, q2_in) = declare_fifo(&mut s, "q2", cfg);
    inputs.extend(q2_in);

    let wf1 = fifo_wf(&mut s, "wf1", &q1, cfg);
    let wf2 = fifo_wf(&mut s, "wf2", &q2, cfg);
    let post1 = step_commit(&mut s, "c1", &q1, cfg);
    let post2 = step_commit(&mut s, "c2", &q2, cfg);
    s.assert_named("q1_wf", &wf1);
    s.assert_named("q1_not_empty", &bv_ugt(&q1.count, &idx_lit(0)));
    s.assert_named("q2_wf", &wf2);
    s.assert_named("q2_not_empty", &bv_ugt(&q2.count, &idx_lit(0)));
    s.assert_named("same_post_commit", &fifo_eq(&post1, &post2));
    let premises = s.clone();

    s.assert_named("commit_not_injective", &not(&and(&[fifo_eq(&q1, &q2)])));
    Ok(make_cert(
        format!(
            "commit_injectivity_claim(N={},w={})",
            cfg.capacity, cfg.word_bits
        ),
        &premises,
        &s,
        inputs,
    ))
}

/// Negative mutant: off-by-one wrap-around pointer (`tail' = tail + 1` without
/// wrapping when `tail == N - 1`). Must yield `Outcome::Refuted(_)`.
pub fn off_by_one_wraparound(cfg: FifoConfig) -> Result<Certificate, String> {
    build_send_unsend(
        cfg,
        "mutant_off_by_one_wraparound",
        SendFault::OffByOneWrap,
        UnsendFault::None,
    )
}

/// Negative mutant: lossy full-FIFO overwrite (omitting the `count < N` guard
/// on `send`). Must yield `Outcome::Refuted(_)`.
pub fn lossy_full_fifo_overwrite(cfg: FifoConfig) -> Result<Certificate, String> {
    build_send_unsend(
        cfg,
        "mutant_lossy_full_fifo_overwrite",
        SendFault::DropCapacityGuard,
        UnsendFault::None,
    )
}

/// Negative mutant: dirty slot leak on `recv` (failing to zero `buf[head]`).
/// Must yield `Outcome::Refuted(_)`.
pub fn dirty_slot_leak_recv(cfg: FifoConfig) -> Result<Certificate, String> {
    build_recv_unrecv(cfg, "mutant_dirty_slot_leak_recv", RecvFault::DirtyHeadSlot)
}

/// Negative mutant: dirty sender register leak on `send` (failing to zero `x`).
/// Must yield `Outcome::Refuted(_)`.
pub fn dirty_slot_leak_send(cfg: FifoConfig) -> Result<Certificate, String> {
    build_send_unsend(
        cfg,
        "mutant_dirty_slot_leak_send",
        SendFault::DirtySenderWord,
        UnsendFault::None,
    )
}

/// Negative mutant: corrupted inverse pointer update in `unsend` (omitting
/// `tail` retreat, `N >= 2`). Must yield `Outcome::Refuted(_)`.
pub fn corrupted_unsend_pointer(cfg: FifoConfig) -> Result<Certificate, String> {
    build_send_unsend(
        cfg,
        "mutant_corrupted_unsend_pointer",
        SendFault::None,
        UnsendFault::SkipTailRetreat,
    )
}

/// Negative mutant: Kahn confluence with missing `count < N` guard (`N >= 2`).
/// Must yield `Outcome::Refuted(_)`.
pub fn kahn_missing_nonfull_guard(cfg: FifoConfig) -> Result<Certificate, String> {
    build_kahn_commute(cfg, "mutant_kahn_missing_nonfull_guard", false)
}

/// Negative mutant: non-linear cross-region alias leak allowing Region A to
/// mutate a word in Region B. Must yield `Outcome::Refuted(_)`.
pub fn nonlinear_alias_leak(cfg: FifoConfig) -> Result<Certificate, String> {
    build_spatial_isolation(
        cfg,
        "mutant_nonlinear_alias_leak",
        RegionFault::AliasWriteToRegionB,
    )
}

/// Build all Law L13 negative mutant and injectivity-refutation certificates
/// applicable to `cfg`.
pub fn suite_for_capacity(cfg: FifoConfig) -> Result<Vec<Certificate>, String> {
    let mut out = vec![
        commit_injectivity_claim(cfg)?,
        off_by_one_wraparound(cfg)?,
        lossy_full_fifo_overwrite(cfg)?,
        dirty_slot_leak_recv(cfg)?,
        dirty_slot_leak_send(cfg)?,
    ];
    if cfg.capacity >= 2 {
        out.push(corrupted_unsend_pointer(cfg)?);
        out.push(kahn_missing_nonfull_guard(cfg)?);
    }
    out.push(nonlinear_alias_leak(cfg)?);
    Ok(out)
}
