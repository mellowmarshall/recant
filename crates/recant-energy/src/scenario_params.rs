use recant_sim::delivery::Segment;
use recant_sim::scenario::FlavorVt;

/// Authoritative Baseline A PicoRV32 OpenROAD ASAP7 place-and-route log (#22).
const BASELINE_A_PNR_LOG: &str = include_str!("../../recant-baseline/tests/data/pnr.log");

/// Parses the OpenROAD `[INFO IFP-0102] Core area: <N> um^2` line and returns
/// the core area in cm² (`1 µm² = 1e-8 cm²`).
pub fn parse_pnr_core_area_cm2(log: &str) -> Result<f64, String> {
    let mut found: Option<f64> = None;
    for line in log.lines() {
        let Some(rest) = line.strip_prefix("[INFO IFP-0102] Core area:") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let num_str = parts
            .next()
            .ok_or_else(|| format!("missing core area value in `{line}`"))?;
        let unit = parts
            .next()
            .ok_or_else(|| format!("missing core area unit in `{line}`"))?;
        if unit != "um^2" || parts.next().is_some() {
            return Err(format!("expected `<area> um^2` in `{line}`"));
        }
        let area_um2: f64 = num_str
            .parse()
            .map_err(|e| format!("invalid core area `{num_str}` in `{line}`: {e}"))?;
        if !area_um2.is_finite() || area_um2 <= 0.0 {
            return Err(format!("non-positive core area {area_um2} in `{line}`"));
        }
        if found.is_some() {
            return Err("multiple `[INFO IFP-0102] Core area:` lines in pnr.log".into());
        }
        found = Some(area_um2 * 1e-8);
    }
    found.ok_or_else(|| "missing `[INFO IFP-0102] Core area:` line in pnr.log".into())
}

/// Baseline A PicoRV32 OpenROAD ASAP7 core area in cm², parsed directly from
/// `crates/recant-baseline/tests/data/pnr.log` (`[Baseline A]`).
pub fn baseline_a_core_area_cm2() -> Result<f64, String> {
    parse_pnr_core_area_cm2(BASELINE_A_PNR_LOG)
}

/// Assumed Recant-Core single-core area multiplier over Baseline A PicoRV32 `[I]`.
pub const RECANT_CORE_AREA_SCALE: f64 = 2.5;

/// Parked node voltage upset tolerance, V `[I]`.
pub const SEU_V_TOL_V: f64 = 0.20;
/// Sensitive silicon collection depth, µm `[I]`.
pub const SEU_COLLECT_DEPTH_UM: f64 = 0.05;
/// Sensitive bit cross-section, cm² `[I]`.
pub const SEU_SENSITIVE_AREA_CM2: f64 = 1.0e-10;
/// Logical data bits per ECC word `[I]`.
pub const SEU_DATA_BITS: u32 = 64;
/// ECC parity bits per word (SEC-DED) `[I]`.
pub const SEU_PARITY_BITS: u32 = 8;
/// Reference LEO particle flux, particles/(cm²·s) `[I]`.
pub const SEU_FLUX_LEO_PER_CM2_S: f64 = 1.0e-2;
/// Reference GEO/SAA particle flux, particles/(cm²·s) `[I]`.
pub const SEU_FLUX_GEO_SAA_PER_CM2_S: f64 = 1.0;
/// LEO scrub interval, seconds `[I]`.
pub const SEU_SCRUB_LEO_S: f64 = 0.1;
/// GEO/SAA scrub interval, seconds `[I]`.
pub const SEU_SCRUB_GEO_S: f64 = 1.0e-3;
/// Scrub operation cost in multiples of total 2LAL ring energy/cycle `[I]`.
pub const SEU_SCRUB_RING_MULT: f64 = 4.0;
/// Supply voltage of the `#16` SRAM buffer DC leakage proxy measurement, V `[I]`.
pub const SEU_SRAM_PROXY_VDD_V: f64 = 0.55;
/// `#16` SRAM `0.55 V` buffer DC leakage (`2.97 pW`), extrapolated as `[I]`
/// proxy to `0.70 V` / `0.60 V` (no committed TSV row at `0.70`/`0.60 V`).
pub const SEU_SRAM_055V_LEAK_PROXY_W: f64 = 2.97e-12;

