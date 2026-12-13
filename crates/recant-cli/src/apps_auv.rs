//! App 2, `auv_drone_kalman_pid` (#46, slice 1): the energy of one control
//! tick of an AUV or drone on Recant-Core (#36). One tick is Baseline A's
//! control pair: one `ekf_q16::EkfQ16` step (`predict`, the scorecard's
//! `ekf_q16` entry, then `update`) and one `pid::PidQ15::step`.
//!
//! **The lift.** Each tick tries the lifter (`recant-lift`, RV32IM IR of
//! `recant-workloads`) on every entry. `PidQ15::step` lifts whole; both
//! EKF entries are refused, and [`Tick::ekf`] keeps the lifter's own
//! reason, read at run time. An EKF entry that lifts is an error: it must
//! then be priced from the lift here.
//!
//! **The EKF.** The same 4-state filter runs on Recant-Core as the Recant
//! source `std/ekf_q16.rc` (#2022): the first of Baseline A's
//! [`EKF_STEPS`] steps, bit-exact with the native step
//! ([`crate::apps_auv_ekf`]). One tick's EKF energy is that step's forward
//! [`Ledger::of`]; Baseline A's run of [`EKF_STEPS`] steps is that step
//! times [`EKF_STEPS`], scaled, not run [I].
//!
//! **The run.** The lifted `step` runs on the core model once per sample
//! of Baseline A's 32-sample closed loop (`crate::scorecard_entry_pid`),
//! the controller state chained from each call into the next. Each call
//! runs in lockstep with the emulator forward and backward
//! (`recant_core_model::lockstep`), its `u[n]` and state must be the
//! native `PidQ15::step`'s, and its backward run from the forward end must
//! give back its start store; [`run`] refuses any other result.
//!
//! **Ledger.** One tick's energy is the mean over the samples of the
//! forward runs' [`Ledger::of`] (clocked; all N contexts held, or idle
//! contexts stopped, #301) at every stage-2 pick and η: the core figure
//! and the restated core (#410, the front end priced [I]). Baseline A is
//! `ekf_q16` / [`EKF_STEPS`] + `pid` / 32 from `baseline_a.tsv`; the PID
//! ratio is against the `pid` part, whose row runs the plant and harness
//! too [I], and the EKF ratio against the `ekf_q16` part. Every row carries
//! its set's label: CALIBRATED at 10 MHz, UNCALIBRATED at 1 MHz (#23's gate
//! state at each pick).
//!
//! **Continuous vs burst.** The tick's tank at [`TICK_HZ`] [I] is
//! [`crate::apps_auv_tank`], from the core model's own tank traces.

use std::fmt::Write;

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::pipeline::Core;
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Machine};
use recant_energy::calibrate::Pair;
use recant_mir::wf;

use crate::apps_auv_ekf::{self, EkfStep};
use crate::apps_auv_tank::{self, TickTank};
use crate::core_lockstep::{self, CoreRun};
use crate::scorecard_entry_pid::{self as pid, PID_SAMPLES, PidClosedLoop};
use crate::scorecard_spec::{
    BEACHHEAD, EntryProfileSpec, EntryTarget, WorkloadSpec, concise_reason,
};

/// The control tick rate, Hz [I]: a typical AUV navigation loop.
pub const TICK_HZ: f64 = 100.0;

/// The EKF steps of Baseline A's `ekf_q16` run (a test pins it to the
/// firmware's `EKF_STEPS`).
pub const EKF_STEPS: usize = 8;

/// `EkfQ16::update`, the EKF entry a tick calls after `predict` (the
/// scorecard's `ekf_q16` entry).
const EKF_UPDATE: EntryTarget = EntryTarget::Method(
    "recant_workloads::ekf_q16::EkfQ16::update",
    "7ekf_q16",
    "6EkfQ16",
    "6update",
);

/// The hold modes of the ledger: its name, and how contexts are held.
pub const MODES: [(&str, Hold); 2] = [
    ("as run (clocked, all N)", Hold::All),
    ("idle stopped (#301)", Hold::Stopped),
];

