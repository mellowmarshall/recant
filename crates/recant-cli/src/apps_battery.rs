//! App 4, `system_battery_analyzer` (#54): the whole-system energy of a
//! CR2032 sensor node, with or without an ambient harvester, across event
//! rates, for the compute of App 1, App 2 and App 3 on Recant against
//! Baseline A.
//!
//! **Compute per event.** Every figure is the live run of its app's own
//! module, never a number written here:
//!
//! - App 1, one grid cycle: `recant_engine::apps_grid` rows and tank (the
//!   64-point Q15 FFT, the IEEE 519 harmonic detector on its output, the
//!   114-byte ChaCha20 packet and its CRC-32 on the engine array), against
//!   Baseline A's FFT, ChaCha20 and CRC-32 (`apps_grid::BASELINED`;
//!   Baseline A has no detector row, so the ratio is conservative [I]).
//! - App 2 on the engine array, one 12-step stream of the native scalar
//!   Q16.16 Kalman filter `ekf_1d_q16.rc` on 4 PEs
//!   ([`crate::apps_battery_ekf`]), against Baseline A's `ekf_q16` (the
//!   4-state range-bearing `EkfQ16`, another filter [I]) over 12 steps.
//! - App 2 on Recant-Core, one control tick: [`crate::apps_auv`] rows and
//!   [`crate::apps_auv_tank`] (the lifted `PidQ15::step`, the mean of
//!   Baseline A's 32-sample closed loop; App 2 prices its EKF step,
//!   `std/ekf_q16.rc`, on Recant-Core too, but its tank and schedule are
//!   not priced [I], so this event is the PID part on either side).
//! - App 3, one inference: `recant_engine::apps_vib` (the Q15 FIR, the
//!   `qcnn` GEMM tiles and its max-pooling runs) and
//!   `recant_engine::apps_vib_onnx` (the FIR, the tiles and the pool and
//!   `Add` runs of the committed ONNX CNNs `apps_report::ONNX_MODELS` and the residual
//!   `apps_report::ONNX_RESIDUAL`, ORT record row `apps_report::ONNX_ROW`).
//!
//! Recant's figure per event at one stage-2 set is the envelope of every
//! ledger row of the set (every η, every mode; for App 2 on the core the
//! core figure and the restated core), each mode's row plus its burst tank
//! (stored energy, ring-up and ballast enables: the tank's UPPER BOUND,
//! the cost of one wake from a stopped tank). Its active time is the busy
//! cycles plus the ring-up at the set's clock. Baseline A's figure is its
//! cheapest measured row of each part, over its run time at its clock;
//! App 2's is `pid` / 32 on the core and `ekf_q16` × 12 / 8 on the engine.
//! Every event carries its set's label: CALIBRATED at 10 MHz, UNCALIBRATED
//! at 1 MHz (#23's gate state at each pick).
//!
//! **The system.** [`crate::apps_battery_power`] (the cell, the
//! harvesters, the wake overhead) and [`crate::apps_battery_nvm`] (the log
//! endurance); [`crate::apps_battery_md`] renders the tables:
//! [`crate::apps_battery_report`] for the engine apps at the committed
//! tables (spec/engine/BATTERY.md), [`render_auv`] for App 2 on the core,
//! whose tick needs `recant-workloads`' RV32IM IR. [`crate::apps_battery_radio`]
//! adds the radio to each event; [`crate::apps_battery_hold`] prices the
//! EXCH-RAM bank's standing hold against App 3's window.

use std::thread::{self, ScopedJoinHandle};

use recant_core_model::energy::{
    Baseline as CoreBaseline, Prices as CorePrices, Tables as CoreTables,
};
use recant_energy::calibrate::Pair;
use recant_engine::apps_grid::{self, BASELINED};
use recant_engine::apps_report::{ONNX_MODELS, ONNX_RESIDUAL, ONNX_ROW};
use recant_engine::apps_tank::TankProfile;
use recant_engine::apps_vib::{self, BASELINE_SUMS, FIR_KERNEL, Inference};
use recant_engine::apps_vib_onnx::{self, OnnxModel, ort_records};
use recant_engine::baseline::{self, Baseline};
use recant_engine::cases::{self, Case};
use recant_engine::ledger::Mode;
use recant_engine::prices::Prices;

