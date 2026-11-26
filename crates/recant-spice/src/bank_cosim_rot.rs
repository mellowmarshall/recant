//! Gate 3's data and chains (issue #774): four independent data streams,
//! one per rotated copy of the slice ([`crate::lal2_chain_rot`]), the
//! block-cal chain and the slow-loop segment chain.
//!
//! **Streams** ([`STREAMS`]): copy `r6_` (shift `−2`) reads
//! [`Pattern::Random`], `r0_` `Seeded(1)`, `r2_` `Seeded(2)` and `r4_`
//! `Seeded(3)`. Each is its own stream of [`Pattern::waves`], so a copy
//! sees the data of one long run of its pattern in every segment.
//!
//! **The hook** ([`Ctx::rot4`]): with it set, a slow-loop segment
//! (`bank_slow_block_seg::segment`) runs [`segment_chain`] in
//! place of the plain slice. Everything else is the Gate 2 path: the
//! deck, the banks, the ballast, the restart, the store and the logic.
//! The deck text holds the four copies, so the store keys differ from
//! every plain run's.

use crate::bank_cosim::Pattern;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_slow_block_seg::{SEGMENT, Segment, segment};
use crate::lal2_chain::Chain;
use crate::lal2_chain_logic::Logic;
use crate::lal2_chain_rot::{rot4_block_chain, rot4_segment_chain};
use crate::lal2_prefix::Combo;

/// The four streams, in [`crate::lal2_chain_rot::SHIFTS`] order.
pub const STREAMS: [Pattern; 4] = [
    Pattern::Random,
    Pattern::Seeded(1),
    Pattern::Seeded(2),
    Pattern::Seeded(3),
];

/// The pattern a rotated run is stored under (its first stream's).
pub const LABEL: Pattern = Pattern::Random;

/// Each stream's waves over a run of `total` cycles ([`Pattern::waves`]).
pub fn streams(total: usize) -> [Vec<Combo>; 4] {
    STREAMS.map(|p| p.waves(total))
}

/// The chain of the segment from cycle `first` of a run of `total`
/// cycles: the waves `first − 1 ..= first + SEGMENT` of every stream.
pub fn segment_chain(first: usize, total: usize) -> Result<Chain, String> {
    if first + SEGMENT > total {
        return Err(format!("cycles {first} + {SEGMENT} past {total}"));
    }
    let w = streams(total);
    let at = |i: usize| &w[i][first..first + SEGMENT + 2];
    rot4_segment_chain([at(0), at(1), at(2), at(3)])
}

/// The block-cal chain of `cycles` simulated cycles: wave −1 and the
/// waves `0 ..= cycles` of every stream.
pub fn block_chain(cycles: usize) -> Result<Chain, String> {
    let w = streams(cycles);
    rot4_block_chain([&w[0], &w[1], &w[2], &w[3]], cycles)
}

/// A short run on other streams (issue #774, Gate 3b's Pass 2b legs,
/// [`crate::bank_g3_pass2b_run`]): its four streams in place of
/// [`STREAMS`] and its cycles in place of [`SEGMENT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leg {
    /// The streams, in [`crate::lal2_chain_rot::SHIFTS`] order.
    pub streams: [Pattern; 4],
    /// Cycles of the run.
    pub cycles: usize,
}

/// Gate 3c's 8-cycle restart segments on Gate 3's own [`STREAMS`] (issue
/// #774, Law (b): [`crate::bank_slow_parity_run`]). Its chain from cycle
/// `first` is the first `8 + 2` waves of [`segment_chain`]'s, so its
/// sources are the 16-cycle segment's over cycles `first .. first + 8`
/// and a restart reads the same state nodes.
pub const LEG_8: Leg = Leg {
    streams: STREAMS,
    cycles: 8,
};

impl Leg {
    /// The leg's chain from cycle `first` of a run of `total` cycles:
    /// the waves `first − 1 ..= first + cycles` of every stream.
    pub fn chain(&self, first: usize, total: usize) -> Result<Chain, String> {
        if first + self.cycles > total {
            return Err(format!("cycles {first} + {} past {total}", self.cycles));
        }
        let w = self.streams.map(|p| p.waves(total));
        let at = |i: usize| &w[i][first..first + self.cycles + 2];
        let c = crate::lal2_chain_rot::rot4([at(0), at(1), at(2), at(3)])?;
        c.check()?;
        Ok(c)
    }
}

/// The segment chain of `cx` from cycle `first` of `total`: the rotated
/// block with [`Ctx::rot4`] (on [`Ctx::leg`]'s streams if set), else the
/// plain slice of pattern `p`.
pub fn ctx_segment_chain(
    cx: &Ctx,
    p: Pattern,
    (first, total): (usize, usize),
) -> Result<Chain, String> {
    match (cx.rot4, cx.leg) {
        (true, Some(l)) => l.chain(first, total),
        (true, None) => segment_chain(first, total),
        (false, Some(_)) => Err("a Pass 2b leg runs on the rotated block (Ctx::rot4)".into()),
        (false, None) => crate::bank_slow_block_seg::chain(p, cx.balanced, (first, SEGMENT, total)),
    }
}

/// Segment 0 of a slow-loop run of `total` cycles on the rails `rails`
/// (pre-ballast; each with its start drive) with the calibrated ballast
/// `fb`, through the store `dir`: the segment
/// [`crate::bank_slow_block::run`] makes first (the same store key).
/// Also whether it was read from the store, and its logic.
pub fn first_segment(
    cx: &Ctx,
    rails: &[crate::bank_cosim_coupled::Banked],
    fb: &crate::bank_ballast::FinBallast,
    (total, dir): (usize, &std::path::Path),
) -> Result<(Segment, bool, Option<Logic>), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let r = fb.rails(&cx.design, rails)?;
    let model = crate::bank_card_key::model_text(cx.bench.tools())?;
    let at = (LABEL, 0, total);
    let (s, _, cached, logic) = segment(cx, &r, at, None, (&model, dir), Some(fb))?;
    Ok((s, cached, logic))
}

/// Whether the units `got` (by name) are exactly `chain`'s checked units
/// and those cover the four rotated slices
/// ([`crate::lal2_chain_rot::PREFIXES`]) evenly, each slice at least one.
pub fn covers_slices(chain: &Chain, got: &[String]) -> bool {
    let want: std::collections::BTreeSet<String> = crate::lal2_chain_run::unit_names(chain)
        .into_iter()
        .collect();
    let per = |p: &str| want.iter().filter(|n| n.starts_with(p)).count();
    let even = crate::lal2_chain_rot::PREFIXES
        .iter()
        .all(|p| per(p) > 0 && 4 * per(p) == want.len());
    let set: std::collections::BTreeSet<&String> = got.iter().collect();
    even && got.len() == want.len()
        && set.len() == want.len()
        && set.iter().all(|n| want.contains(*n))
}
