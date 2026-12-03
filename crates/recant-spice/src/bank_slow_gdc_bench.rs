//! Live `ngspice 45.2` 2LAL `SymTree` closed-loop bench for `G_dc`-aware DC
//! acquisition (issue #1139, #586 Fix C3; controller math:
//! [`crate::bank_slow_gdc`]; deck builders: [`crate::bank_slow_gdc_deck`]).

use crate::asap7::{self, Flavor};
use crate::bank::{C_REF, Cx, Design, Load, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split};
use crate::bank_cosim_run::design as bank_design;
use crate::bank_even::with_traps;
use crate::bank_g3_pass2b::{reading, stepped};
use crate::bank_lock::WAVE_MARGIN;
use crate::bank_relock::Law;
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, SLOW, Slow, State};
use crate::bank_slow_block::BLOCK;
use crate::bank_slow_gdc::{DcController, c_dc};
use crate::bank_slow_gdc_deck::{
    CAL_STEPS, CLOSED_STEPS, DI_MEAS, MEAS_CYCLES, MEAS_WINDOW, PHASE, SEG_BYTES, SYMTREE_SHARE,
    TRAP_CM, ideal_rail_source, run_coupled_deck, solve_cycle0_tau, symtree_shunt_body,
    symtree_unit_chain,
};
use crate::bank_slow_run::{Cycle, locked};
use crate::bank_trace::Stage;
use crate::clocks::Timing;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run as cr;
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_sweep::Bench as CellBench;
use crate::s2lal_tran::{Run, steered_threads};

/// Tight DC acquisition band (`|dV0| <= 0.15 mV`, Gate 3 Step 2 criterion), V.
pub const ACQUIRE_BAND: f64 = 0.15e-3;

/// Tail window for steady-state DC and harmonic margin evaluation, cycles.
pub const TAIL_CYCLES: usize = 128;

/// Frozen `#426` / `#524` slow loop (`M = 32`, `step = 0.05`, `p = 1.5`).
pub const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

/// Frozen `#398` turned envelope law for `10 MHz SRAM 0.70 V`.
pub const LAW: Law = Law {
    scaled: true,
    ff: None,
    turn: true,
    env: true,
};

/// Live DC plant measurements from the full 2-stage `SymTree` chain and
/// capacitive trapped bank.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FullSymtreeMeas {
    /// Pure-DC conductance `G_dc = ΔI / ΔV_0` of the 2-stage `SymTree` rail, S.
    pub g_dc: f64,
    /// Gate 3b coupled-step `G_fast = ΔI / ΔV_L`, S.
    pub g_fast: f64,
    /// Cycle-0 RC time constant `τ_dc` inverted from `ΔV_0(0) / ΔV_0(∞)`, cycles.
    pub tau_dc_cyc0: f64,
    /// Cycle-0 RC capacitance `C_DC = τ_dc · G_dc · T` on the live `SymTree` deck, F.
    pub c_dc_symtree_cyc0: f64,
    /// Directly measured `C_DC` on the capacitive (`G_dc = 0`) trapped bank, F.
    pub c_dc_capacitive: f64,
    /// Analytic exact `C_DC = C_0 + C_REF + Σ C_m`, F.
    pub c_dc_exact: f64,
    /// Replicas `R` mirroring the 2-stage `SymTree` cell.
    pub replicas: usize,
    /// Fundamental capacitance of one 2-stage `SymTree` cell, F.
    pub c_block: f64,
}

/// Disturbance applied to a live closed-loop `ngspice 45.2` run.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stimulus {
    /// Initial open-loop DC equilibrium offset `dV0(0)`, V.
    pub dv0_init: f64,
    /// Static/thermal DC leakage current drained from `bk0` to ground, A.
    pub i_drift: f64,
    /// When `true`, disconnect the `SymTree` shunt (`G_dc = 0` capacitive bank).
    pub capacitive: bool,
}