use crate::apps_auv::{self, EKF_STEPS, Tick, TickRow};
use crate::apps_auv_tank::{self, TickTank};
use crate::apps_battery_ekf::{self, STREAM_STEPS};
use crate::apps_battery_md::markdown;
use crate::apps_battery_nvm::FRAME_HEADER_BYTES;
use crate::apps_battery_power::SYSTEM;
use crate::scorecard_entry_pid::PID_SAMPLES;

/// The system work not priced in any table [I].
pub const NOT_PRICED: &str = "radio / RF transmission of the log frames not priced [I] outside the Radio TX section (its payload bits only, a LOWER BOUND [I]); DC-DC converter efficiency and quiescent loss beyond the stated sleep floor not priced [I]; sensor analog bias, warm-up and drift not priced [I]; harvester intermittency (dark hours, still machines), its storage capacitor's leakage and its cold start not priced [I] (every harvest is a mean); the cell's capacity fade under pulse load, temperature and its rising internal resistance not priced [I]; Tier-2 NVM program and erase energy of the log frames not priced [I]; board leakage not priced [I]; App 2 on the engine array runs the scalar steady-state Q16.16 Kalman filter `ekf_1d_q16.rc` (fixed gain, no Jacobian, no matrix inverse) while Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: that ratio compares two filters, not one filter on two machines [I]; the 4-state filter itself, `std/ekf_q16.rc`, does not map onto the engine array and is priced on Recant-Core in App 2's tick only, not in these events [I]; the 6-DOF navigation EKF not priced on either side [I]; every compute boundary of Apps 1..3 as their sections state (configuration loads and input streaming, controller-side im2col and the ONNX stages App 3 marks controller-side)";

/// The ADC samples of one App 1 grid cycle: the 64-point FFT's input [I].
pub const GRID_ADC_SAMPLES: u32 = 64;

/// The ADC samples of one App 2 tick: the measurement `y[n]` [I].
pub const AUV_ADC_SAMPLES: u32 = 1;

/// The ADC samples of one App 3 inference: Baseline A's 64-sample FIR [I].
pub const VIB_ADC_SAMPLES: u32 = 64;

/// App 1's log payload: the 114-byte ChaCha20 packet and its CRC-32 [I].
pub const GRID_PAYLOAD_BYTES: u32 = 118;

/// App 2's log payload: the setpoint, the measurement and `u[n]`, Q15 [I].
pub const AUV_PAYLOAD_BYTES: u32 = 6;

/// The ADC samples of one App 2 stream on the engine: one `z` per step [I].
pub const STREAM_ADC_SAMPLES: u32 = STREAM_STEPS as u32;

/// The log payload of one App 2 stream: each step's estimate and variance,
/// Q16.16 [I].
pub const STREAM_PAYLOAD_BYTES: u32 = 8 * STREAM_STEPS as u32;

/// App 3 on `qcnn`, by its app name.
pub const VIB_APP: &str = "App 3: infra_vibration_anomaly, `qcnn` (#48)";

/// App 2's stream on the engine array, by its app name.
pub const STREAM_APP: &str = "App 2 on the engine: `ekf_1d_q16.rc` (#46, #976)";

/// One app's event at one stage-2 set, Recant against Baseline A.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// The app.
    pub app: String,
    /// One event's work.
    pub unit: &'static str,
    /// Where its compute figures come from.
    pub source: &'static str,
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger rows of the envelope.
    pub rows: usize,
    /// Recant's compute and burst tank per event, J (low..high).
    pub recant_j: Pair,
    /// Recant's active time per event (busy and ring-up), s.
    pub recant_s: f64,
    /// Baseline A's workloads.
    pub baseline: String,
    /// Baseline A's compute per event, J.
    pub baseline_j: f64,
    /// Baseline A's active time per event, s.
    pub baseline_s: f64,
    /// ADC samples per event [I].
    pub adc_samples: u32,
    /// The log frame per event, bytes [I].
    pub frame_bytes: u32,
}

