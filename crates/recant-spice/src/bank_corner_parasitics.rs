//! Issue #1489 (Refs #586): `CORNER_SAFE_BANK` physical parasitics — contact
//! resistance temperature coefficient (TCR), ASAP7 M2–M7/M8–M9 array wiring
//! resistance derived from `asap7_setrc.tcl`, BEOL MOM corner capacitance
//! spread (`±10 %`, `±15 %`), live `ngspice 45.2` BSIM-CMG OSDI actuator
//! `.op`/`.ac` verification, and `±500 ppm` / `±286 ppm` trim-coverage impact.
//!
//! **Physical TCR assumptions `[I]`.** ASAP7 Calibre PEX extracts `CONTACT_OHM_FIN`
//! (`107.92359 Ω·fin`) at `25 °C` (`LISD`/`SDT`/`V0`/`M1`). Linear resistance
//! scaling `R(T) = R(25 °C) · (1 + α · (T − 25 °C))` is evaluated across
//! `−40 / 25 / 125 °C` for three explicit physical bounds:
//! - `CONTACT_TCR_LO = +0.0015 /°C`: barrier/interface-dominated 7 nm MOL contact.
//! - `CONTACT_TCR_NOM = +0.0025 /°C`: nominal W/Co/NiSi MOL contact.
//! - `CONTACT_TCR_HI = +0.0039 /°C`: bulk-Cu upper bound.
//!
//! BEOL Cu M2–M9 array wiring uses `METAL_TCR_BEOL = +0.0028 /°C` (narrow-line
//! Cu with surface/grain-boundary scattering).
//!
//! **Array wiring model from `asap7_setrc.tcl` + ASAP7 tech LEF `[I]`.**
//! `wire::Rc::asap7()` yields exact M2–M7 interdigitated MOM density
//! `10.898 fF/µm²` (`501.25 pF/trap` -> `214.44 µm × 214.44 µm` macro,
//! `1.75 pF` unit cell -> `12.67 µm × 12.67 µm`), square comb ESR `0.2261 Ω/cell`,
//! `V1..V6` + `V1` vertical via-pillar resistance `100.6 Ω` per 3-fin finger
//! (`301.8 Ω·fin` 1-cut / `150.9 Ω·fin` 2-cut), local M6||M7 bypass feed strap
//! `0.0650 Ω`, and center-fed `tp`+`VSS` array bus resistance (`0.2311 Ω` with
//! M8||M9 25 %/25 % full overlay; `0.6500 Ω` with M6||M7 10 %/10 % edge spine).

use std::path::Path;

use crate::bank::{Cx, Design};
use crate::bank_cosim_wire as wire_key;
use crate::bank_trap_cap::{
    CONTACT_OHM_FIN, CapAct, CapBank, CapCode, CapTrim, PREBIAS_PPM, SwitchUnit, drifted_plant,
    pick_code, residual_detune_ppm, switch_y,
};
use crate::bank_trap_corners::portable_spec;
use crate::bank_trap_feol::check_dc_op;
use crate::deck::Tools;
use crate::devices::{self, Device};
use crate::ngspice;
use crate::vdd_flavor::Cond;
use crate::wire::Rc as WireRc;

/// Reference temperature of `CONTACT_OHM_FIN` and `asap7_setrc.tcl`, °C.
pub const T_REF_C: f64 = 25.0;
/// Lower-bound barrier/interface-dominated 7 nm MOL contact TCR `[I]`, `/°C`.
pub const CONTACT_TCR_LO: f64 = 0.0015;
/// Nominal W/Co/NiSi 7 nm MOL contact TCR `[I]`, `/°C`.
pub const CONTACT_TCR_NOM: f64 = 0.0025;
/// Upper-bound bulk-Cu TCR `[I]`, `/°C`.
pub const CONTACT_TCR_HI: f64 = 0.0039;
/// Narrow-line 7 nm Cu BEOL metal/via TCR `[I]`, `/°C`.
pub const METAL_TCR_BEOL: f64 = 0.0028;

/// BEOL MOM corner capacitance scale factors (`−15 %, −10 %, nom, +10 %, +15 %`).
pub const MOM_SCALES: [f64; 5] = [0.85, 0.90, 1.00, 1.10, 1.15];

