//! Gate 3b's Pass 2b runs (issue #774; the math and gates:
//! [`crate::bank_g3_pass2b`]): Leg A, Leg B and `new_seg0` on the seg0
//! deck builder ([`first_segment`]: wave −1, the deck's own `.ic`, the
//! rails pre-ballast with the calibrated ballast put on them once, so the
//! rests are the plant's and `j` is the pre-ballast-cal drive).
//!
//! - **A leg** runs with [`Ctx::leg`] set to [`LEG`] (its streams and
//!   [`LEG_CYCLES`] cycles, marked in the deck and so in the key) on
//!   the ballast plan held at [`LEG_CODE`] ([`flat`]: no toggles).
//! - **`new_seg0`** is segment 0 of the run on the calibrated drives
//!   ([`exact_rails`]): Gate 3's streams, the plan's codes, its own key,
//!   the segment Step 2's run makes first.
//!
//! Every run is a store run under its full `seg::key_with` key, so the
//! stored passes, `old_seg0` and the legs never overwrite each other.

use crate::bank_ballast::FinBallast;
use crate::bank_ballast_deck as bbd;
use crate::bank_cosim as bc;
use crate::bank_cosim_coupled::{Banked, coupled_deck};
use crate::bank_cosim_jobs::Ctx;
use crate::bank_cosim_rot::{LABEL, Leg, ctx_segment_chain, first_segment};
use crate::bank_g3_pass2b::{Cal, DI_STEP, LEG_CODE, LEG_CYCLES, LEG_STREAMS, check_odd, stepped};
use crate::bank_slow_block_seg::{self as seg, Segment};
use crate::lal2_chain_logic::Logic;
use std::path::Path;

/// A Pass 2b leg on the rotated block.
pub const LEG: Leg = Leg {
    streams: LEG_STREAMS,
    cycles: LEG_CYCLES,
};

/// The legs: A at the Pass 2 drive, B moved by [`DI_STEP`].
pub const LEGS: [(&str, f64); 2] = [("A", 0.0), ("B", DI_STEP)];

/// `fb` held at [`LEG_CODE`] in every cycle (an error if that is not
/// its top code).
pub fn flat(fb: &FinBallast) -> Result<FinBallast, String> {
    if fb.top() != LEG_CODE {
        return Err(format!(
            "the plan's top code is {}, not {LEG_CODE}",
            fb.top()
        ));
    }
    let mut x = fb.clone();
    x.codes = vec![LEG_CODE; fb.codes.len()];
    Ok(x)
}

/// The rails `pre` (pre-ballast) of a leg of DC step `di`: Leg A's
/// (`di = 0`) as they are, else [`stepped`].
pub fn leg_rails(pre: &[Banked], di: f64) -> Vec<Banked> {
    let mut r = pre.to_vec();
    if di != 0.0 {
        for x in &mut r {
            x.drive = stepped(&x.drive, di);
        }
    }
    r
}

/// The rails `pre` (pre-ballast) on Pass 2b's calibrated drives.
pub fn exact_rails(pre: &[Banked], cal: &Cal) -> Vec<Banked> {
    let mut r = pre.to_vec();
    for (x, e) in r.iter_mut().zip(&cal.exact) {
        x.drive = e.clone();
    }
    r
}

fn is_leg(cx: &Ctx) -> Result<(), String> {
    check_odd(&cx.design)?;
    match (cx.rot4, cx.leg) {
        (true, Some(l)) if l == LEG => Ok(()),
        _ => Err("not a Pass 2b leg context (rot4 with Ctx::leg = LEG)".into()),
    }
}

/// Run (or read) a leg of DC step `di` on the rails `pre` (pre-ballast)
/// with the calibrated ballast `fb` through the store `dir` (`cx`: a leg
/// context, [`LEG`]). Also whether it was read, and its logic.
pub fn run_leg(
    cx: &Ctx,
    pre: &[Banked],
    fb: &FinBallast,
    (di, total, dir): (f64, usize, &Path),
) -> Result<(Segment, bool, Option<Logic>), String> {
    is_leg(cx)?;
    first_segment(cx, &leg_rails(pre, di), &flat(fb)?, (total, dir))
}

/// Run (or read) `new_seg0`: segment 0 of a run of `total` cycles on
/// the calibrated drives (`cx`: Gate 3's context, no leg).
pub fn run_new_seg0(
    cx: &Ctx,
    pre: &[Banked],
    fb: &FinBallast,
    (cal, total, dir): (&Cal, usize, &Path),
) -> Result<(Segment, bool, Option<Logic>), String> {
    if cx.leg.is_some() || !cx.rot4 {
        return Err("new_seg0 runs on Gate 3's context".into());
    }
    check_odd(&cx.design)?;
    first_segment(cx, &exact_rails(pre, cal), fb, (total, dir))
}

/// A leg's deck of DC step `di` before any run (as `segment` writes
/// it) and its kept nodes with the ballast's meters.
pub fn leg_deck(
    cx: &Ctx,
    pre: &[Banked],
    fb: &FinBallast,
    (di, total): (f64, usize),
) -> Result<(String, usize), String> {
    is_leg(cx)?;
    let (d, t) = (&cx.design, &cx.timing);
    let fl = flat(fb)?;
    let rails = fl.rails(d, &leg_rails(pre, di))?;
    let mut chain = ctx_segment_chain(cx, LABEL, (0, total))?;
    cx.apply_cells(&mut chain);
    let body = cx.body(&chain, t);
    let mut own = coupled_deck(&body, d, t, &rails)?;
    own = bbd::patch(&own, (d, t), &rails, &fl, (0, LEG_CYCLES));
    own.push_str(&format!("* leg {} cycles {:?}\n", LEG.cycles, LEG.streams));
    let n = seg::bank_states(d, &rails).len()
        + seg::block_states(&body).len()
        + bbd::ballast_states(&rails, &fl).len();
    Ok((own, n + 3 * rails.len()))
}

/// A run's estimate of `cycles` cycles with `kept` kept nodes and
/// meters on the 8 rails of `cx`'s design, bytes (`seg::bytes`).
pub fn run_bytes(cx: &Ctx, (cycles, kept): (usize, usize)) -> u64 {
    let d = &cx.design;
    let traps = d.res.len() - d.bank.harmonics().count();
    let steps = cx.cosim_steps.unwrap_or(bc::STEPS);
    seg::bytes((8, cycles, traps), (kept, steps))
}
