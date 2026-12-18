//! Issue #1435 (Refs #586): 9-corner `(SS, TT, FF) × (−40, 25, 125 °C)` `0.70 V`
//! / `0.60 V` switch leakage `Re Z_act` decomposition on
//! [`crate::bank_trap_corners::CORNER_SAFE_BANK`], plus 5 bounding-corner
//! (`TT 25 °C` baseline and `SS`/`FF` × `{−40, 125 °C}`) coupled `η` / `#142 G`
//! using ideal even traps (`bank_even::with_traps`; switched-`C_L` bank not in
//! the coupled loop).
//!
//! **Bank convention.** [`crate::bank_trap_cap::DEFAULT_BANK`] is sized for
//! `TT 25 °C` only; [`crate::bank_trap_corners::CORNER_SAFE_BANK`]
//! (`c_base = 55 pF`, `c_lsb = 1.75 pF`, `nfin_bypass = 4779`, `nfin_lsb = 39`,
//! `#491`) is evaluated in the 9-corner switch `Re Z_act` decomposition across
//! both picks (`10 MHz SRAM 0.70 V` and `1 MHz SRAM 0.60 V`). The 5-corner
//! coupled 8-phase runs compare the plain bank against ideal even traps
//! (`with_traps`); the switched-`C_L` capacitor bank is not in that coupled
//! loop.
//!
//! **Corner model calibration note (`vdd_flavor::fit_corner`).** ASAP7 `SRAM`
//! now fetches Liberty files at `TT 25 °C` and `SS 100 °C` (#2098), so `SS`
//! runs fit their own `dvtshift` at `SS` and only `FF` runs keep the
//! `dvtshift` pair fitted at `TT` (`Case::load_with`). The pinned `#1435` /
//! `#1537` / `#1489` / `#1826` SS tables (`bank_corner_margins_pins.rs`,
//! `bank_corner_real_trap_586.rs`, `bank_corner_frontend_586.rs`) were
//! recorded under the prior TT-fitted shift; re-pinning them is follow-up
//! work.
//!
//! **Exact `Re Z_act` decomposition.** In [`act_series_r_parts`], every branch
//! of `act_y` across node `tp` to ground (`C_base`, bypass switch, ON-array
//! series branches, OFF-array series branches) shares terminal voltage
//! `V_tp = I / Y_act`, and ideal capacitors dissipate zero real power. The
//! total real conductance partitions with zero remainder as
//! `G_act = G_on + G_off_bypass + G_off_array`, giving the exact power-split
//! identity `Re Z_act = on_ohm + off_ohm` (`off_ohm = off_bypass_ohm +
//! off_array_ohm`) matching [`act_series_r`] to machine precision. For
//! counterfactual isolation against `g_off_fin = 0`, `no_leak_ohm` and
//! `loading_cross_ohm = on_ohm - no_leak_ohm` satisfy
//! `total_ohm == no_leak_ohm + off_ohm + loading_cross_ohm`.
//!
//! **Measured physical findings (`ngspice 45.2`):**
//! - **9-corner switch `Re Z_act` (`0.70 V, 10 MHz`):** all 9 corners hold
//!   `<= 2.0 Ω` (`1.0512–1.9990 Ω`, worst at `SS 125 °C` `Bypass@k2`:
//!   `1.998949 Ω` ON + `0.000023 Ω` OFF). At `TT`/`FF 125 °C` the worst state
//!   shifts to `Code(29)`/`Code(27)` (`1.6525`/`1.4080 Ω`), still `92–96 %`
//!   ON-resistance dominated. Because `10 MHz` `R_m(k=2) = 22.736 Ω`,
//!   `r_c26 / R_m` spans `0.0445–0.0868` (`3/9` corners `< 0.06`).
//! - **9-corner switch `Re Z_act` (`0.60 V, 1 MHz`):** `4/9` corners hold
//!   `<= 2.0 Ω` (`TT`/`FF` at `−40`/`25 °C`, `1.2975–1.8173 Ω`). Cold/typical
//!   `SS` fails from ON resistance at `Bypass@k2` (`2.0300` / `2.2601 Ω`,
//!   `100 %` ON). All three `125 °C` corners fail from pure OFF-switch leakage
//!   at `Code(0)@k2` (`17.4124 Ω` `SS`, `27.6391 Ω` `TT`, `39.8547 Ω` `FF`,
//!   `0.0000 Ω` ON; `32.5 %` bypass OFF + `67.5 %` array OFF). All 9 corners
//!   keep `r_c26 / R_m < 0.06` (`0.0055–0.0560`, `R_m(k=2) = 227.36 Ω`).
//! - **Why fin upsizing worsens `0.60 V 125 °C` while `C_base` scaling reduces
//!   it (diagnostic only, no redesign adopted):** scaling fins `1× -> 2× -> 4×`
//!   halves `Bypass` `Re Z_on` (`2.527 -> 0.632 Ω` `SS`, `1.643 -> 0.411 Ω`
//!   `FF`) yet nearly quadruples worst `Re Z_act` at `Code(0)@k2` (`17.41 ->
//!   68.37 Ω` `SS`, `27.64 -> 108.02 Ω` `TT`, `39.85 -> 154.59 Ω` `FF`)
//!   because `G_off` grows linearly with off-switch fins. Scaling `C_base`
//!   `1× -> 2× -> 4× -> 5×` (`55 -> 275 pF`, fixed fins) shrinks `Code(0)@k2`
//!   as `1/C_base²` (`3.99×`, `15.92–15.94×`, `24.86–24.89×`), down to
//!   `0.699 / 1.111 / 1.603 Ω` at `5×` (`FF 125 °C` drops below `2 Ω` at
//!   `1.643 Ω` `Bypass`; `SS`/`TT 125 °C` hit `Bypass` `Re Z_on = 2.527 / 2.022 Ω`).
//! - **5 bounding-corner coupled `η` and `#142 G` (ideal even traps, `Random`,
//!   `after_waves = 0`, `ramp/40`, `6` coupled waves; switched-`C_L` bank not in
//!   the coupled loop):**
//!   - `10 MHz SRAM 0.70 V`: all 5 corners pass `functional = [true, true, true]`
//!     (`used`: `0.8103–0.9162` plain -> `0.5134–0.6967` trapped). `kept0` spans
//!     `1.3961–12.9566 pt`, `G` spans `0.9432–0.9905` (`Each`) and
//!     `0.9343–0.9906` (`Shared`), lowest at `FF −40 °C` (`0.9343`, tied with
//!     `TT 25 °C`).
//!   - `1 MHz SRAM 0.60 V`: `TT 25 °C`, `SS −40 °C`, and `FF −40 °C` pass
//!     `functional = [true, true, true]` (`kept0 = 3.0626–4.4777 pt`, worst `G`
//!     at `SS −40 °C`: `0.9562–0.9707` `Each`, `0.9507–0.9539` `Shared`). At
//!     `125 °C` (`SS 125 °C` and `FF 125 °C`), `1 µs` subthreshold leakage drives
//!     `kept0` to `51.3079` and `63.7200 pt` (`u_eta_lo = 0.9036 / 0.8510`); the
//!     plain (untrapped) coupled 8-phase deck FAILS `functional()` (`used =
//!     1.0065 / 1.2052`), whereas ideal even traps rescue coupled functionality
//!     (`func = [true, false, true]`, `used = 0.7409 / 0.8277`). Because every
//!     phase replaces positive net energy at `125 °C`, `Drivers::Each ==
//!     Drivers::Shared` identically on both `1 MHz 125 °C` corners. Caveat: `G`
//!     on these two `1 MHz 125 °C` corners (`0.9966–1.0001`, with `FF 125 °C`
//!     `Each_hi`/`Shared_hi` = `1.000116 > 1.0`) is measured relative to a
//!     non-functional plain baseline and is therefore not a valid design `G`.