/// ASAP7 M2–M7 MOM layer geometry `(name, width_um, pitch_um)` from tech LEF / `asap7.rules`.
pub const MOM_LAYERS: [(&str, f64, f64); 6] = [
    ("M2", 0.018, 0.036),
    ("M3", 0.018, 0.036),
    ("M4", 0.024, 0.048),
    ("M5", 0.024, 0.048),
    ("M6", 0.032, 0.064),
    ("M7", 0.032, 0.064),
];

/// ASAP7 M8–M9 top-metal overlay geometry `(name, width_um, pitch_um)` from tech LEF.
pub const TOP_LAYERS: [(&str, f64, f64); 2] = [("M8", 0.040, 0.080), ("M9", 0.040, 0.080)];

/// Linear temperature-scaled resistance `r25 * (1 + tcr * (temp_c - 25))`, Ω.
pub fn r_at_temp(r25: f64, tcr: f64, temp_c: f64) -> f64 {
    r25 * (1.0 + tcr * (temp_c - T_REF_C))
}

/// Temperature-scaled 1-fin MOL contact resistance, Ω·fin.
pub fn contact_ohm_fin(temp_c: f64, tcr: f64) -> f64 {
    r_at_temp(CONTACT_OHM_FIN, tcr, temp_c)
}

/// Array wiring tier for `CORNER_SAFE_BANK` M2–M7 MOM macro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiringTier {
    /// Ideal zero array wiring resistance (baseline matching PR #1454).
    None,
    /// Optimistic full-stack M8||M9 25 %/25 % overlay bus + 2-cut `V1..V6` pillars.
    M89Overlay,
    /// M2–M7-only M6||M7 10 %/10 % edge spine + 1-cut `V1..V6` pillars.
    M67Spine,
}

/// Derived `25 °C` wiring resistance parameters of one trap's `CORNER_SAFE_BANK`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrayWiring {
    /// Exact M2–M7 interdigitated MOM density from `asap7_setrc.tcl`, `F/m²`.
    pub mom_density_f_per_m2: f64,
    /// Installed 1-trap MOM macro square side length, µm.
    pub trap_side_um: f64,
    /// Unit `c_lsb` MOM cell square side length, µm.
    pub cell_side_um: f64,
    /// Per-fin vertical `V1..V6` drain + `V1` source via-pillar R at `25 °C`, Ω·fin.
    pub r_via_fin_25c: f64,
    /// Distributed square M2–M7 comb ESR of one unit `c_lsb` cell at `25 °C`, Ω.
    pub r_comb_cell_25c: f64,
    /// Tiled `C_base` comb ESR (`r_comb_cell_25c / (c_base / c_lsb)`) at `25 °C`, Ω.
    pub r_comb_base_25c: f64,
    /// Local M6||M7 feed/return strap into the bypass switch block at `25 °C`, Ω.
    pub r_bypass_local_25c: f64,
    /// Center-fed `tp` + `VSS` distribution bus across the `L_trap` array at `25 °C`, Ω.
    pub r_bus_array_25c: f64,
}

