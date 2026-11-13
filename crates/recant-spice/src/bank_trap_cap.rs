//! A physical switched series-capacitance (`C_L`) trim actuator for the
//! even-harmonic traps, and intentional `+12 %` reading bias (issue #478;
//! ideal `L_m` trim: [`crate::bank_trap_trim`], deck:
//! [`crate::bank_trap_cap_run`]).
//!
//! **Physics and sign.** In [`crate::bank::Design::shifted`], `ppm < 0`
//! (warming a negative-TCF resonator, e.g. `−286 ppm`) increases `L_m` and
//! lowers every series resonance `f_s` below its clock harmonic `k f_0`. A
//! two-terminal BVD trap (`C_0` in parallel with `R_m`–`L_m`–`C_m`) in series
//! with an actuator impedance `Z_act(ω)` has pulled series resonance
//! `ω_pulled / ω_s ≈ √(1 + ω C_m x_act / (1 + ω C_0 x_act))` where
//! `x_act = −Im Z_act(ω) ≥ 0` (`C_m / (2 (C_0 + C_L))` for a pure capacitor):
//! series capacitance pulls `f_s` **up only**, covering `ppm ≤ 0` (`0 ppm`
//! uses a closed bypass switch `S_bp` across `C_base`). Positive resonator
//! drift (`ppm > 0`, e.g. `+286 ppm`) sits above `k f_0` already and clamps
//! at [`CapCode::Bypass`] (`2.010 mV` mean / `2.093 mV` worst `k = 2` on `φ2`,
//! `+0.38×` of `2°` at `10 MHz`, exceeding the `0.34×` even budget `[I]`)
//! unless the traps' nominal `L_m` is pre-biased high (`f_s` set low by
//! [`PREBIAS_PPM`], `500 ppm`, `L_m` raised by `1000 ppm`), which rescues
//! `+286 ppm` inside `0.34×` `[I]` at `10 MHz` (`≤ +0.21×` single-rail, `≤ +0.33×`
//! 8-rail `Error::Evens`, and `+0.35×`/`+0.343×` on `1 MHz` phase-2 `Evens` when
//! `+12 %` bias clamps at `Code(255)`) at the cost of `Code(26)` (`100.5 pF/trap`)
//! active at `0 ppm`.
//!
//! **Intentional `+12 %` reading bias.** At `2ω` the rest of the rail is
//! capacitive (`B_0 > 0`), so `|Y_rail(u)|²` (`u = X_m / R_m`) has nonzero
//! slope `−2 B_0 G_m < 0` at `u = 0` and reaches its peak near `+34 ppm`
//! (`0.12 × 286 ppm`) `[model: k = 2 within −0.31 to +0.89 % of SPICE,
//! k = 2, 4, 6 within −1.17 to +3.18 %, motional + switch loss within −0.62
//! to −0.35 %]`. Scaling the temperature reading by `1 + 0.12`
//! ([`BIAS_12_PCT`]) places `0 %` reading error at `+33.1 ppm` (`Code(58)`,
//! lowering `φ2` SPICE mean `|V_2|` from `1.204` to `1.193 mV` and worst
//! `k = 2` from `1.378` to `1.334 mV`) and centers `±25 %` reading error at
//! `−44.9` and `+113.4 ppm` (`Code(87)` and `Code(40)`), cutting the worst
//! `φ2` `|V_2|` across `±25 %` from `1.422` to `1.362 mV` (mean) and from
//! `1.584` to `1.477 mV` (worst `k = 2` cycle).
//!
//! **Actuator bank, ASAP7 switches, and area `[I]`.** [`DEFAULT_BANK`] places
//! fixed `C_base = 55 pF` in parallel with a bypass NMOS (`3600` fins) and an
//! 8-bit binary NMOS-switched array (`255 × 1.75 pF`, `c_max = 501.25 pF`,
//! `30` fins per unit cell) from the trap's ground-side electrode `tp` (`|v| <
//! 15 mV`) to `VSS`: on calibrated ASAP7 `0.70 V, 25 °C` TT BSIM-CMG OSDI
//! cards (`Flavor::Sram`: `R_on = 6801.8 Ω·fin` including `107.9 Ω·fin`
//! contact, `C_on = 23.19 aF/fin`, `C_off = 10.22 aF/fin`, `G_off = 0.0094
//! nS/fin` vs `Flavor::Lvt` `5353.3 Ω·fin` and `2.8911 nS/fin`), every state
//! (`Bypass` and `0..=255`) holds `Re Z_act ≤ 1.889 Ω ≤ 2.0 Ω` `[I]`, engages
//! `3.336 nF` (`Code(48)`, `139.0 pF/trap`) or `3.000 nF` with `+12 %` bias
//! (`Code(40)`, `125.0 pF/trap`) out of `12.030 nF` installed across `24`
//! traps, adds `1.65–2.14 fJ/cycle` switch loss across 8 rails (`0.97–2.03 fJ`
//! pre-biased), and shifts the rail's odd-harmonic capacitance by `−1.728 ..
//! −0.202 fF` (`< 0.004 %` of `C_T`). Across all 8 rails in BSIM-CMG OSDI SPICE
//! (`tests/bank_trap_cap_rails.rs`, `102` runs, zero `[model]` rails), `#142`'s
//! `G` on the 8-phase `Shape::Evens` block holds at `×0.941–0.963` (`Each`) and
//! `×0.932–0.939` (`Shared`) with pure-SPICE 8-rail `Δloss = −1.16 .. +4.74 fJ`
//! (`sw_loss = 0.963–2.128 fJ`, 8-rail model within `−0.45 to +1.11 %` at `k = 2`,
//! `−1.42 to +3.29 %` across `k = 2, 4, 6 ≥ 50 µV`, and `−0.59 to −0.36 %` on
//! total loss). For capacitor area (`24` traps = `12.030 nF`, switches `0.00131 mm²`
//! `[I]`), pure BEOL M2–M7 MOM (`10.90 fF/µm²` `[I]`) spans `1.104 mm²` installed
//! (`0.275 mm²` engaged at `Code(40)`) `[I]`, while SPICE-measured `0 V` FEOL MOS +
//! BEOL MOM ([`crate::bank_trap_feol`], `14.72 fF/µm²` `[I]`, `0` gate leakage)
//! spans `0.817 mm²` installed (`0.204 mm²` engaged) `[I]`; `0.70 V`-biased FEOL
//! MOS (`22.63` / `27.00 fF/µm²` stacked `[I]`, `nmos_sram` `toxg = 1.80 nm`,
//! `qmfactor = 2.5`; `pmos_sram` `toxg = 1.95 nm`, `qmfactor = 0`) incurs `igcmod = 1`
//! gate tunneling (floating `tp` collapses `C_act` `-40.5 %` to `74.42 pF` at `14.2 nA/trap`;
//! DC-bleed-tied `tp = 0 V` leaks `226.1 nA/trap` = `379.9 fJ/cycle` across `24` traps).