impl Event {
    /// Recant's compute over Baseline A's (low..high).
    pub fn ratio(&self) -> Pair {
        (
            self.recant_j.0 / self.baseline_j,
            self.recant_j.1 / self.baseline_j,
        )
    }
}

/// Baseline A's side of an event: its workloads, J and s.
struct Arm {
    workloads: String,
    energy_j: f64,
    seconds: f64,
}

impl Arm {
    fn of(rows: &[Baseline]) -> Arm {
        let names: Vec<&str> = rows.iter().map(|b| b.workload).collect();
        Arm {
            workloads: format!("`{}`", names.join(" + ")),
            energy_j: rows.iter().map(|b| b.energy).sum(),
            seconds: rows.iter().map(Baseline::seconds).sum(),
        }
    }
}

fn cheapest(rows: Vec<Baseline>, what: &str) -> Result<Baseline, String> {
    rows.into_iter()
        .min_by(|a, b| a.energy.total_cmp(&b.energy))
        .ok_or_else(|| format!("{what}: no Baseline A row"))
}

fn grid_arm() -> Result<Arm, String> {
    let rows = BASELINED
        .iter()
        .map(|k| cheapest(baseline::rows_for(k)?, k))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Arm::of(&rows))
}

fn vib_arm() -> Result<Arm, String> {
    let fir = cheapest(baseline::rows_for(FIR_KERNEL)?, FIR_KERNEL)?;
    let nets = BASELINE_SUMS
        .iter()
        .map(|&[_, w]| Baseline::row(recant_energy::BASELINE_A_TSV, w))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Arm::of(&[fir, cheapest(nets, "qcnn")?]))
}

/// What one engine app gives: its rows `(set, mode, J)` and tank.
struct EngineRun<'a> {
    app: String,
    unit: &'static str,
    source: &'static str,
    rows: Vec<(&'a str, Mode, Pair)>,
    tank: &'a [TankProfile],
    adc_samples: u32,
    frame_bytes: u32,
}

/// The engine app `r`'s event at every set of `prices` against `a`.
fn engine_events(r: &EngineRun, a: &Arm, prices: &[Prices]) -> Result<Vec<Event>, String> {
    let mut out = Vec::new();
    for p in prices {
        let (mut lo, mut hi, mut active, mut n) = (f64::INFINITY, 0.0f64, 0.0f64, 0);
        for mode in Mode::ALL {
            let k = r
                .tank
                .iter()
                .find(|k| k.set == p.name && k.mode == mode)
                .ok_or_else(|| format!("{}: no {} {} tank", r.app, p.name, mode.name()))?;
            for (_, _, e) in r.rows.iter().filter(|x| x.0 == p.name && x.1 == mode) {
                lo = lo.min(e.0 + k.burst_j);
                hi = hi.max(e.1 + k.burst_j);
                n += 1;
            }
            active = active.max((k.busy_cycles as f64 + k.startup_cycles) / p.hz);
        }
        if n == 0 {
            return Err(format!("{}: no {} rows", r.app, p.name));
        }
        out.push(Event {
            app: r.app.clone(),
            unit: r.unit,
            source: r.source,
            set: p.name.clone(),
            label: p.label(),
            rows: n,
            recant_j: (lo, hi),
            recant_s: active,
            baseline: a.workloads.clone(),
            baseline_j: a.energy_j,
            baseline_s: a.seconds,
            adc_samples: r.adc_samples,
            frame_bytes: r.frame_bytes,
        });
    }
    Ok(out)
}