use crate::bank::{Cx, Design};
use crate::bank_even::EVENS;
use crate::bank_trap_cap::{
    CONTACT_OHM_FIN, CapAct, CapBank, CapCode, SwitchUnit, act_series_r, switch_y,
};
use crate::bank_trap_corners::CornerSwitch;
use crate::vdd_flavor::Cond;

const fn cnd(corner: &'static str, temp: f64) -> Cond {
    Cond { corner, temp }
}

/// The 9 switch characterization corners ordered `(SS, TT, FF) × (−40, 25, 125 °C)`.
pub const SWITCH_CORNERS: [Cond; 9] = [
    cnd("SS", -40.0),
    cnd("SS", 25.0),
    cnd("SS", 125.0),
    cnd("TT", -40.0),
    Cond::TYPICAL,
    cnd("TT", 125.0),
    cnd("FF", -40.0),
    cnd("FF", 25.0),
    cnd("FF", 125.0),
];

/// The 5 bounding PVT corners for coupled 8-phase `η` and `#142 G`:
/// `TT 25 °C` baseline plus the 4 extreme process/temperature corners.
pub const BOUNDING_CORNERS: [Cond; 5] = [
    Cond::TYPICAL,
    cnd("SS", -40.0),
    cnd("SS", 125.0),
    cnd("FF", -40.0),
    cnd("FF", 125.0),
];