impl ArrayWiring {
    /// Derive `25 °C` wiring resistances for `bank` and `tier` directly from `wire::Rc::asap7()`.
    pub fn derive(bank: &CapBank, tier: WiringTier) -> Self {
        let rc = WireRc::asap7();
        let mut c_dens = [0.0f64; 6];
        let mut r_comb_l = [0.0f64; 6];
        for (i, &(name, _w, pitch)) in MOM_LAYERS.iter().enumerate() {
            let l = rc.layer(name).expect("ASAP7 MOM layer");
            c_dens[i] = 0.5 * l.c_per_um / (pitch * 1e-12);
            r_comb_l[i] = (4.0 / 3.0) * l.r_per_um * pitch;
        }
        let mom_density_f_per_m2: f64 = c_dens.iter().sum();
        let trap_side_um = (bank.c_installed() / mom_density_f_per_m2).sqrt() * 1e6;
        let cell_side_um = (bank.c_lsb / mom_density_f_per_m2).sqrt() * 1e6;
        let r_comb_sq: f64 = c_dens
            .iter()
            .zip(r_comb_l)
            .map(|(&c, r)| (c / mom_density_f_per_m2).powi(2) * r)
            .sum();
        let r_v1_v6: f64 = ["V1", "V2", "V3", "V4", "V5", "V6"]
            .iter()
            .map(|v| rc.via(v).expect("ASAP7 via").r)
            .sum();
        let r_v1 = rc.via("V1").expect("V1").r;
        let r_pillar_3fin = r_v1_v6 + r_v1;
        let r_sq = |name: &str, w_um: f64| rc.layer(name).expect("layer").r_per_um * w_um;
        let r_sq_m67 = 1.0 / (1.0 / r_sq("M6", 0.032) + 1.0 / r_sq("M7", 0.032));
        let r_sq_m89 = 1.0
            / (1.0 / r_sq(TOP_LAYERS[0].0, TOP_LAYERS[0].1)
                + 1.0 / r_sq(TOP_LAYERS[1].0, TOP_LAYERS[1].1));
        let (r_via_fin_25c, r_comb_cell_25c, r_comb_base_25c, r_bypass_local_25c, r_bus_array_25c) =
            match tier {
                WiringTier::None => (0.0, 0.0, 0.0, 0.0, 0.0),
                WiringTier::M89Overlay => (
                    r_pillar_3fin * 3.0 / 2.0,
                    r_comb_sq,
                    r_comb_sq / (bank.c_base / bank.c_lsb),
                    r_sq_m67 / 3.0,
                    (2.0 / 3.0) * r_sq_m89 * (0.5 / 0.25),
                ),
                WiringTier::M67Spine => (
                    r_pillar_3fin * 3.0,
                    r_comb_sq,
                    r_comb_sq / (bank.c_base / bank.c_lsb),
                    r_sq_m67 / 3.0,
                    (2.0 / 3.0) * r_sq_m67 * (0.5 / 0.10),
                ),
            };
        Self {
            mom_density_f_per_m2,
            trap_side_um,
            cell_side_um,
            r_via_fin_25c,
            r_comb_cell_25c,
            r_comb_base_25c,
            r_bypass_local_25c,
            r_bus_array_25c,
        }
    }
}

/// Parasitic configuration evaluated on one trap's switched-`C_L` actuator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParasiticCfg {
    /// Contact resistance TCR (`/°C`; `0.0` holds `25 °C` `CONTACT_OHM_FIN`).
    pub contact_tcr: f64,
    /// Array wiring resistance tier.
    pub wiring: WiringTier,
    /// BEOL MOM capacitance scale factor (`1.0` nominal; `0.85..=1.15`).
    pub mom_scale: f64,
}

impl ParasiticCfg {
    /// Evaluated `1`-fin total series contact + via resistance at `temp_c`, Ω·fin.
    pub fn r_fin_at(&self, bank: &CapBank, temp_c: f64) -> f64 {
        let aw = ArrayWiring::derive(bank, self.wiring);
        contact_ohm_fin(temp_c, self.contact_tcr)
            + r_at_temp(aw.r_via_fin_25c, METAL_TCR_BEOL, temp_c)
    }

    /// Evaluated temperature-scaled `(r_comb_base, r_comb_cell, r_bp_local, r_bus_array)`, Ω.
    pub fn array_r_at(&self, bank: &CapBank, temp_c: f64) -> (f64, f64, f64, f64) {
        let aw = ArrayWiring::derive(bank, self.wiring);
        let sc = |r| r_at_temp(r, METAL_TCR_BEOL, temp_c);
        (
            sc(aw.r_comb_base_25c),
            sc(aw.r_comb_cell_25c),
            sc(aw.r_bypass_local_25c),
            sc(aw.r_bus_array_25c),
        )
    }
}

fn series_y(y1: Cx, y2: Cx) -> Cx {
    let s = y1 + y2;
    if s.abs() == 0.0 {
        Cx::default()
    } else {
        (y1 * y2) / s
    }
}

