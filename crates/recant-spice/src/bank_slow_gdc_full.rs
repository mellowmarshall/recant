use crate::asap7::{self, Flavor};
use crate::bank::{C_REF, Cx, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split};
use crate::bank_cosim_run::design as bank_design;
use crate::bank_even::with_traps;
use crate::bank_g3_pass2b::{reading, stepped};
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, State};
use crate::bank_slow_block::BLOCK;
use crate::bank_slow_block_seg::{State as NodeState, block_states};
use crate::bank_slow_gdc::DcController;
use crate::bank_slow_gdc_bench::{
    LAW, LOOP, RunSummary, Stimulus, SymtreeBench, TAIL_CYCLES, summarize,
};
use crate::bank_slow_gdc_deck::{
    CLOSED_STEPS, DI_MEAS, MEAS_CYCLES, MEAS_WINDOW, PHASE, SEG_BYTES, SYMTREE_SHARE, TRAP_CM,
    bank_states, ideal_rail_source, run_coupled_deck, solve_cycle0_tau, symtree_unit_chain,
};
use crate::bank_slow_run::Cycle;
use crate::bank_trace::Stage;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run as cr;
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_sweep::Bench as CellBench;
use crate::s2lal_tran::{Run, steered_threads};

const FULL_SEG_BYTES: u64 = 320 * 1024 * 1024;

#[doc = "Full 152-device, two-stage SymTree on one trapped BVD rail."]
pub struct FullBench {
    #[doc = "Cell, bank, replica scaling, measured DC conductance and equilibrium drive."]
    pub plant: SymtreeBench,
    #[doc = "Coupled-step conductance, S, measured with the harmonic companion steps."]
    pub g_fast: f64,
    #[doc = "RC time constant in cycles, inferred from the first-cycle DC step mean."]
    pub tau_dc_cyc0: f64,
    #[doc = "Number of internal block nodes saved and restored at each update."]
    pub block_nodes: usize,
    body: String,
    names: Vec<String>,
}

#[doc = "Measured closed-loop result, with cycle data retained for transient comparisons."]
pub struct FullRun {
    #[doc = "Tail, acquisition and restart metrics."]
    pub summary: RunSummary,
    #[doc = "Every measured cycle in order, including the acquisition transient."]
    pub cycles: Vec<Cycle>,
}

#[doc = "One live transient segment with its complete saved state."]
pub struct Segment {
    #[doc = "Measured harmonics, waveform error and comparator strobes per cycle."]
    pub cycles: Vec<Cycle>,
    #[doc = "Node voltages at the first transient point, V."]
    pub start: NodeState,
    #[doc = "Node voltages at the final transient point, V."]
    pub end: NodeState,
}

#[doc = "Maximum absolute voltage difference; rejects missing, reordered or non-finite state."]
pub fn state_jump(a: &NodeState, b: &NodeState) -> Result<f64, String> {
    if a.is_empty() || a.len() != b.len() {
        return Err("restart state length mismatch".into());
    }
    let mut max = 0.0_f64;
    for ((an, av), (bn, bv)) in a.iter().zip(b) {
        if an != bn || !av.is_finite() || !bv.is_finite() {
            return Err(format!("invalid restart state at {an}/{bn}"));
        }
        max = max.max((av - bv).abs());
    }
    Ok(max)
}