/// Switched-`C_L` series resistance target ceiling, Ω.
pub const MAX_SERIES_R_OHM: f64 = 2.0;

/// Pre-biased `0 ppm` (`Code(26)`) switch series resistance ratio limit `r_c26 / R_m(k=2)`.
pub const MAX_RC26_OVER_RM: f64 = 0.06;

/// Pinned live `.op`/`.ac` 1-fin switch measurements in natural sub-units
/// `[r_on (Ω·fin), c_on (aF/fin), c_off (aF/fin), g_off (nS/fin), i_off_vdd (pA/fin)]`
/// across [`SWITCH_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_SWITCH_MEAS: [[[f64; 5]; 9]; 2] = [
    [
        [7448.579, 20.47002, 9.570000, 7.92855e-5, 3.17033],
        [8344.731, 20.12831, 9.570002, 5.57142e-3, 3.66748],
        [9555.032, 19.72286, 9.570203, 0.5680634, 33.19578],
        [6092.086, 23.63984, 10.22250, 1.07813e-4, 4.23184],
        [6801.759, 23.18882, 10.22250, 9.44699e-3, 4.92307],
        [7799.588, 22.63675, 10.22278, 0.9022533, 52.33303],
        [5024.106, 28.31113, 10.87500, 1.50605e-4, 6.00167],
        [5596.434, 27.66694, 10.87500, 1.45479e-2, 6.94460],
        [6433.864, 26.85204, 10.87537, 1.302078, 75.93085],
    ],
    [
        [9701.579, 19.67751, 9.570000, 7.92855e-5, 2.00722],
        [10800.82, 19.29999, 9.570002, 5.57142e-3, 2.39387],
        [12075.57, 18.90658, 9.570203, 0.5680634, 30.17684],
        [7718.527, 22.59568, 10.22250, 1.07813e-4, 2.68719],
        [8590.689, 22.08957, 10.22250, 9.44699e-3, 3.24826],
        [9665.431, 21.54891, 10.22278, 0.9022533, 47.83989],
        [6200.535, 26.82295, 10.87500, 1.50605e-4, 3.82239],
        [6917.897, 26.07591, 10.87500, 1.45479e-2, 4.61109],
        [7852.357, 25.25479, 10.87537, 1.302078, 69.48258],
    ],
];

const BP: CapCode = CapCode::Bypass;
const fn cd(c: u32) -> CapCode {
    CapCode::Code(c)
}

/// Pinned worst [`CapCode`] (all reached at harmonic `k = 2`) across
/// [`SWITCH_CORNERS`] on `CORNER_SAFE_BANK`, `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_SWITCH_WORST_CODE: [[CapCode; 9]; 2] = [
    [BP, BP, BP, BP, BP, cd(29), BP, BP, cd(27)],
    [BP, BP, cd(0), BP, cd(29), cd(0), BP, cd(27), cd(0)],
];

/// Pinned `CORNER_SAFE_BANK` worst `Re Z_act` split and `Code(26)` ratio:
/// `[worst_r_ohm, worst_on_ohm, worst_off_ohm, r_c26_ohm, r_c26_over_rm]`
/// across [`SWITCH_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_SWITCH_REZ: [[[f64; 5]; 9]; 2] = [
    [
        [1.558424, 1.558424, 0.000000, 1.500945, 0.066015],
        [1.745869, 1.745869, 0.000000, 1.681769, 0.073968],
        [1.998972, 1.998949, 0.000023, 1.973471, 0.086798],
        [1.274662, 1.274662, 0.000000, 1.227602, 0.053993],
        [1.423121, 1.423121, 0.000000, 1.371286, 0.060312],
        [1.652536, 1.583195, 0.069341, 1.648664, 0.072512],
        [1.051232, 1.051232, 0.000000, 1.012336, 0.044525],
        [1.170970, 1.170969, 0.000000, 1.128825, 0.049648],
        [1.407950, 1.300383, 0.107566, 1.407771, 0.061917],
    ],
    [
        [2.030040, 2.030040, 0.000000, 1.956632, 0.008606],
        [2.260053, 2.260053, 0.000000, 2.225320, 0.009787],
        [17.412437, 0.000000, 17.412437, 7.302981, 0.032120],
        [1.615090, 1.615090, 0.000000, 1.556798, 0.006847],
        [1.817255, 1.744751, 0.072505, 1.812634, 0.007972],
        [27.639100, 0.000000, 27.639100, 9.678575, 0.042569],
        [1.297453, 1.297453, 0.000000, 1.250953, 0.005502],
        [1.518887, 1.398810, 0.120077, 1.518881, 0.006680],
        [39.854735, 0.000000, 39.854735, 12.734619, 0.056010],
    ],
];