/// Analytic small-signal admittance `Y_act(ω)` of `bank` at `code` including
/// `cfg` parasitics (`sw` must already be measured with `r_contact_fin = cfg.r_fin_at(bank, temp)`).
pub fn act_y_parasitic(
    bank: &CapBank,
    sw: &SwitchUnit,
    code: CapCode,
    cfg: ParasiticCfg,
    temp_c: f64,
    w: f64,
) -> Cx {
    let (r_cb, r_cc, r_bp_loc, r_bus) = cfg.array_r_at(bank, temp_c);
    let max_c = bank.max_code();
    let (bp_on, c_on) = match code {
        CapCode::Bypass => (true, 0),
        CapCode::Code(c) => (false, c.min(max_c)),
    };
    let c_off = max_c - c_on;
    let y_bp_raw = switch_y(sw, bank.nfin_bypass, bp_on, w);
    let y_bp = if r_bp_loc > 0.0 {
        series_y(Cx::new(1.0 / r_bp_loc, 0.0), y_bp_raw)
    } else {
        y_bp_raw
    };
    let y_cb_raw = Cx::new(0.0, w * bank.c_base * cfg.mom_scale);
    let mut y_arr = if r_cb > 0.0 {
        series_y(Cx::new(1.0 / r_cb, 0.0), y_cb_raw)
    } else {
        y_cb_raw
    };
    for (cnt, on) in [(c_on, true), (c_off, false)] {
        if cnt > 0 {
            let yc = Cx::new(0.0, w * cnt as f64 * bank.c_lsb * cfg.mom_scale);
            let y_cap = if r_cc > 0.0 {
                series_y(Cx::new(cnt as f64 / r_cc, 0.0), yc)
            } else {
                yc
            };
            let y_sw = switch_y(sw, cnt * bank.nfin_lsb, on, w);
            y_arr = y_arr + series_y(y_cap, y_sw);
        }
    }
    let y_arr_bus = if r_bus > 0.0 {
        series_y(Cx::new(1.0 / r_bus, 0.0), y_arr)
    } else {
        y_arr
    };
    y_bp + y_arr_bus
}

/// Effective series resistance `Re(1 / act_y_parasitic)` at `w`, Ω.
pub fn act_series_r_parasitic(
    bank: &CapBank,
    sw: &SwitchUnit,
    code: CapCode,
    cfg: ParasiticCfg,
    temp_c: f64,
    w: f64,
) -> f64 {
    (Cx::new(1.0, 0.0) / act_y_parasitic(bank, sw, code, cfg, temp_c, w)).re
}

/// Live `ngspice` `.op` + `.ac` measurement of the full 1-trap BSIM-CMG actuator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActuatorAcPoint {
    /// Measured `Re(1 / Y_act)` at `k = 2, 4, 6`, Ω.
    pub r_ohm: [f64; 3],
    /// Measured `Im(Y_act) / ω` at `k = 2, 4, 6`, F.
    pub c_f: [f64; 3],
}