/// The work of a tick that is not priced on Recant-Core [I].
pub const NOT_PRICED: &str = "the lifter refuses `EkfQ16::predict` and `EkfQ16::update` (reasons below), so the EKF is priced as the Recant source `std/ekf_q16.rc`, bit-exact with them, not as their lift [I]; only the first of Baseline A's EKF steps runs on the core, and the run's figure is that step × the steps, scaled [I]; the EKF's tank and its schedule not priced [I] (one step takes more core cycles than a tick period at either pick); the scope of a 6-DOF navigation EKF not priced [I]; Baseline A's `pid` row runs the first-order plant and the harness around `PidQ15::step`, an upper bound on the step alone [I]; the controller's I/O and the sensor reads not priced [I]";

/// The step limit of each leg of a run.
const LIMIT: u64 = 200_000;

/// An entry the lifter refuses.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    /// The entry.
    pub entry: &'static str,
    /// The lifter's reason, in one line.
    pub reason: String,
}

/// One `PidQ15::step` call on the core model.
#[derive(Clone, Debug)]
pub struct Step {
    /// The call's run on the core.
    pub core: CoreRun,
    /// The call's setpoint and measurement.
    pub input: (i16, i16),
    /// The control output `u[n]`.
    pub u: i16,
}

/// One control tick's runs, every one checked (module docs).
#[derive(Clone, Debug)]
pub struct Tick {
    /// The EKF entries and the lifter's reasons.
    pub ekf: Vec<Refused>,
    /// The core's shape.
    pub timing: Timing,
    /// The controller's gains Kp, Ki, Kd (Q16.16) and output range (Q15).
    pub config: ([i32; 3], (i16, i16)),
    /// The PID calls, one per sample.
    pub steps: Vec<Step>,
    /// The first EKF step of Baseline A's run, on the core.
    pub ekf_step: EkfStep,
    /// The integrator after the last sample.
    pub integ: i64,
}

/// One tick at one pick, η and hold mode.
#[derive(Clone, Debug, PartialEq)]
pub struct TickRow {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The hold mode's name.
    pub mode: &'static str,
    /// The η.
    pub eta: f64,
    /// The PID step's core figure per tick, J (low..high).
    pub core: Pair,
    /// Its restated core, J (low..high).
    pub restated: Pair,
    /// Baseline A's `pid` per tick, J.
    pub pid_a: f64,
    /// Baseline A's `ekf_q16` per tick, J.
    pub ekf_a: f64,
    /// The EKF step's core figure per tick, J (low..high).
    pub ekf_core: Pair,
    /// Its restated core, J (low..high).
    pub ekf_restated: Pair,
}

impl TickRow {
    /// The core figure and the restated core over Baseline A's `pid`.
    pub fn ratios(&self) -> (Pair, Pair) {
        let r = |x: Pair| (x.0 / self.pid_a, x.1 / self.pid_a);
        (r(self.core), r(self.restated))
    }

    /// The EKF's core figure and restated core over Baseline A's `ekf_q16`
    /// per tick.
    pub fn ekf_ratios(&self) -> (Pair, Pair) {
        let r = |x: Pair| (x.0 / self.ekf_a, x.1 / self.ekf_a);
        (r(self.ekf_core), r(self.ekf_restated))
    }
}

/// `x` scaled, as `low..high`.
pub(crate) fn pair(x: Pair, scale: f64, prec: usize) -> String {
    format!("{:.prec$}..{:.prec$}", x.0 * scale, x.1 * scale)
}

/// The beachhead workload `name`.
fn workload(name: &str) -> Result<&'static WorkloadSpec, String> {
    BEACHHEAD
        .iter()
        .find(|w| w.name == name)
        .ok_or_else(|| format!("no {name} workload"))
}

/// The EKF entries of one tick, in call order.
fn ekf_entries() -> Result<[EntryTarget; 2], String> {
    Ok([workload("ekf_q16")?.entry, EKF_UPDATE])
}

/// The closed loop of Baseline A's `pid` workload and its entry.
fn pid_spec() -> Result<(&'static PidClosedLoop, EntryTarget), String> {
    let w = workload("pid")?;
    match w.entry_profile.as_ref().map(|c| &c.profile) {
        Some(EntryProfileSpec::PidClosedLoop(pc)) => Ok((pc, w.entry)),
        _ => Err("pid: no closed-loop entry profile".into()),
    }
}