/// Pinned trapped 8-rail `C_T V_dd²` energy basis, J (`[10 MHz 0.70 V, 1 MHz 0.60 V]`).
pub const PINNED_CT_V2: [f64; 2] = [1.58237333e-10, 1.16256000e-10];

const OK3: [bool; 3] = [true; 3];
const RESCUED: [bool; 3] = [true, false, true];

/// Pinned `outcome.functional()` flags `[block, plain_coupled, trapped_coupled]`
/// across [`BOUNDING_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_FUNCTIONAL: [[[bool; 3]; 5]; 2] =
    [[OK3; 5], [OK3, OK3, RESCUED, OK3, RESCUED]];

/// Pinned `outcome.used()` tolerance fractions `[block, plain_coupled, trapped_coupled]`
/// across [`BOUNDING_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_USED: [[[f64; 3]; 5]; 2] = [
    [
        [0.3928, 0.9162, 0.5412],
        [0.4095, 0.8598, 0.5134],
        [0.3985, 0.8364, 0.6122],
        [0.3896, 0.9024, 0.5482],
        [0.3936, 0.8103, 0.6967],
    ],
    [
        [0.3731, 0.8939, 0.5463],
        [0.4053, 0.8395, 0.4967],
        [0.3729, 1.0065, 0.7409],
        [0.3726, 0.8651, 0.5201],
        [0.3722, 1.2052, 0.8277],
    ],
];

/// Pinned base block energy `[del0_j, kept0_pt]` across [`BOUNDING_CORNERS`],
/// `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_BLOCK: [[[f64; 2]; 5]; 2] = [
    [
        [1.05895616e-14, 1.396126],
        [1.00877740e-14, 1.527414],
        [1.07068724e-14, 8.805759],
        [1.11911233e-14, 1.402785],
        [1.23131203e-14, 12.956618],
    ],
    [
        [7.73061235e-15, 4.477728],
        [7.26023616e-15, 3.062576],
        [1.32079384e-14, 51.307862],
        [8.00856673e-15, 4.466388],
        [1.87017618e-14, 63.719961],
    ],
];

/// Pinned plain (untrapped) coupled 8-phase `η`, `[Each, Shared] × [lo, hi]`,
/// across [`BOUNDING_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_U_ETA: [[[[f64; 2]; 2]; 5]; 2] = [
    [
        [[0.97619003, 0.98788745], [0.98567287, 0.99025816]],
        [[0.97537518, 0.98768387], [0.98557316, 0.99023336]],
        [[0.97429184, 0.98741328], [0.97860694, 0.98849206]],
        [[0.97658464, 0.98798611], [0.98564471, 0.99025113]],
        [[0.97174487, 0.98677775], [0.97380213, 0.98729207]],
    ],
    [
        [[0.97431476, 0.98639745], [0.98202469, 0.98832494]],
        [[0.97387847, 0.98628833], [0.98342020, 0.98867376]],
        [[0.90358851, 0.96871808], [0.90358851, 0.96871808]],
        [[0.97472526, 0.98649972], [0.98201587, 0.98832237]],
        [[0.85101655, 0.95558177], [0.85101655, 0.95558177]],
    ],
];

/// Pinned trapped coupled 8-phase `η`, `[Each, Shared] × [lo, hi]`,
/// across [`BOUNDING_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_T_ETA: [[[[f64; 2]; 2]; 5]; 2] = [
    [
        [[0.97477408, 0.98631685], [0.98387305, 0.98859160]],
        [[0.97415747, 0.98616387], [0.98376601, 0.98856600]],
        [[0.97307678, 0.98589387], [0.97698941, 0.98687203]],
        [[0.97520379, 0.98642072], [0.98383535, 0.98857861]],
        [[0.97023069, 0.98517737], [0.97233081, 0.98570240]],
    ],
    [
        [[0.97261962, 0.98436795], [0.97978150, 0.98615843]],
        [[0.97216422, 0.98425527], [0.98113790, 0.98649869]],
        [[0.90269207, 0.96686471], [0.90269207, 0.96686471]],
        [[0.97291921, 0.98444102], [0.97975606, 0.98615023]],
        [[0.85110773, 0.95392882], [0.85110773, 0.95392882]],
    ],
];

