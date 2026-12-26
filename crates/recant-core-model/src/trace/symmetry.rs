//! Two checked legs, with an independent emulator and a continuous tank.

use recant_emu::machine::{Dir, PEAK, Trap};

use super::{Trace, TraceCollector, TraceConfig};
use crate::energy::{Gating, Hold, Ledger};
use crate::events::{Bits, Events};
use crate::lockstep::{Leg, Reference};
use crate::mem::Port;
use crate::pipeline::Core;
use crate::tank::core_bits;

/// Aggregate cycle telemetry collected across both legs in constant memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SymmetryTelemetry {
    pub stall_cycles: u64,
    pub pair_blocked_cycles: u64,
    pub peak_parked_regs: usize,
}

/// A drained run. Counts and prices include the omitted suffix.
#[derive(Clone, Debug, PartialEq)]
pub struct LegTrace {
    /// Per-thread retirement count and architectural stop.
    pub threads: Vec<Leg>,
    /// Full pipeline event counts for this direction alone.
    pub events: Events,
    /// Active passes with idle released contexts stopped, both wire ends.
    pub ledger: Ledger,
    /// Cycle detail and absolute tank balances.
    pub trace: Trace,
}

/// Reverse minus forward. Fetch lookahead, the HALT decode, slot alignment
/// and the charge already present on reversal need not be symmetrical.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    /// Difference of restated core joules, median wire.
    pub core_j: f64,
    /// Difference of gross inputs, aJ.
    pub input_aj: i128,
    /// Difference of recovered energy, aJ.
    pub recovered_aj: i128,
    /// Difference of losses, aJ.
    pub dissipated_aj: i128,
}

/// A complete, reversible execution.
#[derive(Clone, Debug, PartialEq)]
pub struct Symmetry {
    /// DIR forward, up to HALT.
    pub forward: LegTrace,
    /// DIR backward, back to the original PC.
    pub reverse: LegTrace,
    /// Verified energy comparison, including the effect of the turn.
    pub difference: Comparison,
}

pub(crate) fn drained(core: &Core) -> Result<(), String> {
    if core.fetch.is_some()
        || core.fetch2.is_some()
        || core.stages.iter().chain(&core.lane2).any(Option::is_some)
        || core.threads.iter().any(|t| {
            t.in_flight != 0
                || !t.resolved
                || t.pending.iter().any(|&n| n != 0)
                || t.port != Port::default()
        })
    {
        return Err(format!("pipeline not drained at cycle {}", core.cycle));
    }
    Ok(())
}

fn run(
    core: &mut Core,
    reference: &mut Reference,
    limit: u64,
    config: TraceConfig,
    leg: usize,
    telemetry: &mut SymmetryTelemetry,
) -> Result<LegTrace, String> {
    core.events = Events::default();
    let mut collector = TraceCollector::new(core, config, reference.balance())?;
    let stats = reference.run_leg(core, limit, leg, |view, tank| {
        let cycle = view.snap.cycle;
        let slot = (cycle % view.core.timing.threads as u64) as usize;
        if view
            .core
            .threads
            .get(slot)
            .is_some_and(|t| t.runnable() && !t.ready_at(cycle))
        {
            telemetry.stall_cycles += 1;
        }
        if view.pair_blocked {
            telemetry.pair_blocked_cycles += 1;
        }
        let parked_peak = view
            .core
            .threads
            .iter()
            .flat_map(|t| &t.m.park)
            .filter(|&&f| f == PEAK)
            .count();
        telemetry.peak_parked_regs = telemetry.peak_parked_regs.max(parked_peak);
        collector.push(view, tank);
    })?;
    drained(core)?;
    let e = &core.events;
    if e.retired != stats.threads.iter().map(|s| s.retired).sum()
        || e.passes != stats.classes
        || e.mem_accesses + e.rom_reads != stats.mem
    {
        return Err(format!(
            "leg {leg}: pipeline event counts differ from retirement"
        ));
    }
    let p = collector.prices;
    let ledger = Ledger::of(
        e,
        &core_bits(core),
        p,
        p.etas()[0],
        Gating::Ideal,
        Hold::Stopped,
    );
    let trace = collector.finish(core);
    Ok(LegTrace {
        threads: stats.threads,
        events: std::mem::take(&mut core.events),
        trace,
        ledger,
    })
}