/// Summary metrics of one live `ngspice 45.2` closed-loop run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunSummary {
    /// First `GUARDED_070` hold cycle (`None` if never entered hold).
    pub held: Option<usize>,
    /// First cycle from which `|dV0| <= ACQUIRE_BAND` holds continuously to end.
    pub acquire_cycle: Option<usize>,
    /// Initial `dV0` mean over cycles `0..4`, V.
    pub init_dv0: f64,
    /// Mean `dV0` over the last [`TAIL_CYCLES`] cycles, V.
    pub steady_dv0_mean: f64,
    /// RMS `dV0` over the last [`TAIL_CYCLES`] cycles, V.
    pub steady_dv0_rms: f64,
    /// Max `|dV0|` over the last [`TAIL_CYCLES`] cycles, V.
    pub steady_dv0_peak: f64,
    /// Peak-to-peak `dV0` over the last [`TAIL_CYCLES`] cycles, V.
    pub steady_dv0_p2p: f64,
    /// Margin exits after `acquire_cycle` (or over the tail if unacquired).
    pub exits_after_acquire: usize,
    /// Cycles out of margins over the last [`TAIL_CYCLES`] cycles.
    pub tail_out: usize,
    /// Worst in-band wave error over the tail, fraction of `Vdd`.
    pub worst_band: f64,
    /// Worst harmonic amplitude error `(fraction, k)` over the tail.
    pub worst_amp: (f64, usize),
    /// Worst harmonic phase error `(degrees, k)` over the tail.
    pub worst_deg: (f64, usize),
    /// Largest `.ic` restart jump across all segment boundaries, V.
    pub max_restart_jump: f64,
}

/// Live `ngspice 45.2` closed-loop bench using real ASAP7 SRAM `0.70 V`
/// BSIM-CMG activation+clamp `SymTree` FinFETs on the trapped `#18` bank.
pub struct SymtreeBench {
    /// Calibrated ASAP7 SRAM `0.70 V` (`TT 25 °C`) cell bench.
    pub cell: CellBench,
    /// `10 MHz` harmonic-shape timing.
    pub timing: Timing,
    /// Stage time constant from `tgate_tau` data.
    pub stage: Stage,
    /// Trapped `#18` bank (`100 fF` traps, `C_DC = 57.0303 pF`).
    pub design: Design,
    /// Split of the BSIM-CMG `SymTree` shunt on `bk0`.
    pub split: Split,
    /// Calibrated equilibrium drive (`|dV0| ≈ 0`) for the BSIM-CMG shunt rail.
    pub eq_drive: Drive,
    /// Live measured `G_dc` of the BSIM-CMG shunt rail, S.
    pub g_dc: f64,
}

fn open_loop_shunt_current(
    cell: &CellBench,
    d: &Design,
    t: &Timing,
    shunt_body: &str,
    dv0: f64,
) -> Result<Vec<Cx>, String> {
    let open_cycles = 4;
    let src = ideal_rail_source(d, t, dv0);
    let body: String = shunt_body
        .lines()
        .filter(|l| !l.starts_with(&format!("Vph{PHASE} ph{PHASE} 0 ")))
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        + &src;
    let run = Run {
        title: "symtree shunt open-loop cal",
        temp: cell.setup.temp,
        vdd: t.vdd,
        tstop: open_cycles as f64 * t.cycle(),
        tmax: t.cycle() / CLOSED_STEPS as f64,
        saved: Some(&[]),
    };
    let cols = vec![
        "time".into(),
        format!("v(ph{PHASE})"),
        format!("i(vph{PHASE})"),
    ];
    let tab = crate::ngspice::sized(SEG_BYTES, || {
        steered_threads(cell.tools(), &run, 1, &body, ("", ""), &cols)
    })?
    .0;
    Ok(bc::mean_current(&bc::block_cycles(
        &tab,
        t,
        PHASE,
        open_cycles,
    )?))
}

