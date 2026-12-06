use crate::bank::Cx;
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, State};
use crate::bank_slow_block::{BLOCK, phase_seed};
use crate::bank_slow_block_seg::State as NodeState;
use crate::bank_slow_gdc_bench::{LAW, LOOP, RunSummary, TAIL_CYCLES, summarize};
use crate::bank_slow_gdc_c4::{CoupledDc, apply};
use crate::bank_slow_gdc_deck::CLOSED_STEPS;
use crate::bank_slow_gdc_full::state_jump;
use crate::bank_slow_gdc_multi::MultiBench;
use crate::bank_slow_gdc_multi_deck::PHASES;
use crate::bank_slow_run::Cycle;

#[doc = "One simultaneous four-rail update, measured before applying its new drive."]
pub struct C4Progress {
    #[doc = "Completed cycles."]
    pub cycles: usize,
    #[doc = "Mean DC error per rail during the completed segment, volts."]
    pub mean: [f64; 4],
    #[doc = "Mean k=1 complex error per rail during the completed segment, volts."]
    pub h1_err: [Cx; 4],
    #[doc = "Net comparator decisions per rail."]
    pub dc_counts: [i64; 4],
    #[doc = "DC drive for the next segment, amperes."]
    pub current: [f64; 4],
    #[doc = "k=1 complex drive for the next segment, amperes."]
    pub h1_current: [Cx; 4],
    #[doc = "First held cycle per rail."]
    pub held: [Option<usize>; 4],
    #[doc = "Largest wave error in the completed segment, fraction of Vdd."]
    pub band: f64,
    #[doc = "Largest state restart error so far, volts."]
    pub jump: f64,
    #[doc = "Measured peak memory of the segment, bytes."]
    pub peak: u64,
}

impl MultiBench {
    #[doc = "Run coupled or scalar Fix C4 with independent phase noise and the frozen harmonic schedule."]
    pub fn run_c4(
        &self,
        ctl: CoupledDc,
        offsets: [f64; 4],
        drift: [f64; 4],
        (cycles, seed): (usize, u64),
        mut progress: impl FnMut(C4Progress),
    ) -> Result<[RunSummary; 4], String> {
        if cycles < TAIL_CYCLES || !cycles.is_multiple_of(LOOP.m) {
            return Err("Fix C4 needs at least 128 cycles in 32-cycle segments".into());
        }
        let bad_cm_h1 = ctl.cm_h1.is_some_and(|cm| {
            !cm.step_h1.is_finite()
                || cm.step_h1 <= 0.0
                || !cm.p_h1.is_finite()
                || !cm.d_h1.is_finite()
                || !cm.hold_h1.is_finite()
                || !(0.0..=1.0).contains(&cm.hold_h1)
                || cm.conductance.iter().flatten().any(|v| !v.is_finite())
                || self.eq.iter().any(|d| d.j.is_empty())
        });
        if !ctl.step_v.is_finite()
            || ctl.step_v <= 0.0
            || !ctl.step_v_diff.is_finite()
            || ctl.step_v_diff <= 0.0
            || !ctl.p_dc.is_finite()
            || !ctl.d_dc.is_finite()
            || !ctl.p_diff.is_finite()
            || !ctl.hold_cm.is_finite()
            || !(0.0..=1.0).contains(&ctl.hold_cm)
            || !ctl.hold_diff.is_finite()
            || !(0.0..=1.0).contains(&ctl.hold_diff)
            || ctl.conductance.iter().flatten().any(|v| !v.is_finite())
            || offsets.iter().chain(&drift).any(|v| !v.is_finite())
            || bad_cm_h1
        {
            return Err("nonfinite or nonpositive Fix C4 configuration".into());
        }
        let d = &self.design;
        let (_, dh) = LAW.steps(&LOOP, d, self.stage.tau, &BLOCK);
        let deltas = (1.0, dh);
        let mut drives = self.eq.clone();
        for (drive, di) in drives.iter_mut().zip(apply(&self.g_dc, offsets)) {
            drive.dc += di;
        }
        let mut ctrl = drives.clone().map(|drive| State::new(&drive));
        let mut prev_q_cm: Option<[f64; 3]> = None;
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
            let target_h1 = d.target(1);
            let h1_err = std::array::from_fn(|i| {
                seg.cycles[i]
                    .iter()
                    .fold(Cx::default(), |acc, y| acc + (y.v[1] - target_h1))
                    .scale(1.0 / LOOP.m as f64)
            });
            let band = seg
                .cycles
                .iter()
                .flatten()
                .map(|y| y.band)
                .fold(0.0, f64::max);
            let acc = std::array::from_fn(|i| {
                let mut acc = Acc::default();
                for (n, y) in seg.cycles[i].iter().enumerate() {
                    for (j, v) in y.strobed.iter().enumerate() {
                        let decision =
                            LOOP.decide(d, phase_seed(seed, PHASES[i]), first + n, j, *v);
                        LOOP.count(d, &mut acc, first + n, j, decision);
                    }
                }
                acc
            });
            let steps = std::array::from_fn(|i| sched[i].at(first + LOOP.m - 1, &acc[i], &deltas));
            drives = ctl.update(&LOOP, &mut ctrl, &acc, &steps, &mut prev_q_cm);
            for (dst, src) in all.iter_mut().zip(seg.cycles) {
                dst.extend(src);
            }
            state = Some(seg.end);
            progress(C4Progress {
                cycles: first + LOOP.m,
                mean,
                h1_err,
                dc_counts: acc.map(|a| a.dc),
                current: std::array::from_fn(|i| drives[i].dc),
                h1_current: std::array::from_fn(|i| {
                    drives[i].j.first().copied().unwrap_or_default()
                }),
                held: std::array::from_fn(|i| sched[i].held),
                band,
                jump: max_jump,
                peak: seg.peak,
            });
        }
        Ok(std::array::from_fn(|i| {
            summarize(d, &all[i], sched[i].held, max_jump)
        }))
    }
}