use std::f64::consts::PI;
use std::path::Path;

use crate::bank::{Cx, Design, Load, Resonator};
use crate::bank_cosim::{Drive, Split};
use crate::bank_even::{EVENS, trap_y};
use crate::clocks::TICKS;
use crate::deck::Tools;
use crate::devices::{self, Device};
use crate::{ngspice, tgate_cap};

/// Intentional reading gain bias (`+12 %`) centering `±25 %` sensor error
/// around the rail admittance peak near `+34 ppm` at `−286 ppm` drift.
pub const BIAS_12_PCT: f64 = 0.12;

/// Downward resonance pre-bias (`500 ppm`, `L_m` raised by `1000 ppm`) that
/// lets pull-up-only `C_L` cover symmetric `±286 ppm` drift with `±25 %`
/// reading error and [`BIAS_12_PCT`].
pub const PREBIAS_PPM: f64 = 500.0;

/// Contact resistance of a 1-fin ASAP7 finger (`DFFHQNx1` in `tgate_tau.tsv`:
/// `51.56094 + 56.36265 Ω`), Ω·fin.
pub const CONTACT_OHM_FIN: f64 = 51.56094 + 56.36265;

/// Total traps across the 8-phase bank (`3` even harmonics × `8` rails).
pub const TOTAL_TRAPS: usize = EVENS.len() * TICKS;