/// Pinned coupled `#142 G` (`bank_anchor::coupled_g`), `[Each, Shared] × [lo, hi]`,
/// across [`BOUNDING_CORNERS`], `[10 MHz 0.70 V, 1 MHz 0.60 V]`.
pub const PINNED_COUPLED_G: [[[[f64; 2]; 2]; 5]; 2] = [
    [
        [[0.943186, 0.963867], [0.934309, 0.940182]],
        [[0.947785, 0.970384], [0.937571, 0.942645]],
        [[0.985128, 0.989432], [0.983990, 0.985437]],
        [[0.943297, 0.964433], [0.934280, 0.940072]],
        [[0.988916, 0.990497], [0.988950, 0.990643]],
    ],
    [
        [[0.966404, 0.976508], [0.963041, 0.965487]],
        [[0.956156, 0.970677], [0.950709, 0.953882]],
        [[0.996607, 0.998531], [0.996607, 0.998531]],
        [[0.965815, 0.974827], [0.962878, 0.965184]],
        [[0.997581, 1.000116], [0.997581, 1.000116]],
    ],
];

/// Exact ON/OFF decomposition of `Re Z_act(ω) = Re(1 / act_y(act, ω))`, Ω.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActSeriesRParts {
    /// Exact total `Re(1 / act_y(act, ω))`, Ω.
    pub total_ohm: f64,
    /// Exact ON-switch dissipation share `G_on / |Y_act|^2`, Ω.
    pub on_ohm: f64,
    /// Exact OFF-switch leakage share `(G_off_bypass + G_off_array) / |Y_act|^2`, Ω.
    pub off_ohm: f64,
    /// Bypass-switch OFF-leakage sub-share `G_off_bypass / |Y_act|^2`, Ω.
    pub off_bypass_ohm: f64,
    /// OFF-array switch leakage sub-share `G_off_array / |Y_act|^2`, Ω.
    pub off_array_ohm: f64,
    /// Counterfactual `Re Z_act` with `g_off_fin = 0`, Ω.
    pub no_leak_ohm: f64,
    /// Exact denominator/susceptance loading cross-term `on_ohm - no_leak_ohm`, Ω.
    pub loading_cross_ohm: f64,
}

/// Exact ON-switch vs OFF-switch leakage decomposition matching
/// [`crate::bank_trap_cap::act_series_r`] with zero omitted cross-terms.
pub fn act_series_r_parts(act: CapAct<'_>, w: f64) -> ActSeriesRParts {
    let max_c = act.bank.max_code();
    let (bp_on, c_on) = match act.code {
        CapCode::Bypass => (true, 0),
        CapCode::Code(c) => (false, c.min(max_c)),
    };
    let branch = |cnt: u32, on: bool| {
        if cnt == 0 {
            return Cx::default();
        }
        let yc = Cx::new(0.0, w * cnt as f64 * act.bank.c_lsb);
        let ys = switch_y(act.sw, cnt * act.bank.nfin_lsb, on, w);
        let sum = yc + ys;
        if sum.abs() == 0.0 {
            Cx::default()
        } else {
            (yc * ys) / sum
        }
    };
    let y_bp = switch_y(act.sw, act.bank.nfin_bypass, bp_on, w);
    let (y_on, y_off) = (branch(c_on, true), branch(max_c - c_on, false));
    let y = Cx::new(0.0, w * act.bank.c_base) + y_bp + y_on + y_off;
    let y2 = y.re * y.re + y.im * y.im;
    let sc = if y2 > 0.0 { 1.0 / y2 } else { 0.0 };
    let (g_on, g_bp, g_arr) = if bp_on {
        (y_bp.re, 0.0, y_off.re)
    } else {
        (y_on.re, y_bp.re, y_off.re)
    };
    let (on_ohm, off_bypass_ohm, off_array_ohm) = (g_on * sc, g_bp * sc, g_arr * sc);
    let sw0 = SwitchUnit {
        g_off_fin: 0.0,
        ..*act.sw
    };
    let no_leak_ohm = act_series_r(CapAct::new(act.bank, &sw0, act.code), w);
    ActSeriesRParts {
        total_ohm: y.re * sc,
        on_ohm,
        off_ohm: off_bypass_ohm + off_array_ohm,
        off_bypass_ohm,
        off_array_ohm,
        no_leak_ohm,
        loading_cross_ohm: on_ohm - no_leak_ohm,
    }
}

/// Worst `(code, k, ActSeriesRParts)` across all `257` states (`Bypass` and
/// `0..=max_code`) and `k ∈ {2, 4, 6}` of `d`.
pub fn max_act_series_r_parts(
    bank: &CapBank,
    sw: &SwitchUnit,
    d: &Design,
) -> (CapCode, usize, ActSeriesRParts) {
    let mut best = (
        CapCode::Bypass,
        EVENS[0],
        act_series_r_parts(CapAct::new(bank, sw, CapCode::Bypass), d.w(EVENS[0])),
    );
    for &k in &EVENS {
        let w = d.w(k);
        for code in std::iter::once(CapCode::Bypass).chain((0..=bank.max_code()).map(CapCode::Code))
        {
            let p = act_series_r_parts(CapAct::new(bank, sw, code), w);
            if p.total_ohm > best.2.total_ohm {
                best = (code, k, p);
            }
        }
    }
    best
}