/// Build full 1-trap BSIM-CMG OSDI `.op` + `.ac` deck of `bank` at `code` and
/// `cfg` parasitics (`k = 2, 4, 6` of fundamental `f0_hz`).
pub fn actuator_rez_deck(
    tools: &Tools,
    nmos: &Device,
    bank: &CapBank,
    code: CapCode,
    cfg: ParasiticCfg,
    (f0_hz, vdd, temp_c): (f64, f64, f64),
) -> String {
    let (r_cb, r_cc, r_bp_loc, r_bus) = cfg.array_r_at(bank, temp_c);
    let r_fin = cfg.r_fin_at(bank, temp_c);
    let max_c = bank.max_code();
    let (bp_on, c_on) = match code {
        CapCode::Bypass => (true, 0),
        CapCode::Code(c) => (false, c.min(max_c)),
    };
    let c_off = max_c - c_on;
    let (f2, f4, f6) = (2.0 * f0_hz, 4.0 * f0_hz, 6.0 * f0_hz);
    let r_bp = r_bp_loc + r_fin / bank.nfin_bypass as f64;
    let hdr = devices::header(tools, "ASAP7 parasitic trap actuator", temp_c, vdd);
    let mut s = format!("{hdr}Vac tp 0 dc 0 ac 1\nRbp tp dbp {r_bp:e}\n");
    s.push_str(&nmos.with_nfin(bank.nfin_bypass).instance(
        "bp",
        "dbp",
        if bp_on { "vdd" } else { "0" },
        "0",
        "0",
    ));
    let arr = if r_bus > 0.0 {
        s.push_str(&format!("Rbus tp tpa {r_bus:e}\n"));
        "tpa"
    } else {
        "tp"
    };
    let cb = bank.c_base * cfg.mom_scale;
    if r_cb > 0.0 {
        s.push_str(&format!("Rcb {arr} cbn {r_cb:e}\nCbase cbn 0 {cb:e}\n"));
    } else {
        s.push_str(&format!("Cbase {arr} 0 {cb:e}\n"));
    }
    for (tag, cnt, gate) in [("on", c_on, "vdd"), ("off", c_off, "0")] {
        if cnt > 0 {
            let (nf, cap) = (cnt * bank.nfin_lsb, cnt as f64 * bank.c_lsb * cfg.mom_scale);
            let r_ser = (if r_cc > 0.0 { r_cc / cnt as f64 } else { 0.0 }) + r_fin / nf as f64;
            s.push_str(&format!(
                "C{tag} {arr} {tag} {cap:e}\nR{tag} {tag} d{tag} {r_ser:e}\n"
            ));
            s.push_str(
                &nmos
                    .with_nfin(nf)
                    .instance(tag, &format!("d{tag}"), gate, "0", "0"),
            );
        }
    }
    let ctl = format!(
        "op\nac lin 3 {f2} {f6}\n\
         let y0 = -i(vac)[0]\nlet y1 = -i(vac)[1]\nlet y2 = -i(vac)[2]\n\
         let r0 = real(1/y0)\nlet r1 = real(1/y1)\nlet r2 = real(1/y2)\n\
         let c0 = imag(y0)/(2*pi*{f2})\nlet c1 = imag(y1)/(2*pi*{f4})\nlet c2 = imag(y2)/(2*pi*{f6})\n\
         print r0\nprint r1\nprint r2\nprint c0\nprint c1\nprint c2\n"
    );
    s.push_str(&devices::control(tools, &ctl));
    s
}

/// Measure [`ActuatorAcPoint`] in live `ngspice 45.2` (BSIM-CMG OSDI) with
/// card+OSDI-aware caching in `dir`.
pub fn measure_actuator_rez(
    tools: &Tools,
    nmos: &Device,
    bank: &CapBank,
    code: CapCode,
    cfg: ParasiticCfg,
    (f0_hz, vdd, temp_c): (f64, f64, f64),
    dir: Option<&Path>,
) -> Result<ActuatorAcPoint, String> {
    let deck = actuator_rez_deck(tools, nmos, bank, code, cfg, (f0_hz, vdd, temp_c));
    let spec = portable_spec(tools, &deck)?;
    let cp = dir.map(|d| {
        d.join(format!(
            "{}.txt",
            wire_key::key("act-par", &nmos.model, &spec)
        ))
    });
    if let Some(p) = cp.as_deref()
        && let Ok(txt) = std::fs::read_to_string(p)
        && let Some(v) = txt
            .split_whitespace()
            .map(|w| w.parse::<f64>().ok())
            .collect::<Option<Vec<_>>>()
        && let Ok(a) = <[f64; 6]>::try_from(v)
        && a.iter().all(|x| x.is_finite() && *x > 0.0)
    {
        return Ok(ActuatorAcPoint {
            r_ohm: [a[0], a[1], a[2]],
            c_f: [a[3], a[4], a[5]],
        });
    }
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &deck).map_err(|e| e.to_string())?;
    check_dc_op(&out)?;
    let vals = ngspice::values(&out);
    let keys = ["r0", "r1", "r2", "c0", "c1", "c2"];
    let mut a = [0.0f64; 6];
    for (dst, k) in a.iter_mut().zip(keys) {
        *dst = vals
            .get(k)
            .copied()
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| format!("actuator_rez missing/invalid {k}:\n{out}"))?;
    }
    if let Some(p) = cp.as_deref() {
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        let s = a.map(|x| format!("{x:e}")).join(" ") + "\n";
        std::fs::write(p, s).map_err(|e| e.to_string())?;
    }
    Ok(ActuatorAcPoint {
        r_ohm: [a[0], a[1], a[2]],
        c_f: [a[3], a[4], a[5]],
    })
}