/// BEOL M2–M7 interdigitated MOM density from `asap7_setrc.tcl` and
/// `asap7.rules` pitches (counting mutual capacitance once) `[I]`, `F / m²`.
pub const BEOL_MOM_F_PER_M2: f64 = 10.9e-3;

/// `#478` upper-bound stacked capacitor density placeholder `[I]`, `F / m²`
/// (superseded by SPICE-measured `0 V` vs `0.70 V` FEOL MOS + PEX `DECAPx10` +
/// BEOL MOM topologies in [`crate::bank_trap_feol`]).
pub const STACKED_CAP_F_PER_M2: f64 = 33.0e-3;

/// Standard-cell area per NMOS fin (`54 nm × 270 nm / 3 fins` from
/// `asap7.rules`) `[I]`, `m²`.
pub const AREA_PER_FIN_M2: f64 = 0.054e-6 * 0.270e-6 / 3.0;

/// Small-signal parameters of 1 calibrated ASAP7 NMOS switch fin (channel +
/// `1`-fin contact resistance) at `V_ds = 0`, `V_s = V_b = 0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwitchUnit {
    /// On-resistance of 1 fin (`V_g = Vdd`), Ω·fin.
    pub r_on_fin: f64,
    /// Drain capacitance to AC ground of 1 ON fin (`V_g = Vdd`), F/fin.
    pub c_on_fin: f64,
    /// Drain capacitance to AC ground of 1 OFF fin (`V_g = 0`), F/fin.
    pub c_off_fin: f64,
    /// Off-state drain conductance of 1 OFF fin (`V_g = 0`), S/fin.
    pub g_off_fin: f64,
    /// Contact resistance included per 1-fin finger, Ω·fin.
    pub r_contact_fin: f64,
}

/// A binary-weighted shunt capacitor + bypass switch bank on node `tp`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapBank {
    /// Fixed base capacitance permanently from `tp` to ground, F.
    pub c_base: f64,
    /// Unit (LSB) switched capacitance per code step, F.
    pub c_lsb: f64,
    /// Number of binary control bits (`2^bits − 1` unit cells).
    pub bits: u32,
    /// NMOS fins of the bypass switch directly from `tp` to ground.
    pub nfin_bypass: u32,
    /// NMOS fins per unit (LSB) switched capacitor cell.
    pub nfin_lsb: u32,
}

/// The 8-bit switched-`C_L` bank (`55 .. 501.25 pF`, `Re Z_act ≤ 2 Ω` across
/// every state on calibrated ASAP7 `0.70 V` TT cards).
pub const DEFAULT_BANK: CapBank = CapBank {
    c_base: 55e-12,
    c_lsb: 1.75e-12,
    bits: 8,
    nfin_bypass: 3600,
    nfin_lsb: 30,
};

impl CapBank {
    /// Largest integer capacitor code (`2^bits − 1`).
    pub fn max_code(&self) -> u32 {
        (1u32 << self.bits) - 1
    }

    /// Total installed capacitance per trap (`c_base + max_code * c_lsb`), F.
    pub fn c_installed(&self) -> f64 {
        self.c_base + self.max_code() as f64 * self.c_lsb
    }

    /// Total NMOS switch fins per trap (`nfin_bypass + max_code * nfin_lsb`).
    pub fn total_fins(&self) -> u32 {
        self.nfin_bypass + self.max_code() * self.nfin_lsb
    }
}

/// Digital actuator state shared by all 24 traps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapCode {
    /// Bypass switch `S_bp` closed (`tp` shorted to ground, `~0 ppm` pull).
    Bypass,
    /// Bypass switch `S_bp` open, integer code `0 ..= max_code` engaged
    /// (`C_on = code * c_lsb` in parallel with `c_base`).
    Code(u32),
}