/// Run the machine of `store` (`run` from its loaded machine, at most
/// `limit` instructions a leg), then run back from the end. The run and
/// the forward run's end store; a backward run that does not give back
/// `store` is refused.
pub(crate) fn on_core<R>(
    c: &recant_backend::Compiled,
    store: &[u32],
    limit: u64,
    run: impl FnOnce(Machine) -> Result<(R, Core), String>,
) -> Result<(R, Vec<u32>), String> {
    let m = c.try_load(store, Dir::Forward).map_err(|e| e.to_string())?;
    let (r, mut core) = run(m)?;
    let end = c.store(core.outcome(0).machine());
    core.set_dir(0, Dir::Backward).map_err(|v| v.to_string())?;
    core.run(limit, |_, _| {}).map_err(|v| v.to_string())?;
    let back = core.outcome(0);
    if back.trap().is_none() || c.store(back.machine()) != store {
        return Err("the backward run does not give back the start store".into());
    }
    Ok((r, end))
}

/// Every sample of `pc`'s closed loop through the lifted `l` (entry
/// `name`) on the core of shape `t` (module docs).
fn pid_steps(
    name: &str,
    pc: &PidClosedLoop,
    l: &recant_lift::Lifted,
    t: Timing,
) -> Result<(Vec<Step>, i64), String> {
    let mem_at = pid::layout(name, l)?;
    let w = l.memory.as_ref().ok_or("no data memory")?;
    let u_at = w
        .var(l, l.outputs[0])
        .ok_or_else(|| format!("whole entry `{name}`: the result word dropped"))?;
    let k = crate::profile_lifted::entry_contract(l).map_err(|e| format!("{name}: {e:?}"))?;
    let checked = wf::check(&w.module).map_err(|e| format!("{name}: {e:?}"))?;
    let c = recant_backend::compile_mem_under(&checked, w.msize(), &k)
        .map_err(|e| format!("{name}: {e}"))?;
    let (mut mem, mut y, mut steps) = (pid::initial_mem(pc), 0i16, Vec::new());
    for (n, &want) in pc.outputs.iter().enumerate() {
        let what = format!("at sample {n}");
        let r = pc.setpoint(n);
        let mut given = vec![pid::half(r), pid::half(y)];
        given.extend(mem);
        let store = crate::profile_lifted::lifted_store(l, name, Some(&given))
            .map_err(|e| format!("{name} {what}: {e:?}"))?;
        let (run, end) = on_core(&c, &store, LIMIT, |m| core_lockstep::forward(m, t, LIMIT))
            .map_err(|e| format!("whole entry `{name}` {what}: {e}"))?;
        let mut step = Step {
            core: run,
            input: (0, 0),
            u: 0,
        };
        let next: [u32; 16] = end
            .get(mem_at..mem_at + 16)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| format!("whole entry `{name}` {what}: no state"))?;
        let u_word = *end.get(u_at).ok_or("no result word")?;
        pid::check_step(name, &what, (want, y), &mem, (u_word, &next))?;
        (step.input, step.u) = ((r, y), u_word as u16 as i16);
        y = pc.plant(step.u, y);
        mem = next;
        steps.push(step);
    }
    Ok((steps, pid::check_integ(name, pc, &mem)?))
}

/// One control tick from `ir`, `recant-workloads`' RV32IM LLVM IR, on the
/// core of shape `t` (module docs).
pub fn run(ir: &str, t: Timing) -> Result<Tick, String> {
    let gated = recant_lift::gate(ir).map_err(|(n, e)| format!("IR line {n}: {e}"))?;
    let mut ekf = Vec::new();
    for e in ekf_entries()? {
        let sym = e
            .resolve(ir)
            .ok_or_else(|| format!("{}: not in the IR", e.display()))?;
        match recant_lift::lift_gated(&gated, &sym) {
            Ok(_) => return Err(format!("{} lifts: price it (#46)", e.display())),
            Err(why) => ekf.push(Refused {
                entry: e.display(),
                reason: concise_reason(&why.to_string()),
            }),
        }
    }
    let (pc, entry) = pid_spec()?;
    let name = entry.display();
    let sym = entry
        .resolve(ir)
        .ok_or_else(|| format!("{name}: not in the IR"))?;
    let l = recant_lift::lift_gated(&gated, &sym).map_err(|e| format!("{name}: {e}"))?;
    let (steps, integ) = pid_steps(name, pc, &l, t)?;
    Ok(Tick {
        ekf,
        timing: t,
        config: (pc.gains_q16, pc.output),
        steps,
        ekf_step: apps_auv_ekf::run(t)?,
        integ,
    })
}

