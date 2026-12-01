//! App A, the orbital compute ledger (#42): every report kernel
//! ([`crate::cases::all`]) priced by the characterized 2LAL ledger
//! ([`crate::ledger`]) at every stage-2 pick and mode, put through
//! `recant-sim`'s orbital models with `recant-energy`'s scenario inputs
//! (`recant_energy::scenario`, #40):
//!
//! - compute per radiator area, radiator area and radiator mass:
//!   [`recant_sim::scenario::compare_thermal`] at Baseline A's run rate
//!   (matched throughput), the radiator a single face at
//!   [`RADIATOR_EMISSIVITY`] and [`RADIATOR_TEMP_K`] [I]; the mass at
//!   [`RADIATOR_AREAL_DENSITY_KG_PER_M2`] [I];
//! - the parked SEU rate of the configuration's held bits:
//!   [`recant_sim::scenario::parked_seu_and_scrub`] through
//!   `recant_energy::scenario::compute_pick` (its LEO case).
//!
//! A kernel without a Baseline A row ([`crate::baseline::rows_for`]: the
//! lone quarter round) has `baseline: None` and is priced at its own run
//! rate; no Baseline A number stands in for it. The INT8 GEMM tile is
//! Baseline A's `qgemm` (#26) and also has a Baseline B row
//! ([`crate::baseline::rows_b_for`], the CV32E40P's SIMD image), a
//! sensitivity priced the same way at Baseline B's run rate and core.
//! Every row carries its set's label ([`Prices::label`]); the η is the
//! set's middle point, the report's headline η.
//!
//! #42 names GEMM and compression. Compression (`inflate`, `deflate`,
//! `zlib`: LZ77 and Huffman coding) is not mapped on the array [I]: its
//! data-dependent, irregular control flow stays on the controller, so App
//! A prices no compression run and gives no ratio for it; only Baseline A
//! measures it (`baseline_a.tsv`). The array-mapped work priced here is
//! the GEMM, the DSP kernels, ChaCha20 and CRC-32 ([`COMPRESSION_SCOPE`]).

use std::fmt::Write;

use recant_energy::WORD_BITS;
use recant_energy::calibrate::Pair;
use recant_energy::scenario::{
    RADIATOR_EMISSIVITY, RADIATOR_FACES, RADIATOR_TEMP_K, RECANT_CORE_AREA_SCALE,
    baseline_a_core_area_cm2, baseline_summary, compute_pick,
};
use recant_sim::scenario::{ThermalInputs, compare_thermal};
use recant_sim::thermal::radiator_flux_w_per_m2;

use crate::baseline::{self, BASELINE_B_IMAGE, Baseline};
use crate::cases::Case;
use crate::counters::Counters;
use crate::ledger::{Ledger, Mode, Shape};
use crate::prices::{Prices, Tables};

/// Deployable radiator panel areal density, kg/m² [I] (panel, heat pipes
/// and coating; no structure or pumped loop).
pub const RADIATOR_AREAL_DENSITY_KG_PER_M2: f64 = 5.0;

/// App A's scope statement for compression (module docs) [I].
pub const COMPRESSION_SCOPE: &str = "Compression (`inflate`, `deflate`, `zlib`: LZ77 and Huffman coding) is not mapped on the array [I]: its data-dependent, irregular control flow stays on the controller, so App A prices no compression run and gives no ratio for it; only Baseline A measures it (`baseline_a.tsv`). The array-mapped work priced here is the GEMM (`qgemm`), the Q15 DSP kernels, ChaCha20 and CRC-32.";

/// The engine's [I] inputs of App A and App B on top of the ledger's.
pub const APP_ASSUMPTIONS: [(&str, &str); 3] = [
    (
        "pe-area",
        "one PE occupies RECANT_CORE_AREA_SCALE (2.5) x Baseline A's placed core area (recant_energy::scenario), not laid out",
    ),
    (
        "radiator-areal-density",
        "a deployable radiator weighs RADIATOR_AREAL_DENSITY_KG_PER_M2 (5 kg/m2) of panel",
    ),
    (
        "stack-thermal-limit",
        "the 3D stack removes at most STACK_THERMAL_LIMIT_W_PER_CM2 (100 W/cm2) of footprint through a cold plate on one face",
    ),
];