/// Evaluated 1-corner switch `.op`/`.ac` and `Re Z_act` decomposition row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerSwitchRow {
    /// Process and temperature corner.
    pub cond: Cond,
    /// Measured 1-fin switch unit and DC leakage.
    pub cs: CornerSwitch,
    /// Worst digital code over `Bypass` and `0..=255`.
    pub worst_code: CapCode,
    /// Even harmonic `k ∈ {2, 4, 6}` of worst `Re Z_act`.
    pub worst_k: usize,
    /// Exact `Re Z_act` split at `(worst_code, worst_k)`.
    pub worst: ActSeriesRParts,
    /// Exact `Re Z_act` split at `Code(26), k = 2`.
    pub c26: ActSeriesRParts,
    /// Ratio `c26.total_ohm / R_m(k = 2)`.
    pub r_c26_over_rm: f64,
    /// Whether `worst.total_ohm <= MAX_SERIES_R_OHM` (`2.0 Ω`).
    pub pass_2ohm: bool,
    /// Whether `r_c26_over_rm < MAX_RC26_OVER_RM` (`0.06`).
    pub pass_rc26_rm: bool,
}

impl CornerSwitchRow {
    /// Compact `[worst_r, worst_on, worst_off, r_c26, r_c26_over_rm]` tuple matching [`PINNED_SWITCH_REZ`].
    pub const fn rez_row(&self) -> [f64; 5] {
        [
            self.worst.total_ohm,
            self.worst.on_ohm,
            self.worst.off_ohm,
            self.c26.total_ohm,
            self.r_c26_over_rm,
        ]
    }
}

/// Evaluate `bank` on a measured [`CornerSwitch`] at design `d`.
pub fn eval_corner_switch(
    cond: Cond,
    bank: &CapBank,
    cs: CornerSwitch,
    d: &Design,
) -> CornerSwitchRow {
    let (worst_code, worst_k, worst) = max_act_series_r_parts(bank, &cs.sw, d);
    let c26 = act_series_r_parts(CapAct::new(bank, &cs.sw, CapCode::Code(26)), d.w(2));
    let rm2 = d.res.iter().find(|r| r.k == 2).expect("k=2 trap").rm;
    let r_c26_over_rm = c26.total_ohm / rm2;
    CornerSwitchRow {
        cond,
        cs,
        worst_code,
        worst_k,
        worst,
        c26,
        r_c26_over_rm,
        pass_2ohm: worst.total_ohm <= MAX_SERIES_R_OHM,
        pass_rc26_rm: r_c26_over_rm < MAX_RC26_OVER_RM,
    }
}

/// Diagnostic scaling probe for fin upsizing or `C_base` scaling on `bank`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScalingProbe {
    /// Worst digital code at this scaling.
    pub worst_code: CapCode,
    /// Worst even harmonic `k` at this scaling.
    pub worst_k: usize,
    /// Exact `Re Z_act` split at `(worst_code, worst_k)`.
    pub worst: ActSeriesRParts,
    /// Exact `Re Z_act` split at `Bypass, k = 2` (ON-dominated).
    pub bypass_k2: ActSeriesRParts,
    /// Exact `Re Z_act` split at `Code(0), k = 2` (OFF-leakage-dominated).
    pub code0_k2: ActSeriesRParts,
}

/// Diagnostic scaling probe applying `fin_scale` to `nfin_bypass`/`nfin_lsb`
/// and `cbase_scale` to `c_base` on `bank` (diagnostic only, no redesign).
pub fn probe_scaling(
    bank: &CapBank,
    sw: &SwitchUnit,
    d: &Design,
    fin_scale: u32,
    cbase_scale: f64,
) -> ScalingProbe {
    let scaled = CapBank {
        c_base: bank.c_base * cbase_scale,
        nfin_bypass: bank.nfin_bypass * fin_scale,
        nfin_lsb: bank.nfin_lsb * fin_scale,
        ..*bank
    };
    let (worst_code, worst_k, worst) = max_act_series_r_parts(&scaled, sw, d);
    let w2 = d.w(2);
    ScalingProbe {
        worst_code,
        worst_k,
        worst,
        bypass_k2: act_series_r_parts(CapAct::new(&scaled, sw, CapCode::Bypass), w2),
        code0_k2: act_series_r_parts(CapAct::new(&scaled, sw, CapCode::Code(0)), w2),
    }
}

