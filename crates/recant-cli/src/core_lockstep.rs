//! One PISA-T machine on the Recant-Core model (#36): run as one barrel
//! thread in lockstep with the emulator there and back
//! (`recant_core_model::lockstep`), then traced forward on a fresh core
//! to its `HALT` (`recant_core_model::tank::trace_core`). App 2
//! ([`crate::apps_auv`]) and `recant profile --core`
//! ([`crate::profile_core`]) price the traced run.

use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::tank::{self, TankTrace};
use recant_core_model::timing::Timing;
use recant_emu::machine::{Machine, Trap};

/// The forward run of one machine on the core, checked against the
/// emulator.
#[derive(Clone, Debug)]
pub struct CoreRun {
    /// The forward run's events.
    pub events: Events,
    /// Its held bits.
    pub bits: Bits,
    /// Its tank trace (all contexts held).
    pub trace: TankTrace,
    /// Instructions retired in lockstep with the emulator, both legs.
    pub lockstep: u64,
}

/// Run `m` on the core of shape `t`, at most `limit` instructions a leg:
/// in lockstep with the emulator there and back, then traced forward to
/// its `HALT`. The run, and the core the traced run ends in.
pub fn forward(m: Machine, t: Timing, limit: u64) -> Result<(CoreRun, Core), String> {
    let lock = there_and_back(t, UnFetch::Carried, vec![m.clone()], limit)?;
    let mut core = Core::new(t, UnFetch::Carried, vec![m.clone()]);
    let trace = tank::trace_core(&mut core, limit, true)?;
    let trap = core.outcome(0).trap();
    if trap != Some(Trap::THalt) {
        return Err(format!("the forward run stops with {trap:?}"));
    }
    let legs = &lock.legs[0];
    if legs[0].retired != core.events.retired {
        return Err("the lockstep and traced runs retire differently".into());
    }
    let run = CoreRun {
        events: core.events.clone(),
        bits: Bits::of(&t, m.regs.len(), &[core.threads[0].touched], m.prog.len()),
        trace,
        lockstep: legs[0].retired + legs[1].retired,
    };
    Ok((run, core))
}