/// Trim-coverage summary of `bank` under BEOL MOM scale `mom_scale` at `k = 2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MomTrimCoverage {
    /// MOM capacitance scale factor (`0.85..=1.15`).
    pub mom_scale: f64,
    /// Minimum pull-up at `Code(255)` (also the `Code(255) -> Bypass` deadband), ppm.
    pub min_pull_ppm: f64,
    /// Maximum pull-up at `Code(0)`, ppm.
    pub max_pull_ppm: f64,
    /// Max negative drift covered before clamping at `Code(0)` under `PREBIAS_PPM`, ppm.
    pub neg_cover_ppm: f64,
    /// Max positive drift covered continuously (`Code(255)`) under `PREBIAS_PPM`, ppm.
    pub pos_cont_cover_ppm: f64,
    /// Residual detune at `−500 ppm` drift (with `PREBIAS_PPM = 500 ppm`) at best code, ppm.
    pub resid_m500_ppm: f64,
    /// Residual detune at `−286 ppm` (`+25 %` err, `+12 %` bias -> `−400.4 ppm` target), ppm.
    pub resid_m286_over_ppm: f64,
    /// Open-loop `2ω` detune shift at `Code(26)` (`0 ppm`, `PREBIAS_PPM`) without cap cal, ppm.
    pub open_loop_c26_shift_ppm: f64,
}

/// Compute [`MomTrimCoverage`] for `bank` scaled by `mom_scale` on design `d` and `sw`.
pub fn mom_trim_coverage(
    d: &Design,
    bank: &CapBank,
    sw: &SwitchUnit,
    mom_scale: f64,
) -> MomTrimCoverage {
    let sb = CapBank {
        c_base: bank.c_base * mom_scale,
        c_lsb: bank.c_lsb * mom_scale,
        ..*bank
    };
    let p0 = drifted_plant(d, 0.0, 0.0);
    let min_pull_ppm = residual_detune_ppm(d, &p0, CapAct::new(&sb, sw, CapCode::Code(255)), 2);
    let max_pull_ppm = residual_detune_ppm(d, &p0, CapAct::new(&sb, sw, CapCode::Code(0)), 2);
    let neg_cover_ppm = -(max_pull_ppm - PREBIAS_PPM);
    let pos_cont_cover_ppm = PREBIAS_PPM - min_pull_ppm;
    let p_m500 = drifted_plant(d, -500.0, PREBIAS_PPM);
    let c_m500 = pick_code(d, &sb, sw, -500.0, CapTrim::new(0.0, 0.0, PREBIAS_PPM));
    let resid_m500_ppm = residual_detune_ppm(d, &p_m500, CapAct::new(&sb, sw, c_m500), 2);
    let p_m286 = drifted_plant(d, -286.0, PREBIAS_PPM);
    let tr_over = CapTrim::new(0.25, crate::bank_trap_cap::BIAS_12_PCT, PREBIAS_PPM);
    let c_m286 = pick_code(d, &sb, sw, -286.0, tr_over);
    let resid_m286_over_ppm = residual_detune_ppm(d, &p_m286, CapAct::new(&sb, sw, c_m286), 2);
    let p_pre = drifted_plant(d, 0.0, PREBIAS_PPM);
    let f_nom = residual_detune_ppm(d, &p_pre, CapAct::new(bank, sw, CapCode::Code(26)), 2);
    let f_sc = residual_detune_ppm(d, &p_pre, CapAct::new(&sb, sw, CapCode::Code(26)), 2);
    MomTrimCoverage {
        mom_scale,
        min_pull_ppm,
        max_pull_ppm,
        neg_cover_ppm,
        pos_cont_cover_ppm,
        resid_m500_ppm,
        resid_m286_over_ppm,
        open_loop_c26_shift_ppm: f_sc - f_nom,
    }
}

/// One live `ngspice` parasitic `Re Z_act` measurement point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParasiticCase {
    /// Label of this parasitic case.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz 0.70 V`, `1`: `1 MHz 0.60 V`).
    pub pick: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Actuator code.
    pub code: CapCode,
    /// Parasitic configuration.
    pub cfg: ParasiticCfg,
}