/// The core figure and restated core of `runs` at `p`, `eta`, `hold`: the
/// mean of their forward runs' ledgers.
fn mean_ledger(runs: &[(&Events, &Bits)], p: &Prices, eta: f64, hold: Hold) -> (Pair, Pair) {
    let n = runs.len() as f64;
    let (mut core, mut restated) = ((0.0, 0.0), (0.0, 0.0));
    for (e, b) in runs {
        let l = Ledger::of(e, b, p, eta, Gating::Clocked, hold);
        let (c, r) = (l.core(), l.core_restated());
        core = (core.0 + c.0 / n, core.1 + c.1 / n);
        restated = (restated.0 + r.0 / n, restated.1 + r.1 / n);
    }
    (core, restated)
}

impl Tick {
    /// The PID step's core figure and restated core per tick at `p`,
    /// `eta`, `hold`: the mean over the samples.
    pub fn ledger(&self, p: &Prices, eta: f64, hold: Hold) -> (Pair, Pair) {
        let runs: Vec<_> = self
            .steps
            .iter()
            .map(|s| (&s.core.events, &s.core.bits))
            .collect();
        mean_ledger(&runs, p, eta, hold)
    }

    /// Core cycles and instructions retired per tick (the sample mean).
    pub fn per_tick(&self) -> (f64, f64) {
        let n = self.steps.len() as f64;
        let sum = |f: fn(&Events) -> u64| self.steps.iter().map(|s| f(&s.core.events)).sum::<u64>();
        (sum(|e| e.cycles) as f64 / n, sum(|e| e.retired) as f64 / n)
    }

    /// The EKF step's core figure and restated core per tick at `p`,
    /// `eta`, `hold`.
    pub fn ekf_ledger(&self, p: &Prices, eta: f64, hold: Hold) -> (Pair, Pair) {
        let c = &self.ekf_step.core;
        mean_ledger(&[(&c.events, &c.bits)], p, eta, hold)
    }
}

/// Baseline A per tick, J: `pid` / 32 and `ekf_q16` / [`EKF_STEPS`].
pub fn baseline(t: &Tables) -> Result<(f64, f64), String> {
    let pid = Baseline::of(t, "pid")?.energy / PID_SAMPLES as f64;
    let ekf = Baseline::of(t, "ekf_q16")?.energy / EKF_STEPS as f64;
    Ok((pid, ekf))
}

/// The tick rows: every pick of `prices`, every [`MODES`] mode, every η.
pub fn rows(tick: &Tick, t: &Tables, prices: &[Prices]) -> Result<Vec<TickRow>, String> {
    let (pid_a, ekf_a) = baseline(t)?;
    let mut out = Vec::new();
    for p in prices {
        if Timing::at(p.hz)? != tick.timing {
            return Err(format!("{}: another core shape", p.name));
        }
        for (mode, hold) in MODES {
            for &eta in p.etas() {
                let (core, restated) = tick.ledger(p, eta, hold);
                let (ekf_core, ekf_restated) = tick.ekf_ledger(p, eta, hold);
                out.push(TickRow {
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    core,
                    restated,
                    pid_a,
                    ekf_a,
                    ekf_core,
                    ekf_restated,
                });
            }
        }
    }
    Ok(out)
}

