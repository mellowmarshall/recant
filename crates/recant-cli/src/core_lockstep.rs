//! One PISA-T machine on the Recant-Core model (#36): run as one barrel
//! thread in lockstep with the emulator there and back
//! (`recant_core_model::lockstep`), then traced forward on a fresh core
//! to its `HALT`, each cycle into the tank trace
//! (`recant_core_model::tank::analyze_snaps`) and each retired `BURN`
//! counted. App 2 ([`crate::apps_auv`]) prices the traced run, whose
//! rows it reads; `recant profile --core` ([`crate::profile_core`]) prices
//! the summarized run ([`summarized`]), the same run with only the tank
//! summary (`recant_core_model::tank_stream`), so its memory does not grow
//! with the run's length (#2137); App 2's EKF ([`crate::apps_auv_ekf`]),
//! millions of cycles a step, prices the counted run ([`counted`]), the
//! same run with no tank trace.

use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, CycleSnap, UnFetch};
use recant_core_model::tank::{self, TankTrace};
use recant_core_model::tank_stream::{TankPeak, TankSummary};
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

/// The forward run of one machine on the core, checked against the
/// emulator, with no tank trace.
#[derive(Clone, Debug)]
pub struct Counted {
    /// The forward run's events.
    pub events: Events,
    /// Its held bits.
    pub bits: Bits,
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
    let mut snaps = Vec::new();
    let (c, core) = checked(m, t, limit, |s| snaps.push(s.clone()))?;
    let run = CoreRun {
        trace: tank::analyze_snaps(&snaps, c.bits.core())?,
        events: c.events,
        bits: c.bits,
        lockstep: c.lockstep,
        burns: c.burns,
        erased: c.erased,
    };
    Ok((run, core))
}

/// [`forward`] with no tank trace: the run, and the core it ends in.
pub fn counted(m: Machine, t: Timing, limit: u64) -> Result<(Counted, Core), String> {
    checked(m, t, limit, |_| {})
}

/// [`forward`] with the tank summary in place of the tank trace, in memory
/// that does not grow with the run: the run, and its summary. The forward
/// run is traced twice on fresh cores, checked for its highest load
/// ([`TankPeak`]), then again for the rest.
pub fn summarized(m: Machine, t: Timing, limit: u64) -> Result<(Counted, TankSummary), String> {
    let hold = Bits::of(&t, m.regs.len(), &[0], m.prog.len()).core();
    let mut peak = TankPeak::new(hold)?;
    let (c, _) = checked(m.clone(), t, limit, |s| peak.push(s))?;
    if c.bits.core() != hold {
        return Err("the core's held bits change over the run".into());
    }
    let mut stream = peak.stream();
    Core::new(t, UnFetch::Carried, vec![m])
        .run_observed(limit, |_, _| {}, |s| stream.push(s))
        .map_err(|v| v.to_string())?;
    Ok((c, stream.finish()?))
}

/// `m` there and back in lockstep, then forward on a fresh core to its
/// `HALT`, each cycle to `on_cycle`.
fn checked(
    m: Machine,
    t: Timing,
    limit: u64,
    on_cycle: impl FnMut(&CycleSnap),
) -> Result<(Counted, Core), String> {
    let lock = there_and_back(t, UnFetch::Carried, vec![m.clone()], limit)?;
    let mut core = Core::new(t, UnFetch::Carried, vec![m.clone()]);
    let (mut regs, mut next) = (m.regs.clone(), step_pc(&m));
    let (mut burns, mut erased) = (0, 0);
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
        on_cycle,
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
    let c = Counted {
        events: core.events.clone(),
        bits: Bits::of(&t, m.regs.len(), &[core.threads[0].touched], m.prog.len()),
        lockstep: legs[0].retired + legs[1].retired,
        burns,
        erased,
    };
    Ok((c, core))
}