impl CapCode {
    /// Engaged capacitance (`c_base + code * c_lsb`, or `None` when bypassed), F.
    pub fn c_engaged(self, bank: &CapBank) -> Option<f64> {
        match self {
            CapCode::Bypass => None,
            CapCode::Code(c) => Some(bank.c_base + c.min(bank.max_code()) as f64 * bank.c_lsb),
        }
    }
}

/// Temperature-reading trim policy for the switched-`C_L` actuator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapTrim {
    /// Sensor reading error, fraction of the true drift `ppm` (e.g. `±0.25`).
    pub err: f64,
    /// Intentional reading gain bias (e.g. `0.0` or [`BIAS_12_PCT`]).
    pub bias: f64,
    /// Nominal downward resonance pre-bias (`0.0` un-prebiased; [`PREBIAS_PPM`]
    /// to cover positive drift too), ppm.
    pub prebias_ppm: f64,
}

impl CapTrim {
    /// Build a trim policy `(err, bias, prebias_ppm)`.
    pub const fn new(err: f64, bias: f64, prebias_ppm: f64) -> Self {
        Self {
            err,
            bias,
            prebias_ppm,
        }
    }

    /// Commanded drift reading `ppm * (1 + err) * (1 + bias)`, ppm.
    pub fn commanded_ppm(&self, ppm: f64) -> f64 {
        ppm * (1.0 + self.err) * (1.0 + self.bias)
    }

    /// Net resonance shift (`commanded_ppm − prebias_ppm`) the actuator tries
    /// to cancel by pulling up, ppm.
    pub fn target_shift_ppm(&self, ppm: f64) -> f64 {
        self.commanded_ppm(ppm) - self.prebias_ppm
    }
}

/// Area breakdown across all 24 traps `[I]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaEstimate {
    /// Engaged capacitance across 24 traps at `code` (`0` if bypassed), F.
    pub c_engaged_total: f64,
    /// Installed capacitance across 24 traps, F.
    pub c_installed_total: f64,
    /// Switch area across 24 traps, `mm²` `[I]`.
    pub switch_mm2: f64,
    /// BEOL M2–M7 MOM area of the engaged capacitance across 24 traps, `mm²` `[I]`.
    pub mom_engaged_mm2: f64,
    /// BEOL M2–M7 MOM area of the full installed bank across 24 traps, `mm²` `[I]`.
    pub mom_installed_mm2: f64,
    /// Stacked FEOL MOS + BEOL MOM area of the full installed bank across 24
    /// traps, `mm²` `[I]`.
    pub stacked_installed_mm2: f64,
}

/// Estimate 24-trap capacitor + switch area `[I]`.
pub fn estimate_area(bank: &CapBank, code: CapCode) -> AreaEstimate {
    let n = TOTAL_TRAPS as f64;
    let c_eng = code.c_engaged(bank).unwrap_or(0.0) * n;
    let c_inst = bank.c_installed() * n;
    let sw_m2 = n * bank.total_fins() as f64 * AREA_PER_FIN_M2;
    AreaEstimate {
        c_engaged_total: c_eng,
        c_installed_total: c_inst,
        switch_mm2: sw_m2 * 1e6,
        mom_engaged_mm2: (c_eng / BEOL_MOM_F_PER_M2) * 1e6,
        mom_installed_mm2: (c_inst / BEOL_MOM_F_PER_M2) * 1e6,
        stacked_installed_mm2: (c_inst / STACKED_CAP_F_PER_M2) * 1e6,
    }
}

/// `.ac` characterization deck of 1 ON fin and 1 OFF fin of `nmos` at `(vdd, temp)`.
pub fn switch_deck(tools: &Tools, nmos: &Device, rc: f64, vdd: f64, temp: f64) -> String {
    let (f, one) = (tgate_cap::FREQ, nmos.with_nfin(1));
    let c = format!(
        "ac lin 1 {f} {f}\nlet g_on = -real(i(von))\nlet c_on = -imag(i(von))/(2*pi*{f})\n\
         let g_off = -real(i(voff))\nlet c_off = -imag(i(voff))/(2*pi*{f})\n\
         print g_on\nprint c_on\nprint g_off\nprint c_off\n"
    );
    let (hdr, on, off, ctl) = (
        devices::header(tools, "ASAP7 trap-trim switch", temp, vdd),
        one.instance("on", "d_on", "vdd", "0", "0"),
        one.instance("off", "d_off", "0", "0", "0"),
        devices::control(tools, &c),
    );
    format!(
        "{hdr}Von o_on 0 dc 0 ac 1\nRon o_on d_on {rc:e}\n{on}Voff o_off 0 dc 0 ac 1\nRoff o_off d_off {rc:e}\n{off}{ctl}"
    )
}