impl FullBench {
    #[doc = "Calibrate replica count and DC response with live full-chain transients."]
    pub fn load() -> Result<Self, String> {
        let cell = CellBench::load(&asap7::tools_dir(), Flavor::Sram)?;
        let version = std::process::Command::new(&cell.tools().ngspice)
            .arg("--version")
            .output()
            .map_err(|e| format!("ngspice version: {e}"))?;
        if !version.status.success()
            || !String::from_utf8_lossy(&version.stdout)
                .split_whitespace()
                .any(|word| word == "ngspice-45.2")
        {
            return Err("full-chain validation requires ngspice 45.2".into());
        }
        let timing = bc::timing(&px::PICKS[0]);
        let stage = Stage::of_data()?;
        let design = with_traps(&bank_design(0, &stage), TRAP_CM);
        let wr = wiring(Quantile::Median)?;
        let chain = symtree_unit_chain(4)?;
        let open = cr::deck(&chain, &cell.setup.pair, &timing, Some(&wr));
        let open: String = open
            .lines()
            .filter(|l| !l.starts_with("Vph0 ph0 0 "))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            + &ideal_rail_source(&design, &timing, 0.0);
        let run = Run {
            title: "full SymTree open-loop calibration",
            temp: cell.setup.temp,
            vdd: timing.vdd,
            tstop: 4.0 * timing.cycle(),
            tmax: timing.cycle() / CLOSED_STEPS as f64,
            saved: Some(&[]),
        };
        let cols = vec!["time".into(), "v(ph0)".into(), "i(vph0)".into()];
        let tab = crate::ngspice::sized(SEG_BYTES, || {
            steered_threads(cell.tools(), &run, 1, &open, ("", ""), &cols)
        })?
        .0;
        let mean_i = bc::mean_current(&bc::block_cycles(&tab, &timing, PHASE, 4)?);
        let c_block = (mean_i[1] / design.target(1)).im / design.w(1);
        if !c_block.is_finite() || c_block <= 0.0 {
            return Err(format!("invalid full-chain capacitance {c_block:e}"));
        }
        let replicas = (SYMTREE_SHARE * C_REF / c_block).round().max(1.0) as usize;
        let split = Split::sharing(&design, mean_i[1], stage.tau, replicas);
        let eq_drive = Drive::locked(&design, &split, &mean_i);
        let body = cr::deck(
            &symtree_unit_chain(LOOP.m)?,
            &cell.setup.pair,
            &timing,
            Some(&wr),
        );
        let blocks = block_states(&body);
        let mut names = bank_states(&design, split.rest.c > 0.0);
        names.extend(blocks.iter().cloned());
        let mut bench = Self {
            plant: SymtreeBench {
                cell,
                timing,
                stage,
                design,
                split,
                eq_drive,
                g_dc: 0.0,
            },
            g_fast: 0.0,
            tau_dc_cyc0: 0.0,
            block_nodes: blocks.len(),
            body,
            names,
        };
        let mut dc_step = bench.plant.eq_drive.clone();
        dc_step.dc += DI_MEAS;
        let coupled_step = stepped(&bench.plant.eq_drive, DI_MEAS);
        let legs = std::thread::scope(|s| {
            let jobs: Vec<_> = [&bench.plant.eq_drive, &dc_step, &coupled_step]
                .into_iter()
                .map(|drive| {
                    let b = &bench;
                    s.spawn(recant_meter::carry(move || {
                        b.segment(drive, 0.0, (MEAS_CYCLES, 0, CLOSED_STEPS), None)
                    }))
                })
                .collect();
            jobs.into_iter()
                .map(|h| h.join().expect("full-chain calibration worker"))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let average = |values: &[f64]| {
            values[MEAS_WINDOW.clone()].iter().sum::<f64>() / MEAS_WINDOW.len() as f64
        };
        let dc: Vec<Vec<f64>> = legs
            .iter()
            .map(|leg| leg.cycles.iter().map(|y| y.v[0].re).collect())
            .collect();
        let delta = average(&dc[1]) - average(&dc[0]);
        bench.plant.g_dc = DI_MEAS / delta;
        bench.tau_dc_cyc0 = solve_cycle0_tau((dc[1][0] - dc[0][0]) / delta);
        let zeros = vec![Cx::default(); ORDER + 1];
        let vl = |leg: &Segment| {
            leg.cycles
                .iter()
                .map(|y| reading(&bench.plant.design, &y.v, &zeros).v_l())
                .collect::<Vec<_>>()
        };
        bench.g_fast = DI_MEAS / (average(&vl(&legs[2])) - average(&vl(&legs[0])));
        bench.plant.eq_drive.dc -=
            bench.plant.g_dc * (average(&dc[0]) - 0.5 * bench.plant.design.pick.vdd);
        if !bench.plant.g_dc.is_finite() || bench.plant.g_dc <= 0.0 {
            return Err("non-positive full-chain DC conductance".into());
        }
        Ok(bench)
    }

    #[doc = "Run a live segment with all block nodes kept; starts must align with the four-cycle data period."]
    pub fn segment(
        &self,
        drive: &Drive,
        drift: f64,
        (len, first, steps): (usize, usize, usize),
        init: Option<(&[(String, f64)], f64)>,
    ) -> Result<Segment, String> {
        if len == 0 || steps == 0 || !first.is_multiple_of(4) {
            return Err("full-chain segment must start on its four-cycle data period".into());
        }
        if let Some((state, _)) = init
            && !state.is_empty()
            && (state.len() != self.names.len()
                || state
                    .iter()
                    .zip(&self.names)
                    .any(|((n, v), want)| n != want || !v.is_finite()))
        {
            return Err("full-chain restart is missing or has invalid internal nodes".into());
        }
        let p = &self.plant;
        let generated;
        let body = if len == LOOP.m {
            &self.body
        } else {
            generated = cr::deck(
                &symtree_unit_chain(len)?,
                &p.cell.setup.pair,
                &p.timing,
                Some(&wiring(Quantile::Median)?),
            );
            &generated
        };
        let bytes =
            FULL_SEG_BYTES * len.div_ceil(LOOP.m) as u64 * steps.div_ceil(CLOSED_STEPS) as u64;
        let (cycles, start, end) = crate::ngspice::sized(bytes, || {
            run_coupled_deck(
                &p.cell,
                &p.design,
                &p.timing,
                body,
                &p.split,
                drive,
                drift,
                (len, first, init, true, steps),
            )
        })?;
        for state in [&start, &end] {
            if state.len() != self.names.len()
                || state
                    .iter()
                    .zip(&self.names)
                    .any(|((n, v), want)| n != want || !v.is_finite())
            {
                return Err("full-chain segment did not preserve all internal nodes".into());
            }
        }
        Ok(Segment { cycles, start, end })
    }

    #[doc = "Run 32-cycle updates with full state continuity and a 128-cycle tail; report completed cycles, first hold and segment mean DC offset through progress."]
    pub fn run_closed_loop(
        &self,
        ctl: DcController,
        stim: Stimulus,
        (cycles, seed, steps): (usize, u64, usize),
        mut progress: impl FnMut(usize, Option<usize>, f64),
    ) -> Result<FullRun, String> {
        if !cycles.is_multiple_of(LOOP.m) || cycles < TAIL_CYCLES || stim.capacitive {
            return Err("full-chain loop requires at least 128 cycles, in 32-cycle segments, with the block connected".into());
        }
        let p = &self.plant;
        let d = &p.design;
        let deltas = ctl.steps(&LOOP, &LAW, d, p.stage.tau, &BLOCK);
        let mut drive = p.eq_drive.clone();
        drive.dc += p.g_dc * stim.dv0_init;
        let mut controller = State::new(&drive);
        let mut sched = Stepper::new(guarded_for(d));
        let mut acc = Acc::default();
        let mut state: Option<NodeState> = None;
        let mut all = Vec::with_capacity(cycles);
        let mut max_jump = 0.0_f64;
        for first in (0..cycles).step_by(LOOP.m) {
            let init = match &state {
                Some(prev) => Some((prev.as_slice(), 0.0)),
                None if stim.dv0_init != 0.0 => Some((&[][..], stim.dv0_init)),
                None => None,
            };
            let segment = self.segment(&drive, stim.i_drift, (LOOP.m, first, steps), init)?;
            if let Some(prev) = &state {
                max_jump = max_jump.max(state_jump(prev, &segment.start)?);
            }
            for (i, y) in segment.cycles.iter().enumerate() {
                let n = first + i;
                for (j, v) in y.strobed.iter().enumerate() {
                    let decision = LOOP.decide(d, seed, n, j, *v);
                    LOOP.count(d, &mut acc, n, j, decision);
                }
                if (n + 1) % LOOP.m == 0 {
                    let step = sched.at(n, &acc, &deltas);
                    drive = ctl.update_by(d, &LOOP, &mut controller, &acc, &step);
                    acc = Acc::default();
                }
            }
            all.extend(segment.cycles);
            state = Some(segment.end);
            let dc = all[first..]
                .iter()
                .map(|y| y.v[0].re - 0.5 * d.pick.vdd)
                .sum::<f64>()
                / LOOP.m as f64;
            progress(first + LOOP.m, sched.held, dc);
        }
        Ok(FullRun {
            summary: summarize(d, &all, sched.held, max_jump),
            cycles: all,
        })
    }
}

#[cfg(test)]
#[path = "bank_slow_gdc_full_tests.rs"]
mod tests;