/// Orbital radiator emissivity `[I]`.
pub const RADIATOR_EMISSIVITY: f64 = 0.90;
/// Orbital radiator rejecting temperature, K `[I]`.
pub const RADIATOR_TEMP_K: f64 = 300.0;
/// Orbital radiator faces (`1.0` single-sided) `[I]`.
pub const RADIATOR_FACES: f64 = 1.0;

/// Step overhead multiplier for Tier A kernel-scale orbital sensitivity `[I]`.
pub const ORBITAL_OVERHEAD_TIER_A: f64 = 2.0;
/// Step overhead multiplier for spill-bound kernel orbital sensitivity `[I]`.
pub const ORBITAL_OVERHEAD_SPILL: f64 = 10.0;

/// Unloaded in-package tank inductor quality factor `[I]`.
pub const STACK_Q_TANK: f64 = 200.0;
/// Per-tier rail capacitance, single-sourced from [`crate::calibrate::BANK_C_REF_F`]
/// (also re-exported as `recant_spice::bank::C_REF`), F `[I]`.
pub use crate::calibrate::BANK_C_REF_F as STACK_TIER_LOAD_F;
/// Inter-tier parasitic capacitance added to `C_tank` per boundary, F `[I]`.
pub const STACK_INTER_TIER_CAP_F: f64 = 2.0e-12;
/// Package capacitance on the tank node, F `[I]`.
pub const STACK_PKG_CAP_F: f64 = 5.0e-12;
/// Package series resistance to tier 1, Ω `[I]`.
pub const STACK_PKG_OHM: f64 = 0.05;
/// Package series inductance to tier 1, H `[I]`.
pub const STACK_PKG_H: f64 = 0.5e-9;
/// Reference harmonic phase margin for tier-to-tier skew, degrees.
pub const STACK_PHASE_MARGIN_DEG: f64 = 2.0;
/// Hybrid-bond inter-tier vertical power-clock segment `[I]`.
pub const STACK_HYBRID_BONDS: Segment = Segment {
    ohm: 0.5,
    henry: 10.0e-12,
    parallel: 100,
};
/// TSV-array inter-tier vertical power-clock segment `[I]`.
pub const STACK_TSV_ARRAY: Segment = Segment {
    ohm: 2.0,
    henry: 50.0e-12,
    parallel: 20,
};

/// Supply voltages rendered in the TID sweep tables, V.
pub const TID_REPORT_VDDS_V: [f64; 2] = [0.70, 0.60];
/// Shift columns rendered in the TID sweep tables, V (subset of [`TID_SHIFTS_V`]).
pub const TID_REPORT_SHIFTS_V: [f64; 3] = [0.0, 0.050, 0.100];

/// Worst-case ASAP7 device thresholds from `#16` SPICE sweeps:
/// `SLVT`, `LVT`, `RVT` (`SS −40 °C` `[SIM]`); `SRAM` (`2·max|V_t| = 0.834 V`
/// worst in `#16`, half-value `0.417 V` `[SIM/I]` — separate `V_tn`/`|V_tp|`
/// and corner not tabulated in `#16`).
pub const ASAP7_FLAVORS: [FlavorVt; 4] = [
    FlavorVt {
        name: "SLVT",
        vtn_v: 0.190,
        vtp_abs_v: 0.212,
    },
    FlavorVt {
        name: "LVT",
        vtn_v: 0.252,
        vtp_abs_v: 0.273,
    },
    FlavorVt {
        name: "RVT",
        vtn_v: 0.320,
        vtp_abs_v: 0.334,
    },
    FlavorVt {
        name: "SRAM",
        vtn_v: 0.417,
        vtp_abs_v: 0.417,
    },
];

/// TID threshold-shift sweep points (V) evaluated against `V_dd >= 2·max|V_t|`.
pub const TID_SHIFTS_V: [f64; 6] = [0.0, 0.025, 0.050, 0.075, 0.100, 0.150];

/// Standard 3D stack tier counts evaluated for power-clock delivery and thermal density.
pub const STACK_TIERS: [u32; 4] = [1, 2, 4, 8];
