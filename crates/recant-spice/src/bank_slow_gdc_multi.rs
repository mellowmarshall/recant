use crate::bank::Design;
use crate::bank_cosim::{Drive, Split};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, State};
use crate::bank_slow_block::BLOCK;
use crate::bank_slow_block_seg::{State as NodeState, prints, read_prints, restart};
use crate::bank_slow_gdc::DcController;
use crate::bank_slow_gdc_bench::{LAW, LOOP, RunSummary, TAIL_CYCLES, summarize};
use crate::bank_slow_gdc_deck::CLOSED_STEPS;
use crate::bank_slow_gdc_full::state_jump;
use crate::bank_slow_gdc_multi_deck::{PHASES, chain, extract_cycles, shift_ic};
use crate::bank_slow_run::Cycle;
use crate::bank_trace::Stage;
use crate::clocks::Timing;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run as cr;
use crate::lal2_wire::Quantile;
use crate::s2lal_sweep::Bench as CellBench;
use crate::s2lal_tran::{Run, col, steered_threads};

#[doc = "Admission per 32-cycle, 2048-step four-rail segment, bytes."]
pub const MULTI_SEG_BYTES: u64 = 512 << 20;

#[doc = "Four coupled trapped banks with one symmetric forward and reverse stage per rail."]
pub struct MultiBench {
    #[doc = "Live SRAM device setup."]
    pub cell: CellBench,
    #[doc = "Common clock timing."]
    pub timing: Timing,
    #[doc = "Measured cell time constant."]
    pub stage: Stage,
    #[doc = "Trapped bank design shared by all rails."]
    pub design: Design,
    #[doc = "Per-rail load splits in phase order 0, 2, 4, 6."]
    pub splits: [Split; 4],
    #[doc = "Calibrated per-rail equilibrium drives."]
    pub eq: [Drive; 4],
    #[doc = "Inverse of the full measured DC resistance matrix, S."]
    pub g_dc: [[f64; 4]; 4],
    #[doc = "Diagonal coupled-step conductance, S."]
    pub g_fast: [f64; 4],
    #[doc = "Cycle-zero effective RC time constants, cycles."]
    pub tau: [f64; 4],
    #[doc = "Number of saved internal SymTree nodes."]
    pub block_nodes: usize,
    pub(crate) body: String,
    pub(crate) names: Vec<String>,
}

#[doc = "All rail waveforms and complete state for one live segment."]
pub struct MultiSegment {
    #[doc = "Per-rail cycles in phase order."]
    pub cycles: [Vec<Cycle>; 4],
    #[doc = "Initial node state."]
    pub start: NodeState,
    #[doc = "Final node state."]
    pub end: NodeState,
    #[doc = "Measured ngspice peak RSS, bytes."]
    pub peak: u64,
    #[doc = "Wall time including waveform extraction, seconds."]
    pub wall: f64,
}

impl MultiBench {
    #[doc = "Run all four rails together, preserving every bank and internal node."]
    pub fn segment(
        &self,
        drives: &[Drive; 4],
        drift: [f64; 4],
        (len, first, steps): (usize, usize, usize),
        state: Option<&NodeState>,
        offset: [f64; 4],
    ) -> Result<MultiSegment, String> {
        if len == 0 || steps == 0 || !first.is_multiple_of(4) {
            return Err(
                "multi-rail segments require positive length and four-cycle alignment".into(),
            );
        }
        if let Some(st) = state
            && (st.len() != self.names.len()
                || st
                    .iter()
                    .zip(&self.names)
                    .any(|((n, v), want)| n != want || !v.is_finite()))
        {
            return Err("multi-rail restart state is incomplete or invalid".into());
        }
        let clock = std::time::Instant::now();
        let generated;
        let body = if len == LOOP.m {
            &self.body
        } else {
            generated = cr::deck(
                &chain(len)?,
                &self.cell.setup.pair,
                &self.timing,
                Some(&wiring(Quantile::Median)?),
            );
            &generated
        };
        let rails: Vec<_> = PHASES
            .iter()
            .enumerate()
            .map(|(i, &ph)| Rail {
                ph,
                split: &self.splits[i],
                drive: deck::sines(&self.design, &self.timing, ph, &drives[i]),
                even: None,
            })
            .collect();
        let mut text = deck::deck(body, &self.design, &self.timing, &rails)?;
        for (ph, current) in PHASES.into_iter().zip(drift) {
            text.push_str(&format!("Idrift{ph} bk{ph} 0 DC {current:e}\n"));
        }
        text = match state {
            Some(st) => restart(&text, st),
            None => shift_ic(&text, offset),
        };
        let kept: Vec<_> = self.names.iter().map(|n| format!("v({n})")).collect();
        let cols: Vec<_> = std::iter::once("time".to_string())
            .chain(PHASES.map(|ph| format!("v(bk{ph})")))
            .collect();
        let run = Run {
            title: "four-rail coupled SymTree segment",
            temp: self.cell.setup.temp,
            vdd: self.timing.vdd,
            tstop: len as f64 * self.timing.cycle(),
            tmax: self.timing.cycle() / steps as f64,
            saved: Some(&kept),
        };
        let bytes =
            MULTI_SEG_BYTES * len.div_ceil(LOOP.m) as u64 * steps.div_ceil(CLOSED_STEPS) as u64;
        let (result, peak) = {
            let share = crate::ngspice_budget::BUDGET.admit(bytes, 1)?;
            crate::ngspice::admitted(share.live.clone(), || {
                steered_threads(
                    self.cell.tools(),
                    &run,
                    1,
                    &text,
                    ("", &prints(&self.names)),
                    &cols,
                )
            })
        };
        crate::ngspice_budget::BUDGET.record(crate::ngspice_budget::Peak {
            key: format!("multi-{:016x}", crate::lal2_chain_jobs::fingerprint(&text)),
            measured: peak,
            estimate: bytes,
        });
        let (tab, out) = result?;
        let (start, end) = read_prints(&out, &self.names)?;
        state_jump(&start, &end)?;
        let time = col(&tab, "time")?;
        let mut cycles: [Vec<Cycle>; 4] = std::array::from_fn(|_| Vec::new());
        for (i, ph) in PHASES.into_iter().enumerate() {
            cycles[i] = extract_cycles(
                &self.design,
                &self.timing,
                time,
                col(&tab, &format!("v(bk{ph})"))?,
                ph,
                first,
                len,
            );
        }
        Ok(MultiSegment {
            cycles,
            start,
            end,
            peak,
            wall: clock.elapsed().as_secs_f64(),
        })
    }