/// One kernel's run on the array: counters and shape.
pub fn run_of(c: &Case) -> (&Counters, Shape) {
    let e = &c.run.engine;
    (e.counters(), Shape::of(e.array().config()))
}

/// The η of the app tables: the set's middle point.
pub fn mid_eta(p: &Prices) -> f64 {
    let e = p.etas();
    e[e.len() / 2]
}

/// The array's area, cm² [I] ([`APP_ASSUMPTIONS`] `pe-area`).
pub fn array_area_cm2(pes: u64) -> Result<f64, String> {
    Ok(pes as f64 * RECANT_CORE_AREA_SCALE * baseline_a_core_area_cm2()?)
}

/// A kernel's run time on the array at `p`, seconds.
pub fn run_seconds(k: &Counters, p: &Prices) -> f64 {
    k.cycles as f64 / p.hz
}

/// The Baseline A side of one orbital row.
#[derive(Clone, Debug, PartialEq)]
pub struct OrbitalBaseline {
    /// The Baseline A workload.
    pub workload: &'static str,
    /// Its energy per run, J.
    pub energy_j: f64,
    /// Baseline A runs per second per m² of radiator.
    pub runs_per_s_per_m2: f64,
    /// Baseline A's radiator at its own run rate, cm².
    pub radiator_cm2: f64,
    /// The array's radiator at Baseline A's run rate, cm² (low..high).
    pub matched_radiator_cm2: Pair,
    /// The array's radiator over Baseline A's at matched throughput
    /// (E_engine / E_A, low..high).
    pub area_ratio: Pair,
}

/// One kernel at one pick and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct OrbitalRow {
    /// Kernel name.
    pub kernel: &'static str,
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// The ledger's energy per run, J (low..high).
    pub energy_j: Pair,
    /// Runs per second per m² of radiator, from `energy_j.0` and
    /// `energy_j.1` (so high..low).
    pub runs_per_s_per_m2: Pair,
    /// The radiator of one array at its own run rate, cm² (low..high).
    pub radiator_cm2: Pair,
    /// Its mass, g (low..high).
    pub radiator_g: Pair,
    /// LEO upsets per day of the configuration's held bits (registers
    /// and link latches) parked.
    pub leo_upsets_per_day: f64,
    /// Baseline A; `None` where no Baseline A workload does this work.
    pub baseline: Option<OrbitalBaseline>,
    /// Baseline B ([`BASELINE_B_IMAGE`]) at its own run rate and core, on
    /// the kernel's first row only; empty where it has no row.
    pub baseline_b: Vec<OrbitalBaseline>,
}

fn radiator_flux() -> f64 {
    radiator_flux_w_per_m2(RADIATOR_EMISSIVITY, RADIATOR_TEMP_K) * RADIATOR_FACES
}

fn grams(cm2: f64) -> f64 {
    cm2 * 1e-4 * RADIATOR_AREAL_DENSITY_KG_PER_M2 * 1e3
}