/// Measured bounding-corner coupled 8-phase `η` and `#142 G` point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerCoupledG {
    /// Process and temperature corner.
    pub cond: Cond,
    /// `outcome.functional()` for `[block, plain_coupled, trapped_coupled]`.
    pub functional: [bool; 3],
    /// Worst tolerance usage `outcome.used()` for `[block, plain_coupled, trapped_coupled]`.
    pub used: [f64; 3],
    /// Base 8-phase `Random` block delivered energy per cycle, J.
    pub del0_j: f64,
    /// Base 8-phase `Random` block kept share `100 * kept0 / del0`, points.
    pub kept0_pt: f64,
    /// 8-rail `C_T V_dd²` energy basis of the trapped design, J.
    pub ct_v2_j: f64,
    /// Plain (untrapped) coupled 8-phase `η`, `[Each, Shared] × [lo, hi]`.
    pub u_eta: [[f64; 2]; 2],
    /// Trapped coupled 8-phase `η`, `[Each, Shared] × [lo, hi]`.
    pub t_eta: [[f64; 2]; 2],
    /// Coupled `#142 G` (`bank_anchor::coupled_g`), `[Each, Shared] × [lo, hi]`.
    pub g: [[f64; 2]; 2],
}

/// Reconstruct SI [`CornerSwitch`] from a [`PINNED_SWITCH_MEAS`] sub-unit row.
pub const fn corner_switch_of(row: [f64; 5]) -> CornerSwitch {
    CornerSwitch {
        sw: SwitchUnit {
            r_on_fin: row[0],
            c_on_fin: row[1] * 1e-18,
            c_off_fin: row[2] * 1e-18,
            g_off_fin: row[3] * 1e-9,
            r_contact_fin: CONTACT_OHM_FIN,
        },
        i_off_vdd_fin: row[4] * 1e-12,
    }
}