impl SymtreeBench {
    /// Measure live `G_dc`, Gate 3b coupled `G_fast`, cycle-0 RC `C_DC` on the
    /// full 2-stage 4-way-balanced `SymTree` XOR chain (152 BSIM-CMG FinFETs:
    /// 92 NMOS + 60 PMOS +
    /// `#17` median wires) AND exact capacitive `C_DC` on the trapped bank.
    pub fn measure_full_symtree() -> Result<FullSymtreeMeas, String> {
        let cell = CellBench::load(&asap7::tools_dir(), Flavor::Sram)?;
        let wr = wiring(Quantile::Median)?;
        let timing = bc::timing(&px::PICKS[0]);
        let stage = Stage::of_data()?;
        let design = with_traps(&bank_design(0, &stage), TRAP_CM);

        let cap_split = Split {
            c_block: 0.0,
            replicas: 1,
            rest: Load {
                c: C_REF,
                tau: stage.tau,
            },
        };
        let cap_body = format!("Vph{PHASE} ph{PHASE} 0 0\n");
        let mut cap_drv = Drive::locked(&design, &cap_split, &[Cx::default(); ORDER + 1]);
        let (ca, _, _) = run_coupled_deck(
            &cell,
            &design,
            &timing,
            &cap_body,
            &cap_split,
            &cap_drv,
            0.0,
            (MEAS_CYCLES, 0, None, false, CLOSED_STEPS),
        )?;
        cap_drv.dc += DI_MEAS;
        let (cb, _, _) = run_coupled_deck(
            &cell,
            &design,
            &timing,
            &cap_body,
            &cap_split,
            &cap_drv,
            0.0,
            (MEAS_CYCLES, 0, None, false, CLOSED_STEPS),
        )?;
        let dv_cap = (cb[MEAS_CYCLES - 1].v[0].re - ca[MEAS_CYCLES - 1].v[0].re)
            - (cb[1].v[0].re - ca[1].v[0].re);
        let c_dc_capacitive = DI_MEAS * (MEAS_CYCLES - 2) as f64 * timing.cycle() / dv_cap;

        let open_cycles = 4;
        let open_chain = symtree_unit_chain(open_cycles)?;
        let open_body = cr::deck(&open_chain, &cell.setup.pair, &timing, Some(&wr));
        let run = Run {
            title: "symtree full open-loop cal",
            temp: cell.setup.temp,
            vdd: timing.vdd,
            tstop: open_cycles as f64 * timing.cycle(),
            tmax: timing.cycle() / CAL_STEPS as f64,
            saved: Some(&[]),
        };
        let cols = vec![
            "time".into(),
            format!("v(ph{PHASE})"),
            format!("i(vph{PHASE})"),
        ];
        let tab = crate::ngspice::sized(SEG_BYTES, || {
            steered_threads(cell.tools(), &run, 1, &open_body, ("", ""), &cols)
        })?
        .0;
        let mean_i = bc::mean_current(&bc::block_cycles(&tab, &timing, PHASE, open_cycles)?);
        let c_block = (mean_i[1] / design.target(1)).im / design.w(1);
        let replicas = (SYMTREE_SHARE * C_REF / c_block).round().max(1.0) as usize;
        let split = Split::sharing(&design, mean_i[1], stage.tau, replicas);
        let p1 = Drive::locked(&design, &split, &mean_i);

        let meas_chain = symtree_unit_chain(MEAS_CYCLES)?;
        let meas_body = cr::deck(&meas_chain, &cell.setup.pair, &timing, Some(&wr));
        let mut p_dc = p1.clone();
        p_dc.dc += DI_MEAS;
        let p_cpl = stepped(&p1, DI_MEAS);
        let legs: Vec<Vec<Cycle>> = std::thread::scope(|s| {
            let hs: Vec<_> = [&p1, &p_dc, &p_cpl]
                .into_iter()
                .map(|drv| {
                    let (cell, design, timing, meas_body) = (&cell, &design, &timing, &meas_body);
                    s.spawn(recant_meter::carry(move || {
                        run_coupled_deck(
                            cell,
                            design,
                            timing,
                            meas_body,
                            &split,
                            drv,
                            0.0,
                            (MEAS_CYCLES, 0, None, true, CAL_STEPS),
                        )
                        .expect("full symtree leg")
                        .0
                    }))
                })
                .collect();
            hs.into_iter().map(|h| h.join().expect("leg")).collect()
        });
        let vhalf = 0.5 * design.pick.vdd;
        let avg = |v: &[f64]| v[MEAS_WINDOW.clone()].iter().sum::<f64>() / MEAS_WINDOW.len() as f64;
        let dv0_a: Vec<f64> = legs[0].iter().map(|y| y.v[0].re - vhalf).collect();
        let dv0_b: Vec<f64> = legs[1].iter().map(|y| y.v[0].re - vhalf).collect();
        let dv_inf = avg(&dv0_b) - avg(&dv0_a);
        let g_dc = DI_MEAS / dv_inf;
        let ratio0 = (dv0_b[0] - dv0_a[0]) / dv_inf;
        let tau_dc_cyc0 = solve_cycle0_tau(ratio0);
        let c_dc_symtree_cyc0 = tau_dc_cyc0 * g_dc * timing.cycle();

        let zeros = vec![Cx::default(); ORDER + 1];
        let vl = |cs: &[Cycle]| -> Vec<f64> {
            cs.iter()
                .map(|y| reading(&design, &y.v, &zeros).v_l())
                .collect()
        };
        let (vla, vlc) = (vl(&legs[0]), vl(&legs[2]));
        let g_fast = DI_MEAS / (avg(&vlc) - avg(&vla));

        Ok(FullSymtreeMeas {
            g_dc,
            g_fast,
            tau_dc_cyc0,
            c_dc_symtree_cyc0,
            c_dc_capacitive,
            c_dc_exact: c_dc(&design),
            replicas,
            c_block,
        })
    }