fn versus(
    k: &Counters,
    area: f64,
    p: &Prices,
    e: Pair,
    (b, b_area): (&Baseline, f64),
) -> Result<OrbitalBaseline, String> {
    let at = |e_engine: f64| {
        compare_thermal(&ThermalInputs {
            cmos_j_per_op: b.energy,
            cmos_ops_per_s: 1.0 / b.seconds(),
            cmos_core_area_cm2: b_area,
            recant_j_per_cmos_op: e_engine,
            recant_steps_per_cmos_op: k.cycles as f64,
            recant_clock_hz: p.hz,
            recant_core_area_cm2: area,
            tiers: 1,
            radiator_emissivity: RADIATOR_EMISSIVITY,
            radiator_temp_k: RADIATOR_TEMP_K,
            radiator_faces: RADIATOR_FACES,
        })
        .map_err(|x| format!("{} thermal: {x}", b.workload))
    };
    let (lo, hi) = (at(e.0)?, at(e.1)?);
    let cm2 = |w: f64| w / lo.radiator_flux_w_per_m2 * 1e4;
    Ok(OrbitalBaseline {
        workload: b.workload,
        energy_j: b.energy,
        runs_per_s_per_m2: lo.cmos_ops_per_s_per_m2,
        radiator_cm2: cm2(lo.cmos_power_w),
        matched_radiator_cm2: (cm2(lo.recant_power_w), cm2(hi.recant_power_w)),
        area_ratio: (
            lo.recant_power_w / lo.cmos_power_w,
            hi.recant_power_w / hi.cmos_power_w,
        ),
    })
}

/// App A's rows: every kernel of `cases`, every pick of `prices`, both
/// modes, one row per Baseline A row (one with `baseline: None` where
/// the kernel has none).
pub fn rows(t: &Tables, cases: &[Case], prices: &[Prices]) -> Result<Vec<OrbitalRow>, String> {
    let i = t.inputs();
    let base = baseline_summary(&i)?;
    let flux = radiator_flux();
    let (a_area, b_area) = (
        baseline_a_core_area_cm2()?,
        baseline::baseline_b_core_area_cm2()?,
    );
    let mut out = Vec::new();
    for p in prices {
        let name: &'static str = recant_energy::calibrate::PICKS
            .iter()
            .find(|(hz, _, _)| *hz == p.hz)
            .map(|(_, n, _)| *n)
            .ok_or_else(|| format!("{}: not a stage-2 pick", p.name))?;
        let sc = compute_pick(&i, &base, p.hz, name)?;
        let leo = sc
            .seu_cases
            .first()
            .ok_or("no LEO SEU case")?
            .1
            .upsets_per_bit_day;
        let eta = mid_eta(p);
        for c in cases {
            let (k, sh) = run_of(c);
            let area = array_area_cm2(sh.pes)?;
            let rate = 1.0 / run_seconds(k, p);
            let held = ((sh.regs() + sh.link_latches) * WORD_BITS) as f64;
            let rows = baseline::rows_for(c.name)?;
            let rows_b = baseline::rows_b_for(c.name)?;
            for mode in Mode::ALL {
                let e = Ledger::of(k, &sh, p, eta, mode).total();
                let mut b_side = rows_b
                    .iter()
                    .map(|b| versus(k, area, p, e, (b, b_area)))
                    .collect::<Result<Vec<_>, String>>()?;
                let cm2 = (e.0 * rate / flux * 1e4, e.1 * rate / flux * 1e4);
                let mut row = |baseline| OrbitalRow {
                    kernel: c.name,
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    energy_j: e,
                    runs_per_s_per_m2: (flux / e.0, flux / e.1),
                    radiator_cm2: cm2,
                    radiator_g: (grams(cm2.0), grams(cm2.1)),
                    leo_upsets_per_day: held * leo,
                    baseline,
                    baseline_b: std::mem::take(&mut b_side),
                };
                if rows.is_empty() {
                    out.push(row(None));
                }
                for b in &rows {
                    out.push(row(Some(versus(k, area, p, e, (b, a_area))?)));
                }
            }
        }
    }
    Ok(out)
}

fn pair(x: Pair, scale: f64, prec: usize) -> String {
    format!("{:.prec$}..{:.prec$}", x.0 * scale, x.1 * scale)
}