/// Reconstruct pinned [`CornerCoupledG`] for `(pick, corner_idx)`.
pub const fn pinned_coupled(pick: usize, ci: usize) -> CornerCoupledG {
    let blk = PINNED_COUPLED_BLOCK[pick][ci];
    CornerCoupledG {
        cond: BOUNDING_CORNERS[ci],
        functional: PINNED_COUPLED_FUNCTIONAL[pick][ci],
        used: PINNED_COUPLED_USED[pick][ci],
        del0_j: blk[0],
        kept0_pt: blk[1],
        ct_v2_j: PINNED_CT_V2[pick],
        u_eta: PINNED_COUPLED_U_ETA[pick][ci],
        t_eta: PINNED_COUPLED_T_ETA[pick][ci],
        g: PINNED_COUPLED_G[pick][ci],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor as ba;
    use crate::bank_cosim_run::design;
    use crate::bank_even::with_traps;
    use crate::bank_one_mhz as om;
    use crate::bank_trace::Stage;
    use crate::bank_trap_corners::{CORNER_SAFE_BANK, max_act_series_r};
    use crate::coupled_steady::KEPT_G;

    fn assert_parts_exact(sw: &SwitchUnit, code: CapCode, w: f64) -> ActSeriesRParts {
        let act = CapAct::new(&CORNER_SAFE_BANK, sw, code);
        let (exact, p) = (act_series_r(act, w), act_series_r_parts(act, w));
        let tol = 1e-13 * exact.abs().max(1.0);
        assert!((p.total_ohm - exact).abs() <= tol);
        assert!((p.on_ohm + p.off_ohm - p.total_ohm).abs() <= tol);
        assert!((p.off_bypass_ohm + p.off_array_ohm - p.off_ohm).abs() <= tol);
        assert!((p.no_leak_ohm + p.off_ohm + p.loading_cross_ohm - p.total_ohm).abs() <= tol);
        assert!(p.on_ohm >= 0.0 && p.off_ohm >= 0.0);
        p
    }

    fn assert_mat_close(a: [[f64; 2]; 2], b: [[f64; 2]; 2], tol: f64) {
        for (ra, rb) in a.iter().zip(&b) {
            for (x, y) in ra.iter().zip(rb) {
                assert!((x - y).abs() < tol, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn act_series_r_parts_matches_exact_formula_and_pinned_9corner_rows() {
        let stage = Stage::of_data().unwrap();
        let ds = [0, 1].map(|p| with_traps(&design(p, &stage), om::CM));
        for (pick, d) in ds.iter().enumerate() {
            for (ci, &cond) in SWITCH_CORNERS.iter().enumerate() {
                let cs = corner_switch_of(PINNED_SWITCH_MEAS[pick][ci]);
                for &k in &EVENS {
                    let w = d.w(k);
                    let bp = assert_parts_exact(&cs.sw, BP, w);
                    let c0 = assert_parts_exact(&cs.sw, cd(0), w);
                    let _ = (
                        assert_parts_exact(&cs.sw, cd(26), w),
                        assert_parts_exact(&cs.sw, cd(255), w),
                    );
                    assert_eq!(bp.off_bypass_ohm, 0.0);
                    assert_eq!(
                        (c0.on_ohm, c0.no_leak_ohm, c0.loading_cross_ohm),
                        (0.0, 0.0, 0.0)
                    );
                }
                let row = eval_corner_switch(cond, &CORNER_SAFE_BANK, cs, d);
                let (wc, wk, wr) = max_act_series_r(&CORNER_SAFE_BANK, &cs.sw, d);
                assert_eq!((row.worst_code, row.worst_k), (wc, wk));
                assert_eq!((wc, wk), (PINNED_SWITCH_WORST_CODE[pick][ci], 2));
                assert!((row.worst.total_ohm - wr).abs() <= 1e-13 * wr.max(1.0));
                for (a, b) in row.rez_row().into_iter().zip(PINNED_SWITCH_REZ[pick][ci]) {
                    assert!((a - b).abs() < 1e-5, "pick {pick} {cond:?}: {a} vs {b}");
                }
                assert_eq!(
                    row.pass_2ohm,
                    pick == 0 || (cond.corner != "SS" && cond.temp <= 25.0)
                );
                assert!(pick == 0 || row.pass_rc26_rm);
            }
        }
        let sw_ff = corner_switch_of(PINNED_SWITCH_MEAS[1][8]).sw;
        for &k in &EVENS {
            for c in 0..=CORNER_SAFE_BANK.max_code() {
                assert_parts_exact(&sw_ff, cd(c), ds[1].w(k));
            }
        }
        let p0 = assert_parts_exact(
            &SwitchUnit {
                g_off_fin: 0.0,
                ..sw_ff
            },
            cd(26),
            ds[1].w(2),
        );
        assert_eq!((p0.off_ohm, p0.loading_cross_ohm), (0.0, 0.0));
    }

    #[test]
    fn fin_upsizing_worsens_and_cbase_scaling_reduces_060_125c_rez() {
        let d1 = with_traps(&design(1, &Stage::of_data().unwrap()), om::CM);
        for ci in [2usize, 5, 8] {
            let sw = corner_switch_of(PINNED_SWITCH_MEAS[1][ci]).sw;
            let f = [1, 2, 4].map(|s| probe_scaling(&CORNER_SAFE_BANK, &sw, &d1, s, 1.0));
            let on = f.map(|p| p.bypass_k2.on_ohm);
            let off = f.map(|p| p.code0_k2.off_ohm);
            let tot = f.map(|p| p.worst.total_ohm);
            assert!(on[0] > on[1] && on[1] > on[2]);
            assert!(off[0] < off[1] && off[1] < off[2]);
            assert!(tot[0] < tot[1] && tot[1] < tot[2] && tot[2] / tot[0] > 3.8);
            let c = [1.0, 2.0, 4.0, 5.0].map(|s| {
                probe_scaling(&CORNER_SAFE_BANK, &sw, &d1, 1, s)
                    .code0_k2
                    .off_ohm
            });
            assert!((c[0] / c[1] - 4.0).abs() < 0.05);
            assert!((c[0] / c[2] - 16.0).abs() < 0.15);
            assert!((c[0] / c[3] - 25.0).abs() < 0.25);
        }
    }

    #[test]
    fn pinned_bounding_corner_coupled_g_invariants() {
        for (pick, &kept_g) in KEPT_G.iter().enumerate() {
            let tt = pinned_coupled(pick, 0);
            assert!((tt.kept0_pt - ba::BLOCK_KEPT_PT[pick]).abs() < 1e-4);
            assert_mat_close(tt.g, kept_g, 1e-4);
            for ci in 0..BOUNDING_CORNERS.len() {
                let r = pinned_coupled(pick, ci);
                let k0 = r.kept0_pt * 1e-2 * r.del0_j;
                assert_mat_close(
                    ba::coupled_g(r.u_eta, r.t_eta, r.del0_j, k0, r.ct_v2_j),
                    r.g,
                    1e-5,
                );
                assert_eq!(r.functional, r.used.map(|u| u <= 1.0));
                if pick == 1 && r.cond.temp == 125.0 {
                    assert_eq!(
                        (r.functional, r.u_eta[0], r.t_eta[0]),
                        ([true, false, true], r.u_eta[1], r.t_eta[1])
                    );
                } else {
                    assert_eq!(r.functional, [true; 3]);
                }
            }
        }
    }
}