fn compare(f: &LegTrace, b: &LegTrace) -> Result<Comparison, String> {
    if f.events.passes != b.events.passes
        || f.ledger.datapath != b.ledger.datapath
        || f.ledger.memory != b.ledger.memory
        || f.ledger.rom_reads != b.ledger.rom_reads
    {
        return Err("reversible work differs between direction ledgers".into());
    }
    let (start, turn, end) = (f.trace.opening, f.trace.closing, b.trace.closing);
    if turn != b.trace.opening || start.burns != end.burns {
        return Err("discontinuous tank or irreversible burn".into());
    }
    let delta = |a: u128, m: u128, z: u128| -> Result<i128, String> {
        let leg = |x, y: u128| {
            i128::try_from(y.checked_sub(x).ok_or("tank counter decreased")?)
                .map_err(|_| "tank difference out of range")
        };
        Ok(leg(m, z)? - leg(a, m)?)
    };
    let difference = Comparison {
        core_j: b.ledger.core_restated().0 - f.ledger.core_restated().0,
        input_aj: delta(start.input_aj, turn.input_aj, end.input_aj)?,
        recovered_aj: delta(start.recovered_aj, turn.recovered_aj, end.recovered_aj)?,
        dissipated_aj: delta(start.dissipated_aj, turn.dissipated_aj, end.dissipated_aj)?,
    };
    let storage =
        i128::from(end.stored_aj) - 2 * i128::from(turn.stored_aj) + i128::from(start.stored_aj);
    if difference.input_aj - difference.recovered_aj - difference.dissipated_aj != storage {
        return Err("leg differences do not conserve tank energy".into());
    }
    Ok(difference)
}

/// Check every retirement and both stops against the emulator. A complete
/// forward run must reach HALT. Reverse must stop just before the entry
/// (PC underflow or a HALT sentinel). DIR alone is deliberately inverted.
/// The core's issue policy, launch offsets and ROM are preserved.
pub fn verify_forward_reverse_symmetry(
    core: Core,
    limit: u64,
    config: TraceConfig,
) -> Result<Symmetry, String> {
    verify_forward_reverse_with_telemetry(core, limit, config).map(|(sym, _, _)| sym)
}

pub(crate) fn verify_forward_reverse_with_telemetry(
    mut core: Core,
    limit: u64,
    config: TraceConfig,
) -> Result<(Symmetry, SymmetryTelemetry, Bits), String> {
    drained(&core)?;
    if core.threads.is_empty()
        || core
            .threads
            .iter()
            .any(|t| t.m.dir != Dir::Forward || t.stop.is_some())
    {
        return Err("expected runnable forward machines".into());
    }
    let initial: Vec<_> = core.threads.iter().map(|t| t.m.clone()).collect();
    let mut reference = Reference::new(&core)?;
    let mut telemetry = SymmetryTelemetry::default();
    let forward = run(&mut core, &mut reference, limit, config, 0, &mut telemetry)?;
    for (t, leg) in forward.threads.iter().enumerate() {
        if leg.trap != Some(Trap::THalt) {
            return Err(format!(
                "thread {t}: expected forward HALT, got {:?}",
                leg.trap
            ));
        }
    }
    reference.reverse(&mut core)?;
    let reverse = run(&mut core, &mut reference, limit, config, 1, &mut telemetry)?;
    for (t, mut expected) in initial.into_iter().enumerate() {
        let (a, b) = (forward.threads[t], reverse.threads[t]);
        if a.retired != b.retired {
            return Err(format!(
                "thread {t}: retired {} forward and {} backward",
                a.retired, b.retired
            ));
        }
        if !matches!(b.trap, Some(Trap::TPc | Trap::THalt)) {
            return Err(format!("thread {t}: unexpected reverse stop {:?}", b.trap));
        }
        expected.dir = Dir::Backward;
        if core.threads[t].m != expected {
            return Err(format!(
                "thread {t}: reverse did not restore the initial machine"
            ));
        }
    }
    let bits = core_bits(&core);
    let difference = compare(&forward, &reverse)?;
    Ok((
        Symmetry {
            forward,
            reverse,
            difference,
        },
        telemetry,
        bits,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::UnFetch;
    use crate::timing::Timing;
    use recant_emu::asm::assemble;

    fn pipeline() -> Core {
        let m = assemble("ADDI r1, 3\nPARK r1\nHALT").unwrap().machine;
        Core::new(Timing::at(10e6).unwrap(), UnFetch::Carried, vec![m])
    }

    #[test]
    fn pending_writes_prevent_a_direction_change_even_with_empty_latches() {
        let mut core = pipeline();
        core.threads[0].pending[1] = 1;
        let err = verify_forward_reverse_symmetry(core, 100, TraceConfig::default()).unwrap_err();
        assert!(err.contains("not drained"), "{err}");
    }

    #[test]
    fn ledger_work_and_charge_at_the_turn_are_checked_separately() {
        let result =
            verify_forward_reverse_symmetry(pipeline(), 100, TraceConfig::default()).unwrap();
        let forward = result.forward;
        let mut reverse = result.reverse;
        let saved = reverse.ledger;
        reverse.ledger.datapath.0 = 0.0;
        assert!(compare(&forward, &reverse).unwrap_err().contains("ledgers"));
        reverse.ledger = saved;
        reverse.trace.opening.stored_aj += 1;
        assert!(
            compare(&forward, &reverse)
                .unwrap_err()
                .contains("discontinuous")
        );
        reverse.trace.opening = forward.trace.closing;
        reverse.trace.closing.recovered_aj += 1;
        assert!(
            compare(&forward, &reverse)
                .unwrap_err()
                .contains("conserve")
        );
    }
}
