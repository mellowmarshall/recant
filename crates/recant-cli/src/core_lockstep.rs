//! One PISA-T machine on the Recant-Core model (#36): run as one barrel
//! thread in lockstep with the emulator there and back
//! (`recant_core_model::lockstep`), then traced forward on a fresh core
//! to its `HALT`, each cycle into the tank trace
//! (`recant_core_model::tank::analyze_snaps`) and each retired `BURN`
//! counted. App 2 ([`crate::apps_auv`]) and `recant profile --core`
//! ([`crate::profile_core`]) price the traced run.

use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::tank::{self, TankTrace};
use recant_core_model::timing::Timing;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Machine, Trap};
use recant_emu::trace::step_pc;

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
    /// The `BURN`s the forward run retired.
    pub burns: u64,
    /// Of those, the `BURN`s of a register that held a word other than 0
    /// just before it retired: the words erased.
    pub erased: u64,
}

/// Run `m` on the core of shape `t`, at most `limit` instructions a leg:
/// in lockstep with the emulator there and back, then traced forward to
/// its `HALT`. The run, and the core the traced run ends in.
pub fn forward(m: Machine, t: Timing, limit: u64) -> Result<(CoreRun, Core), String> {
    let lock = there_and_back(t, UnFetch::Carried, vec![m.clone()], limit)?;
    let mut core = Core::new(t, UnFetch::Carried, vec![m.clone()]);
    let (mut regs, mut next) = (m.regs.clone(), step_pc(&m));
    let (mut burns, mut erased, mut snaps) = (0, 0, Vec::new());
    core.run_observed(
        limit,
        |_, after| {
            if let Some(Instr::Burn { d }) = after.prog.get(next as usize).map(|w| decode(*w)) {
                burns += 1;
                erased += u64::from(regs.get(d.index()).is_some_and(|w| *w != 0));
            }
            regs.clone_from(&after.regs);
            next = step_pc(after);
        },
        |s| snaps.push(s.clone()),
    )
    .map_err(|v| v.to_string())?;
    let trap = core.outcome(0).trap();
    if trap != Some(Trap::THalt) {
        return Err(format!("the forward run stops with {trap:?}"));
    }
    let legs = &lock.legs[0];
    if legs[0].retired != core.events.retired {
        return Err("the lockstep and traced runs retire differently".into());
    }
    let bits = Bits::of(&t, m.regs.len(), &[core.threads[0].touched], m.prog.len());
    let run = CoreRun {
        events: core.events.clone(),
        bits,
        trace: tank::analyze_snaps(&snaps, bits.core())?,
        lockstep: legs[0].retired + legs[1].retired,
        burns,
        erased,
    };
    Ok((run, core))
}