/// The store spec of a switch measurement: the device, the contact
/// resistance, the supply, the temperature, the frequency and, for a card
/// that is not kept, the card's fingerprint (issue #494).
pub fn switch_spec(nmos: &Device, rc: f64, vdd: f64, temp: f64, card: &str) -> String {
    let spec = format!(
        "{} {:e} {rc:e} {vdd:e} {temp:e} {:e}",
        nmos.model,
        nmos.l,
        tgate_cap::FREQ
    );
    spec + &crate::bank_card_key::suffix(card)
}

/// The store spec of a switch measurement with `tools`: [`switch_spec`]
/// with the model text of `tools` ([`crate::bank_card_key::model_text`]).
pub fn switch_key(
    tools: &Tools,
    nmos: &Device,
    rc: f64,
    vdd: f64,
    temp: f64,
) -> Result<String, String> {
    let card = crate::bank_card_key::model_text(tools)?;
    Ok(switch_spec(nmos, rc, vdd, temp, &card))
}

/// Measure [`SwitchUnit`] on calibrated ASAP7 BSIM-CMG OSDI cards (cached in `dir`).
pub fn measure_switch(
    tools: &Tools,
    nmos: &Device,
    rc: f64,
    vdd: f64,
    temp: f64,
    dir: Option<&Path>,
) -> Result<SwitchUnit, String> {
    let spec = switch_key(tools, nmos, rc, vdd, temp)?;
    let cp = dir.map(|d| {
        d.join(format!(
            "{}.txt",
            crate::bank_cosim_wire::key("cap-sw", &nmos.model, &spec)
        ))
    });
    if let Some(ns) = cp
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| {
            s.split_whitespace()
                .filter_map(|w| w.parse::<f64>().ok())
                .collect::<Vec<_>>()
        })
        && ns.len() == 4
        && ns.iter().all(|x| x.is_finite())
        && ns[0] > 0.0
        && ns[1] > 0.0
        && ns[2] > 0.0
        && ns[3] >= 0.0
    {
        return Ok(SwitchUnit {
            r_on_fin: ns[0],
            c_on_fin: ns[1],
            c_off_fin: ns[2],
            g_off_fin: ns[3],
            r_contact_fin: rc,
        });
    }
    let out = ngspice::run(
        &tools.ngspice,
        &tools.lib_dir,
        &switch_deck(tools, nmos, rc, vdd, temp),
    )
    .map_err(|e| e.to_string())?;
    let v = ngspice::values(&out);
    let g = |k: &str| v.get(k).copied().filter(|x| x.is_finite());
    let (Some(gon), Some(con), Some(goff), Some(coff)) =
        (g("g_on"), g("c_on"), g("g_off"), g("c_off"))
    else {
        return Err(format!("switch characterization failed:\n{out}"));
    };
    if !(gon > 0.0 && con > 0.0 && goff >= 0.0 && coff > 0.0) {
        return Err(format!("switch characterization out of range:\n{out}"));
    }
    let sw = SwitchUnit {
        r_on_fin: 1.0 / gon,
        c_on_fin: con,
        c_off_fin: coff,
        g_off_fin: goff,
        r_contact_fin: rc,
    };
    if let Some(p) = cp {
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        std::fs::write(
            p,
            format!(
                "{:e} {:e} {:e} {:e}\n",
                sw.r_on_fin, sw.c_on_fin, sw.c_off_fin, sw.g_off_fin
            ),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(sw)
}

/// Admittance of `nfin` parallel NMOS switch fingers in state `on` at `w`.
pub fn switch_y(sw: &SwitchUnit, nfin: u32, on: bool, w: f64) -> Cx {
    if nfin == 0 {
        return Cx::default();
    }
    let n = nfin as f64;
    if on {
        Cx::new(n / sw.r_on_fin, n * w * sw.c_on_fin)
    } else {
        Cx::new(n * sw.g_off_fin, n * w * sw.c_off_fin)
    }
}

/// Series combination `(y1 * y2) / (y1 + y2)` of two admittances.
fn series_y(y1: Cx, y2: Cx) -> Cx {
    let sum = y1 + y2;
    if sum.abs() == 0.0 {
        Cx::default()
    } else {
        (y1 * y2) / sum
    }
}

/// Configured switched-`C_L` actuator (`bank`, `sw`, and chosen `code`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapAct<'a> {
    /// Capacitor + switch bank geometry.
    pub bank: &'a CapBank,
    /// Unit-fin switch characterization.
    pub sw: &'a SwitchUnit,
    /// Active digital code.
    pub code: CapCode,
}