    #[doc = "Independent per-rail Fix C3 or frozen updates on a single live coupled plant."]
    pub fn run_closed_loop(
        &self,
        controllers: [DcController; 4],
        offsets: [f64; 4],
        drift: [f64; 4],
        (cycles, seed): (usize, u64),
        mut progress: impl FnMut(usize, [Option<usize>; 4], [f64; 4], f64),
    ) -> Result<[RunSummary; 4], String> {
        if cycles < TAIL_CYCLES || !cycles.is_multiple_of(LOOP.m) {
            return Err("multi-rail loop needs at least 128 cycles in 32-cycle segments".into());
        }
        let d = &self.design;
        let deltas = controllers.map(|ctl| ctl.steps(&LOOP, &LAW, d, self.stage.tau, &BLOCK));
        let mut drives = self.eq.clone();
        for (i, drive) in drives.iter_mut().enumerate() {
            drive.dc += self.g_dc[i]
                .iter()
                .zip(offsets)
                .map(|(g, dv)| g * dv)
                .sum::<f64>();
        }
        let mut ctrl = drives.clone().map(|drive| State::new(&drive));
        let mut sched = std::array::from_fn::<_, 4, _>(|_| Stepper::new(guarded_for(d)));
        let mut state: Option<NodeState> = None;
        let mut all: [Vec<Cycle>; 4] = std::array::from_fn(|_| Vec::with_capacity(cycles));
        let mut max_jump = 0.0_f64;
        for first in (0..cycles).step_by(LOOP.m) {
            let seg = self.segment(
                &drives,
                drift,
                (LOOP.m, first, CLOSED_STEPS),
                state.as_ref(),
                offsets,
            )?;
            if let Some(prev) = &state {
                max_jump = max_jump.max(state_jump(prev, &seg.start)?);
            }
            let mean = std::array::from_fn(|i| {
                seg.cycles[i]
                    .iter()
                    .map(|y| y.v[0].re - 0.5 * d.pick.vdd)
                    .sum::<f64>()
                    / LOOP.m as f64
            });
            let band = seg
                .cycles
                .iter()
                .flatten()
                .map(|y| y.band)
                .fold(0.0, f64::max);
            for (i, cs) in seg.cycles.into_iter().enumerate() {
                let mut acc = Acc::default();
                for (n, y) in cs.iter().enumerate() {
                    let n = first + n;
                    for (j, v) in y.strobed.iter().enumerate() {
                        let decision = LOOP.decide(d, seed, n, j, *v);
                        LOOP.count(d, &mut acc, n, j, decision);
                    }
                }
                let step = sched[i].at(first + LOOP.m - 1, &acc, &deltas[i]);
                drives[i] = controllers[i].update_by(d, &LOOP, &mut ctrl[i], &acc, &step);
                all[i].extend(cs);
            }
            state = Some(seg.end);
            progress(
                first + LOOP.m,
                std::array::from_fn(|i| sched[i].held),
                mean,
                band,
            );
        }
        Ok(std::array::from_fn(|i| {
            summarize(d, &all[i], sched[i].held, max_jump)
        }))
    }
}