fn grid(cs: &[Case], p: &[Prices]) -> Result<Vec<Event>, String> {
    let rows = apps_grid::rows(cs, p)?;
    let tank = apps_grid::tank(cs, p)?;
    let run = EngineRun {
        app: "App 1: grid_phasor_monitor (#45)".into(),
        unit: "one grid cycle (Q15 FFT + harmonic detector + ChaCha20 + CRC-32)",
        source: "`recant_engine::apps_grid` rows and tank (Baseline A has no harmonic detector row: the ratio is conservative against Recant [I])",
        rows: rows
            .iter()
            .map(|r| (r.set.as_str(), r.mode, r.energy_j))
            .collect(),
        tank: &tank,
        adc_samples: GRID_ADC_SAMPLES,
        frame_bytes: FRAME_HEADER_BYTES + GRID_PAYLOAD_BYTES,
    };
    engine_events(&run, &grid_arm()?, p)
}

fn stream(p: &[Prices]) -> Result<Vec<Event>, String> {
    let s = apps_battery_ekf::run()?;
    let tank = s.tank(p)?;
    let run = EngineRun {
        app: STREAM_APP.into(),
        unit: "one 12-step stream of the scalar Q16.16 Kalman filter on 4 PEs",
        source: "`recant_cli::apps_battery_ekf` rows and tank (Baseline A runs `EkfQ16`, another filter [I])",
        rows: s.rows(p),
        tank: &tank,
        adc_samples: STREAM_ADC_SAMPLES,
        frame_bytes: FRAME_HEADER_BYTES + STREAM_PAYLOAD_BYTES,
    };
    let b = apps_battery_ekf::baseline()?;
    let arm = Arm {
        workloads: format!(
            "`ekf_q16` × {STREAM_STEPS} / {EKF_STEPS} (`EkfQ16`, another filter [I])"
        ),
        energy_j: b.energy,
        seconds: b.seconds(),
    };
    engine_events(&run, &arm, p)
}

fn vib(cs: &[Case], p: &[Prices]) -> Result<Vec<Event>, String> {
    let inf = Inference::run(cs)?;
    let rows = apps_vib::rows(&inf, p)?;
    let tank = apps_vib::tank(&inf, p)?;
    let run = EngineRun {
        app: VIB_APP.into(),
        unit: "one inference (Q15 FIR + the qcnn GEMM tiles and max-pooling runs)",
        source: "`recant_engine::apps_vib` rows and tank",
        rows: rows
            .iter()
            .map(|r| (r.set.as_str(), r.mode, r.energy_j))
            .collect(),
        tank: &tank,
        adc_samples: VIB_ADC_SAMPLES,
        frame_bytes: FRAME_HEADER_BYTES + inf.logits.len() as u32,
    };
    engine_events(&run, &vib_arm()?, p)
}

fn onnx(
    (name, issue): (&str, &str),
    bytes: &[u8],
    tsv: &str,
    cs: &[Case],
    p: &[Prices],
) -> Result<Vec<Event>, String> {
    let m = OnnxModel::new(bytes).map_err(|e| format!("{name}: {e}"))?;
    let recs = ort_records(tsv).map_err(|e| format!("{name}: {e}"))?;
    let r = recs
        .get(ONNX_ROW)
        .ok_or(format!("{name}: no ORT row {ONNX_ROW}"))?;
    let (xq, ort) =
        r.q.split_first()
            .ok_or(format!("{name}: an empty ORT row"))?;
    let inf = m.infer(cs, xq, ort).map_err(|e| format!("{name}: {e}"))?;
    let rows = apps_vib_onnx::rows(&inf, p)?;
    let tank = apps_vib_onnx::tank(&inf, p)?;
    let logits = inf.outputs.last().map_or(0, Vec::len) as u32;
    let run = EngineRun {
        app: format!("App 3 on `{name}` (#48, {issue})"),
        unit: "one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs)",
        source: "`recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I])",
        rows: rows
            .iter()
            .map(|r| (r.set.as_str(), r.mode, r.energy_j))
            .collect(),
        tank: &tank,
        adc_samples: VIB_ADC_SAMPLES,
        frame_bytes: FRAME_HEADER_BYTES + logits,
    };
    engine_events(&run, &vib_arm()?, p)
}

fn join<T>(h: ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    h.join()
        .unwrap_or_else(|_| Err("an app 4 workload panicked".into()))
}