impl<'a> CapAct<'a> {
    /// Bundle `(bank, sw, code)`.
    pub const fn new(bank: &'a CapBank, sw: &'a SwitchUnit, code: CapCode) -> Self {
        Self { bank, sw, code }
    }
}

/// Admittance of the switched-`C_L` actuator from node `tp` to ground at `w`.
pub fn act_y(act: CapAct<'_>, w: f64) -> Cx {
    let max_c = act.bank.max_code();
    let (bp_on, c_on) = match act.code {
        CapCode::Bypass => (true, 0),
        CapCode::Code(c) => (false, c.min(max_c)),
    };
    let c_off = max_c - c_on;
    let mut y =
        Cx::new(0.0, w * act.bank.c_base) + switch_y(act.sw, act.bank.nfin_bypass, bp_on, w);
    for (cnt, on) in [(c_on, true), (c_off, false)] {
        if cnt > 0 {
            let yc = Cx::new(0.0, w * cnt as f64 * act.bank.c_lsb);
            y = y + series_y(yc, switch_y(act.sw, cnt * act.bank.nfin_lsb, on, w));
        }
    }
    y
}

/// Effective series resistance `Re(1 / act_y)` of `act` at `w`, Ω.
pub fn act_series_r(act: CapAct<'_>, w: f64) -> f64 {
    (Cx::new(1.0, 0.0) / act_y(act, w)).re
}

/// Two-terminal admittance of BVD trap `t` in series with `act` at `w`.
pub fn pulled_y(t: &Resonator, act: CapAct<'_>, w: f64) -> Cx {
    series_y(trap_y(t, w), act_y(act, w))
}

/// `d` at drift `ppm`, with its even traps additionally shifted by `−prebias_ppm`.
pub fn drifted_plant(d: &Design, ppm: f64, prebias_ppm: f64) -> Design {
    let mut p = d.shifted(ppm);
    if prebias_ppm != 0.0 {
        for (dst, src) in p.res.iter_mut().zip(&d.shifted(ppm - prebias_ppm).res) {
            if dst.k % 2 == 0 {
                *dst = *src;
            }
        }
    }
    p
}

/// Pick the digital [`CapCode`] minimizing `|Im Z_pulled|` at `2ω` for `trim`.
pub fn pick_code(d: &Design, bank: &CapBank, sw: &SwitchUnit, ppm: f64, trim: CapTrim) -> CapCode {
    let ref_d = d.shifted(trim.target_shift_ppm(ppm));
    let Some(t2) = ref_d.res.iter().find(|r| r.k == 2) else {
        return CapCode::Bypass;
    };
    let w2 = d.w(2);
    std::iter::once(CapCode::Bypass)
        .chain((0..=bank.max_code()).map(CapCode::Code))
        .min_by(|&a, &b| {
            let xa = (Cx::new(1.0, 0.0) / pulled_y(t2, CapAct::new(bank, sw, a), w2))
                .im
                .abs();
            let xb = (Cx::new(1.0, 0.0) / pulled_y(t2, CapAct::new(bank, sw, b), w2))
                .im
                .abs();
            xa.total_cmp(&xb)
        })
        .unwrap_or(CapCode::Bypass)
}