    /// Load the compact ASAP7 SRAM `0.70 V` BSIM-CMG `SymTree` activation+clamp
    /// bench calibrated via open-loop BSIM-CMG admittance to `target_g_dc`, S.
    pub fn load_shunt(target_g_dc: f64) -> Result<Self, String> {
        let cell = CellBench::load(&asap7::tools_dir(), Flavor::Sram)?;
        let timing = bc::timing(&px::PICKS[0]);
        let stage = Stage::of_data()?;
        let design = with_traps(&bank_design(0, &stage), TRAP_CM);
        let body = symtree_shunt_body(&cell.setup.pair, &timing);

        let dv_probe = 1.0e-3;
        let i_nom = open_loop_shunt_current(&cell, &design, &timing, &body, 0.0)?;
        let i_hi = open_loop_shunt_current(&cell, &design, &timing, &body, dv_probe)?;
        let g1 = (i_hi[0].re - i_nom[0].re) / dv_probe;
        if !(g1.is_finite() && g1 > 0.0) {
            return Err(format!("non-positive open-loop shunt g1={g1:e}"));
        }
        let mut replicas = (target_g_dc / g1).round().max(1.0) as usize;
        let vhalf = 0.5 * design.pick.vdd;
        let avg = |cs: &[Cycle]| {
            cs[MEAS_WINDOW.clone()]
                .iter()
                .map(|y| y.v[0].re - vhalf)
                .sum::<f64>()
                / MEAS_WINDOW.len() as f64
        };
        let mut split = Split::sharing(&design, i_nom[1], stage.tau, replicas);
        let mut eq_drive = Drive::locked(&design, &split, &i_nom);
        let mut g_dc = 0.0;
        for _ in 0..3 {
            split = Split::sharing(&design, i_nom[1], stage.tau, replicas);
            if split.rest.c <= 0.0 {
                return Err(format!(
                    "shunt replicas {replicas} exceed C_REF: rest {:.3e}",
                    split.rest.c
                ));
            }
            eq_drive = Drive::locked(&design, &split, &i_nom);
            let mut drv_b = eq_drive.clone();
            drv_b.dc += DI_MEAS;
            let (a, _, _) = run_coupled_deck(
                &cell,
                &design,
                &timing,
                &body,
                &split,
                &eq_drive,
                0.0,
                (MEAS_CYCLES, 0, None, true, CLOSED_STEPS),
            )?;
            let (b, _, _) = run_coupled_deck(
                &cell,
                &design,
                &timing,
                &body,
                &split,
                &drv_b,
                0.0,
                (MEAS_CYCLES, 0, None, true, CLOSED_STEPS),
            )?;
            let (va, vb) = (avg(&a), avg(&b));
            g_dc = DI_MEAS / (vb - va);
            eq_drive.dc -= g_dc * va;
            if (g_dc / target_g_dc - 1.0).abs() < 0.02 {
                break;
            }
            replicas = (replicas as f64 * target_g_dc / g_dc).round().max(1.0) as usize;
        }

        Ok(Self {
            cell,
            timing,
            stage,
            design,
            split,
            eq_drive,
            g_dc,
        })
    }