/// The engine apps' events at `prices`: App 1, App 2's stream, then App 3
/// on `qcnn`, on each committed ONNX CNN and on the residual CNN, or why
/// one cannot be run (a kernel or a record that differs from its golden, a
/// run that does not reverse, a missing row).
pub fn engine(prices: &[Prices]) -> Result<Vec<Event>, String> {
    let cs = cases::all().map_err(|e| format!("{e:?}"))?;
    if let Some(c) = cs.iter().find(|c| !c.matches_golden) {
        return Err(format!("{} differs from its golden output", c.name));
    }
    let cs = &cs;
    let (app1, app2, app3, nets) = thread::scope(|sc| {
        let nets = ONNX_MODELS.map(|m| (m, "#951")).into_iter();
        let nets: Vec<_> = (nets.chain([(ONNX_RESIDUAL, "#986")]))
            .map(|((name, bytes, tsv), issue)| {
                sc.spawn(recant_meter::carry(move || {
                    onnx((name, issue), bytes, tsv, cs, prices)
                }))
            })
            .collect();
        let app2 = sc.spawn(recant_meter::carry(|| stream(prices)));
        let app3 = sc.spawn(recant_meter::carry(|| vib(cs, prices)));
        let nets: Vec<_> = nets.into_iter().map(join).collect();
        (grid(cs, prices), join(app2), join(app3), nets)
    });
    let mut out = app1?;
    out.extend(app2?);
    out.extend(app3?);
    for n in nets {
        out.extend(n?);
    }
    Ok(out)
}

/// App 2's events from its tick rows and tank at `prices` of tables `t`.
pub fn auv(
    rows: &[TickRow],
    tank: &[TickTank],
    t: &CoreTables,
    prices: &[CorePrices],
) -> Result<Vec<Event>, String> {
    let pid = CoreBaseline::of(t, "pid")?;
    let n = PID_SAMPLES as f64;
    prices
        .iter()
        .map(|p| {
            let k = tank
                .iter()
                .find(|k| k.set == p.name)
                .ok_or_else(|| format!("App 2: no {} tank", p.name))?;
            let rs: Vec<&TickRow> = rows.iter().filter(|r| r.set == p.name).collect();
            if rs.is_empty() {
                return Err(format!("App 2: no {} rows", p.name));
            }
            let lo = rs.iter().map(|r| r.core.0).fold(f64::INFINITY, f64::min);
            let hi = rs.iter().map(|r| r.core.1.max(r.restated.1)).fold(0.0, f64::max);
            Ok(Event {
                app: "App 2 on the core: auv_drone_kalman_pid (#46)".into(),
                unit: "one control tick (the PidQ15::step part)",
                source: "`recant_cli::apps_auv` rows and `apps_auv_tank`, the `PidQ15::step` part (App 2's EKF step is priced in its tick, not in this event [I])",
                set: p.name.clone(),
                label: p.label(),
                rows: rs.len(),
                recant_j: (lo + k.burst_j, hi + k.burst_j),
                recant_s: (k.busy_cycles + k.startup_cycles) / p.hz,
                baseline: format!("`pid` / {PID_SAMPLES} (plant and harness included [I])"),
                baseline_j: pid.energy / n,
                baseline_s: pid.cycles / pid.hz / n,
                adc_samples: AUV_ADC_SAMPLES,
                frame_bytes: FRAME_HEADER_BYTES + AUV_PAYLOAD_BYTES,
            })
        })
        .collect()
}

/// App 4's section for App 2 from its checked `tick` ([`apps_auv::run`])
/// at the committed tables (module docs).
pub fn render_auv(tick: &Tick) -> Result<String, String> {
    let t = CoreTables::committed()?;
    let p = CorePrices::all(&t)?;
    let rows = apps_auv::rows(tick, &t, &p)?;
    let tank = apps_auv_tank::tank(tick, &p)?;
    Ok(markdown(&SYSTEM, &auv(&rows, &tank, &t, &p)?))
}