const fn cnd(corner: &'static str, temp: f64) -> Cond {
    Cond { corner, temp }
}

const BP: CapCode = CapCode::Bypass;
const C0: CapCode = CapCode::Code(0);
const C26: CapCode = CapCode::Code(26);
const W0: WiringTier = WiringTier::None;
const W89: WiringTier = WiringTier::M89Overlay;
const W67: WiringTier = WiringTier::M67Spine;
const TLO: f64 = CONTACT_TCR_LO;
const TNM: f64 = CONTACT_TCR_NOM;
const THI: f64 = CONTACT_TCR_HI;

const fn pc(
    label: &'static str,
    (pick, corner, temp): (usize, &'static str, f64),
    code: CapCode,
    (contact_tcr, wiring, mom_scale): (f64, WiringTier, f64),
) -> ParasiticCase {
    ParasiticCase {
        label,
        pick,
        cond: cnd(corner, temp),
        code,
        cfg: ParasiticCfg {
            contact_tcr,
            wiring,
            mom_scale,
        },
    }
}

/// Live `ngspice 45.2` parasitic `Re Z_act(k = 2)` matrix covering contact TCR,
/// M8–M9 overlay vs M6–M7 spine array wiring, and BEOL MOM `±10 %` / `±15 %` spread
/// on the binding `10 MHz SS 125 °C` (`1.999 Ω` cliff) and `1 MHz SS/FF 125 °C` corners.
pub const PARASITIC_CASES: [ParasiticCase; 18] = [
    pc("10M SS125 BP base", (0, "SS", 125.0), BP, (0.0, W0, 1.0)),
    pc("10M SS125 BP TCR lo", (0, "SS", 125.0), BP, (TLO, W0, 1.0)),
    pc("10M SS125 BP TCR nom", (0, "SS", 125.0), BP, (TNM, W0, 1.0)),
    pc("10M SS125 BP TCR hi", (0, "SS", 125.0), BP, (THI, W0, 1.0)),
    pc("10M SS-40 BP TCR nom", (0, "SS", -40.0), BP, (TNM, W0, 1.0)),
    pc(
        "10M SS125 BP TCR+M89",
        (0, "SS", 125.0),
        BP,
        (TNM, W89, 1.0),
    ),
    pc(
        "10M SS125 BP TCR+M67",
        (0, "SS", 125.0),
        BP,
        (TNM, W67, 1.0),
    ),
    pc("10M SS125 C26 base", (0, "SS", 125.0), C26, (0.0, W0, 1.0)),
    pc(
        "10M SS125 C26 TCR+M89",
        (0, "SS", 125.0),
        C26,
        (TNM, W89, 1.0),
    ),
    pc(
        "10M SS125 C26 TCR+M67",
        (0, "SS", 125.0),
        C26,
        (TNM, W67, 1.0),
    ),
    pc(
        "10M SS125 C26 M89 -15%",
        (0, "SS", 125.0),
        C26,
        (TNM, W89, 0.85),
    ),
    pc(
        "10M SS125 C26 M89 +15%",
        (0, "SS", 125.0),
        C26,
        (TNM, W89, 1.15),
    ),
    pc("1M FF125 C0 base", (1, "FF", 125.0), C0, (0.0, W0, 1.0)),
    pc(
        "1M FF125 C0 M89 -10%",
        (1, "FF", 125.0),
        C0,
        (TNM, W89, 0.90),
    ),
    pc(
        "1M FF125 C0 M89 -15%",
        (1, "FF", 125.0),
        C0,
        (TNM, W89, 0.85),
    ),
    pc(
        "1M FF125 C0 M89 +15%",
        (1, "FF", 125.0),
        C0,
        (TNM, W89, 1.15),
    ),
    pc(
        "1M SS125 C0 M89 -15%",
        (1, "SS", 125.0),
        C0,
        (TNM, W89, 0.85),
    ),
    pc(
        "1M SS125 C26 M89 -15%",
        (1, "SS", 125.0),
        C26,
        (TNM, W89, 0.85),
    ),
];