    /// Run a complete live `ngspice 45.2` closed-loop transient of `cycles`
    /// cycles (multiple of `LOOP.m = 32`) under `ctl`, `stim`, and `seed`.
    pub fn run_closed_loop(
        &self,
        ctl: DcController,
        stim: Stimulus,
        (cycles, seed): (usize, u64),
    ) -> Result<RunSummary, String> {
        if !cycles.is_multiple_of(LOOP.m) || cycles < TAIL_CYCLES {
            return Err(format!("cycles {cycles} must be multiple of {}", LOOP.m));
        }
        let d = &self.design;
        let deltas = ctl.steps(&LOOP, &LAW, d, self.stage.tau, &BLOCK);
        let cap_split = Split {
            c_block: 0.0,
            replicas: 1,
            rest: Load {
                c: C_REF,
                tau: self.stage.tau,
            },
        };
        let (split, body, keep_block) = if stim.capacitive {
            (&cap_split, format!("Vph{PHASE} ph{PHASE} 0 0\n"), false)
        } else {
            (
                &self.split,
                symtree_shunt_body(&self.cell.setup.pair, &self.timing),
                true,
            )
        };
        let mut drive = if stim.capacitive {
            Drive::locked(d, &cap_split, &[Cx::default(); ORDER + 1])
        } else {
            let mut drv = self.eq_drive.clone();
            drv.dc += self.g_dc * stim.dv0_init;
            drv
        };
        let mut st = State::new(&drive);
        let mut sched = Stepper::new(guarded_for(d));
        let mut acc = Acc::default();
        let mut state: Option<Vec<(String, f64)>> = None;
        let mut all = Vec::with_capacity(cycles);
        let mut max_jump = 0.0f64;

        for first in (0..cycles).step_by(LOOP.m) {
            let init = match &state {
                Some(prev) => Some((prev.as_slice(), 0.0)),
                None if stim.dv0_init != 0.0 => Some((&[][..], stim.dv0_init)),
                None => None,
            };
            let (got, seg_start, seg_end) = run_coupled_deck(
                &self.cell,
                d,
                &self.timing,
                &body,
                split,
                &drive,
                stim.i_drift,
                (LOOP.m, first, init, keep_block, CLOSED_STEPS),
            )?;
            if let Some(prev) = &state {
                let jump = prev
                    .iter()
                    .zip(&seg_start)
                    .map(|(a, b)| (a.1 - b.1).abs())
                    .fold(0.0, f64::max);
                max_jump = max_jump.max(jump);
            }
            for (i, y) in got.iter().enumerate() {
                let n = first + i;
                for (j, v) in y.strobed.iter().enumerate() {
                    let dec = LOOP.decide(d, seed, n, j, *v);
                    LOOP.count(d, &mut acc, n, j, dec);
                }
                if (n + 1) % LOOP.m == 0 {
                    let step = sched.at(n, &acc, &deltas);
                    drive = ctl.update_by(d, &LOOP, &mut st, &acc, &step);
                    acc = Acc::default();
                }
            }
            all.extend(got);
            state = Some(seg_end);
        }
        Ok(summarize(d, &all, sched.held, max_jump))
    }
}

pub(crate) fn summarize(
    d: &Design,
    all: &[Cycle],
    held: Option<usize>,
    max_restart_jump: f64,
) -> RunSummary {
    let vhalf = 0.5 * d.pick.vdd;
    let dv0: Vec<f64> = all.iter().map(|y| y.v[0].re - vhalf).collect();
    let init_dv0 = dv0[..4].iter().sum::<f64>() / 4.0;
    let acquire_cycle = match dv0.iter().rposition(|x| x.abs() > ACQUIRE_BAND) {
        None => Some(0),
        Some(n) if n + 1 < dv0.len() => Some(n + 1),
        Some(_) => None,
    };
    let tail_start = all.len() - TAIL_CYCLES;
    let tail_dv0 = &dv0[tail_start..];
    let n = tail_dv0.len() as f64;
    let steady_dv0_mean = tail_dv0.iter().sum::<f64>() / n;
    let steady_dv0_rms = (tail_dv0.iter().map(|x| x * x).sum::<f64>() / n).sqrt();
    let steady_dv0_peak = tail_dv0.iter().map(|x| x.abs()).fold(0.0, f64::max);
    let hi = tail_dv0.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let lo = tail_dv0.iter().copied().fold(f64::INFINITY, f64::min);
    let steady_dv0_p2p = hi - lo;

    let check_from = acquire_cycle.unwrap_or(tail_start);
    let mut was = true;
    let mut exits_after_acquire = 0usize;
    for y in &all[check_from..] {
        let ok = locked(d, y, true) && y.band <= WAVE_MARGIN;
        if was && !ok {
            exits_after_acquire += 1;
        }
        was = ok;
    }
    let tail_out = all[tail_start..]
        .iter()
        .filter(|y| !locked(d, y, true))
        .count();
    let mut worst_band = 0.0f64;
    let mut worst_amp = (0.0f64, 0usize);
    let mut worst_deg = (0.0f64, 0usize);
    for y in &all[tail_start..] {
        worst_band = worst_band.max(y.band);
        for (k, a, p) in bc::errors(d, &y.v) {
            if a.abs() > worst_amp.0 {
                worst_amp = (a.abs(), k);
            }
            if p.abs() > worst_deg.0 {
                worst_deg = (p.abs(), k);
            }
        }
    }
    RunSummary {
        held,
        acquire_cycle,
        init_dv0,
        steady_dv0_mean,
        steady_dv0_rms,
        steady_dv0_peak,
        steady_dv0_p2p,
        exits_after_acquire,
        tail_out,
        worst_band,
        worst_amp,
        worst_deg,
        max_restart_jump,
    }
}