/// App A's markdown section: one table per set, rows in [`rows`]'s order.
pub fn markdown(rows: &[OrbitalRow]) -> String {
    let flux = radiator_flux();
    let mut s = format!(
        "## App A: orbital compute ledger (#42)\n\nRadiator flux {flux:.2} W/m² (ε = {RADIATOR_EMISSIVITY}, T = {RADIATOR_TEMP_K} K, {RADIATOR_FACES} face) [I]; radiator mass at {RADIATOR_AREAL_DENSITY_KG_PER_M2} kg/m² [I]. Area ratio = the array's radiator over Baseline A's at Baseline A's run rate (E_engine / E_A); below 1 the array needs less radiator. `none` where no Baseline A workload does the work. The INT8 GEMM tile is Baseline A's `qgemm` (#26). {COMPRESSION_SCOPE}\n"
    );
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({}), η = {}\n\n| Kernel | Mode | Energy (nJ) | Runs/(s·m²) | Radiator (cm²) | Radiator (mg) | LEO upsets/day | Baseline A | Baseline A runs/(s·m²) | Matched radiator (cm²) | Baseline A radiator (cm²) | Area ratio |\n|---|---|---|---|---|---|---|---|---|---|---|---|",
                r.set, r.label, r.eta
            );
        }
        let b = match &r.baseline {
            None => "none | – | – | – | –".to_string(),
            Some(b) => format!(
                "`{}` | {:.4e} | {} | {:.4} | {}",
                b.workload,
                b.runs_per_s_per_m2,
                pair(b.matched_radiator_cm2, 1.0, 4),
                b.radiator_cm2,
                pair(b.area_ratio, 1.0, 3)
            ),
        };
        let _ = writeln!(
            s,
            "| {} | {} | {} | {:.4e}..{:.4e} | {} | {} | {:.3e} | {b} |",
            r.kernel,
            r.mode.name(),
            pair(r.energy_j, 1e9, 3),
            r.runs_per_s_per_m2.1,
            r.runs_per_s_per_m2.0,
            pair(r.radiator_cm2, 1.0, 4),
            pair(r.radiator_g, 1e3, 3),
            r.leo_upsets_per_day
        );
    }
    markdown_b(&mut s, rows);
    let _ = writeln!(s, "\nAssumptions [I]:\n");
    for (a, t) in [APP_ASSUMPTIONS[0], APP_ASSUMPTIONS[1]] {
        let _ = writeln!(s, "- `assume {a}`: {t}");
    }
    s
}

/// The Baseline B sensitivity table: every row with a Baseline B side.
fn markdown_b(s: &mut String, rows: &[OrbitalRow]) {
    let _ = writeln!(
        s,
        "\n### Baseline B sensitivity (CV32E40P `{BASELINE_B_IMAGE}`, #49)\n\nBaseline B (`baseline_b.tsv`: the gated CV32E40P with the CORE-V SIMD kernels, 500 MHz, ASAP7 RVT TT, full timed gate-level runs) on the same work, at its own run rate; its core is its cell area over its utilization. A sensitivity, not the reference: B / A is Baseline B's energy over Baseline A's; area ratio = the array's radiator over Baseline B's at Baseline B's run rate (E_engine / E_B).\n\n| Set | Label | Kernel | Mode | Energy (nJ) | Baseline A | Baseline B | Baseline B (nJ) | B / A | Baseline B runs/(s·m²) | Matched radiator (cm²) | Baseline B radiator (cm²) | Area ratio vs B |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for r in rows {
        for b in &r.baseline_b {
            let a = r.baseline.as_ref();
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | `{}` | {:.3} | {} | {:.4e} | {} | {:.4} | {} |",
                r.set,
                r.label,
                r.kernel,
                r.mode.name(),
                pair(r.energy_j, 1e9, 3),
                a.map_or("none".into(), |a| format!(
                    "`{}` {:.3}",
                    a.workload,
                    a.energy_j * 1e9
                )),
                b.workload,
                b.energy_j * 1e9,
                a.map_or("–".into(), |a| format!("{:.3}", b.energy_j / a.energy_j)),
                b.runs_per_s_per_m2,
                pair(b.matched_radiator_cm2, 1.0, 4),
                b.radiator_cm2,
                pair(b.area_ratio, 1.0, 3)
            );
        }
    }
}