/// Pulled series-resonance offset from `k f_0` of trap `k` in `plant` under `act`, ppm.
pub fn residual_detune_ppm(d: &Design, plant: &Design, act: CapAct<'_>, k: usize) -> f64 {
    let t = plant.res.iter().find(|r| r.k == k).expect("even trap");
    let w0 = d.w(k);
    let react = |ppm: f64| (Cx::new(1.0, 0.0) / pulled_y(t, act, w0 * (1.0 + ppm * 1e-6))).im;
    let (mut x0, mut x1) = (-50.0, 50.0);
    let (mut f0, mut f1) = (react(x0), react(x1));
    for _ in 0..16 {
        if (f1 - f0).abs() < 1e-18 || f1.abs() < 1e-9 {
            break;
        }
        let x2 = x1 - f1 * (x1 - x0) / (f1 - f0);
        (x0, f0, x1, f1) = (x1, f1, x2, react(x2));
    }
    x1
}

/// Total rail admittance at harmonic `k` when `plant`'s even traps use `act`.
pub fn rail_y_cap(plant: &Design, s: &Split, tau: f64, act: CapAct<'_>, k: usize) -> Cx {
    let w = 2.0 * PI * plant.pick.f * k as f64;
    let blk = Load {
        c: s.replicas as f64 * s.c_block,
        tau,
    };
    let mut y = s.rest.y(w) + blk.y(w);
    for r in &plant.res {
        y = y + if r.k % 2 == 1 {
            Cx::new(0.0, w * r.c0) + Cx::new(1.0, 0.0) / r.z(w)
        } else {
            pulled_y(r, act, w)
        };
    }
    y
}

/// Sustainer odd-harmonic drive settled on `plant` with its traps on `act`.
pub fn locked_cap(d: &Design, plant: &Design, s: &Split, act: CapAct<'_>, mean: &[Cx]) -> Drive {
    let r = s.replicas as f64;
    let only_rest = Split {
        c_block: 0.0,
        replicas: 1,
        rest: s.rest,
    };
    Drive {
        j: d.bank
            .harmonics()
            .map(|k| {
                rail_y_cap(plant, &only_rest, s.rest.tau, act, k) * d.target(k) + mean[k].scale(r)
            })
            .collect(),
        dc: mean[0].re * r,
    }
}

/// Change in the 3 traps' effective capacitance at odd harmonic `k` under `act` vs grounded traps, F.
pub fn odd_cap_delta(d: &Design, plant: &Design, act: CapAct<'_>, k: usize) -> f64 {
    let w = d.w(k);
    plant
        .res
        .iter()
        .filter(|r| r.k % 2 == 0)
        .map(|t| (pulled_y(t, act, w) - trap_y(t, w)).im / w)
        .sum()
}

/// Analytical per-cycle `(motional_loss_j, switch_loss_j)` across `plant`'s 3 traps under `act`.
pub fn trap_cap_loss(d: &Design, plant: &Design, act: CapAct<'_>, v_even: [Cx; 3]) -> (f64, f64) {
    let (mut p_mot, mut p_sw) = (0.0, 0.0);
    let mut add = |t: &Resonator, w: f64, v: Cx| {
        let (yb, ya) = (trap_y(t, w), act_y(act, w));
        let itot = v * series_y(yb, ya);
        let im = (itot / yb) / t.z(w);
        let vtp = itot / ya;
        p_mot += 0.5 * t.rm * im.abs() * im.abs();
        p_sw += 0.5 * vtp.abs() * vtp.abs() * ya.re;
    };
    for t in plant.res.iter().filter(|r| r.k % 2 == 0) {
        for k in d.bank.harmonics() {
            add(t, d.w(k), d.target(k));
        }
        for (n, &k) in EVENS.iter().enumerate() {
            add(t, d.w(k), v_even[n]);
        }
    }
    (p_mot / d.pick.f, p_sw / d.pick.f)
}