/// App 2's markdown section: the lift, the ledger table per set, then the
/// tank.
pub fn markdown(tick: &Tick, rows: &[TickRow], tank: &[TickTank]) -> String {
    let (cycles, retired) = tick.per_tick();
    let ekf = &tick.ekf_step.core;
    let ekf_cycles = ekf.events.cycles;
    let run_cycles = ekf_cycles * EKF_STEPS as u64;
    let lock: u64 = tick.steps.iter().map(|s| s.core.lockstep).sum();
    let mut s = format!(
        "## App 2: auv_drone_kalman_pid (#46)\n\nOne control tick = one `EkfQ16` step (`predict` + `update`) and one `PidQ15::step`. On Recant-Core: the lifted `PidQ15::step` on Baseline A's {}-sample closed loop, each call bit-exact with the native step and run in lockstep with the emulator there and back ({lock} instructions compared), and run back to its start store; {cycles:.1} core cycles and {retired:.1} instructions per tick. The EKF step as `std/ekf_q16.rc` (#2022) on the first of Baseline A's {EKF_STEPS} steps, bit-exact with the native `EkfQ16` step, run in lockstep there and back ({} instructions compared) and back to its start store, zero erasure; {ekf_cycles} core cycles and {} instructions per step. Baseline A's {EKF_STEPS}-step run on Recant-Core is that step × {EKF_STEPS}, scaled, not run [I]: {run_cycles} core cycles. Energy per tick = the mean of the forward runs' ledger (clocked) at every η of the set. Baseline A per tick = `ekf_q16` / {EKF_STEPS} + `pid` / {PID_SAMPLES}; ratio = Recant-Core's PID step over Baseline A's `pid` part; EKF ratio = Recant-Core's EKF step over Baseline A's `ekf_q16` part. Not priced: {NOT_PRICED}.\n\n| EKF entry | Lift |\n|---|---|\n",
        tick.steps.len(),
        ekf.lockstep,
        ekf.events.retired
    );
    for e in &tick.ekf {
        let _ = writeln!(s, "| `{}` | refused: {} |", e.entry, e.reason);
    }
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Hold | η | PID step core (pJ) | PID step restated (pJ) | Baseline A `pid` / {PID_SAMPLES} (pJ) [I] | Ratio core | Ratio restated | EKF step core (nJ) | EKF step restated (nJ) | EKF run core, step × {EKF_STEPS}, scaled [I] (nJ) | Baseline A `ekf_q16` / {EKF_STEPS} (nJ) | EKF ratio core | EKF ratio restated | Baseline A tick (nJ) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|",
                r.set, r.label
            );
        }
        let (rc, rr) = r.ratios();
        let (ec, er) = r.ekf_ratios();
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {:.3} | {} | {} | {} | {} | {} | {:.3} | {} | {} | {:.3} |",
            r.mode,
            r.eta,
            pair(r.core, 1e12, 3),
            pair(r.restated, 1e12, 3),
            r.pid_a * 1e12,
            pair(rc, 1.0, 4),
            pair(rr, 1.0, 4),
            pair(r.ekf_core, 1e9, 3),
            pair(r.ekf_restated, 1e9, 3),
            pair(r.ekf_core, 1e9 * EKF_STEPS as f64, 3),
            r.ekf_a * 1e9,
            pair(ec, 1.0, 4),
            pair(er, 1.0, 4),
            (r.ekf_a + r.pid_a) * 1e9
        );
    }
    apps_auv_tank::section(&mut s, tank);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ekf_steps_and_entries_match_the_firmware_and_the_scorecard() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/control.rs");
        for line in [
            "pub const EKF_STEPS: usize = 8;",
            "for _ in 0..EKF_STEPS {",
            "ekf.predict(&m).expect(\"EKF prediction\");",
            "ekf.update(&m, &z).expect(\"EKF update\");",
            "pub const EKF_TRUTH: [i32; 4] = [20 << 16, 10 << 16, 1 << 16, -(1 << 15)];",
            "pub const EKF_PRIOR: [i32; 4] = [18 << 16, 12 << 16, 0, 0];",
            "pub const EKF_PRIOR_VAR: [i64; 4] = [4 << 32, 4 << 32, 1 << 32, 1 << 32];",
            "let qn = ONE_Q32 / 100;",
            "r: q32(&[&[ONE_Q32 / 4, 0], &[0, ONE_Q32 / 10_000]]),",
            "beacon: [0, 0],",
            "&[ONE, 0, ONE, 0],",
            "truth[0] += truth[2];",
            "let z = vector(truth[0] - m.beacon[0], truth[1] - m.beacon[1]);",
        ] {
            assert!(
                firmware.contains(line),
                "Baseline A ekf_q16 drifted: {line}"
            );
        }
        assert_eq!(EKF_STEPS, 8);
        let [predict, update] = ekf_entries().expect("the EKF entries");
        assert_eq!(
            predict.display(),
            "recant_workloads::ekf_q16::EkfQ16::predict"
        );
        assert_eq!(
            update.display(),
            "recant_workloads::ekf_q16::EkfQ16::update"
        );
        assert!(pid_spec().is_ok());
    }
}
