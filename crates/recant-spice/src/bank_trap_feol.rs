//! SPICE characterization of ASAP7 FEOL MOS (`V_DC = 0 V` vs `V_DC = V_dd`)
//! and Calibre-PEX `DECAPx10_ASAP7_75t_SRAM` gate capacitors, `V_dd`-referenced
//! `pmos_sram` switches, and 24-trap stacked FEOL+BEOL area (issue #486).
//!
//! In `7nm_TT_160803.pm`, `nmos_sram` has `toxg = 1.80 nm`, `qmfactor = 2.5`,
//! `igcmod = 1` and `pmos_sram` has `toxg = 1.95 nm`, `qmfactor = 0`,
//! `igcmod = 1`. In [`crate::bank_trap_cap_run::segment_deck`], node `tp` and
//! the ground-switched `Con`/`Coff` plates sit at `0 V` DC (`V_gs = 0 V`, zero
//! gate tunneling). Tying thin-oxide MOS caps to `vdd` either floats `V(tp)_DC`
//! to `+0.640 V` (collapsing `C_act` by `-40.5 %` to `74.42 pF` at `Code(40)`
//! when `tp` is unbled) or draws `226.1 nA/trap` (`379.9 fJ/cycle` across `24`
//! traps at `10 MHz` = `35.9x` `D`) when a DC bleed tie holds `V(tp)_DC = 0 V`.

use std::path::Path;

use crate::bank::{Cx, Design};
use crate::bank_cosim_wire as wire;
use crate::bank_even::EVENS;
use crate::bank_trap_cap::{
    AREA_PER_FIN_M2, BEOL_MOM_F_PER_M2, CapBank, CapCode, SwitchUnit, TOTAL_TRAPS, switch_y,
};
use crate::deck::{GMIN, Tools};
use crate::devices::{self, Device};
use crate::{ngspice, pex, tgate_cap};

/// Trap harmonic frequencies (`k = 2, 4, 6` of `10 MHz`), Hz.
pub const TRAP_FREQS_HZ: [f64; 3] = [20e6, 40e6, 60e6];

/// DRC-clean ASAP7 SRAM decoupling capacitor cell in `pex_SRAM.sp`.
pub const DECAP_CELL: &str = "DECAPx10_ASAP7_75t_SRAM";

/// Footprint of [`DECAP_CELL`] (`1.188 µm × 0.270 µm`, `22` CPPs in LEF), `m²`.
pub const DECAP_AREA_M2: f64 = 1.188e-6 * 0.270e-6;

/// Total FinFET fins inside [`DECAP_CELL`] (`30` `nmos_sram` + `30` `pmos_sram`).
pub const DECAP_FINS: u32 = 60;

/// Active CPP fill factor of [`DECAP_CELL`] (`20` active CPPs / `22` total) `[I]`.
pub const DECAP_FIN_FILL: f64 = 20.0 / 22.0;

/// Extracted `Gate_1` + `V0LIG` + `LIG` gate strap resistance per fin (`~20 Ω`
/// per 3-fin finger in [`DECAP_CELL`] PEX) `[I]`, Ω·fin.
pub const GATE_OHM_FIN: f64 = 60.0;

/// `.op` + `.ac` characterization of a 1-fin MOS gate capacitor or PEX DECAP cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MosCapPoint {
    /// Effective capacitance `Im(Y(ω)) / ω` at [`TRAP_FREQS_HZ`], F.
    pub c_f: [f64; 3],
    /// Effective series resistance `Re(1 / Y(ω))` at [`TRAP_FREQS_HZ`], Ω.
    pub r_esr_ohm: [f64; 3],
    /// Magnitude of DC gate/rail leakage current `|I_dc|` from `.op`, A.
    pub i_leak_a: f64,
}

impl MosCapPoint {
    /// FEOL density (`F/m²`) of a 1-fin point at [`DECAP_FIN_FILL`] (`90.9 %`) `[I]`.
    pub fn density_decap_fill(&self) -> f64 {
        self.c_f[0] * DECAP_FIN_FILL / AREA_PER_FIN_M2
    }

    /// Exact FEOL density (`F/m²`) of a [`DECAP_CELL`] PEX point (`c_f[0] / DECAP_AREA_M2`).
    pub fn density_decap_cell(&self) -> f64 {
        self.c_f[0] / DECAP_AREA_M2
    }
}

/// Parameters for a 1-fin FEOL MOS gate capacitor `.op` + `.ac` measurement.
#[derive(Debug, Clone, Copy)]
pub struct MosCapSpec<'a> {
    /// Calibrated 1-fin NMOS or PMOS device.
    pub dev: &'a Device,
    /// `true` for PMOS (`S = D = B` at `vdd`), `false` for NMOS (`S = D` at `0`, `B = 0`).
    pub is_pmos: bool,
    /// 1-fin S/D contact resistance, Ω·fin.
    pub rc: f64,
    /// 1-fin gate strap resistance, Ω·fin.
    pub rg: f64,
    /// Supply rail `V_dd`, V.
    pub vdd: f64,
    /// DC bias `|V_gs|` across the MOS capacitor (`0.0` or `vdd`), V.
    pub v_dc: f64,
    /// Temperature, °C.
    pub temp: f64,
}

/// Strip host-path `.include` and `pre_osdi` lines so store keys track the
/// full deck and `.control` script portably across machines.
pub fn portable_deck(deck: &str) -> String {
    deck.lines()
        .filter(|l| !l.starts_with(".include ") && !l.starts_with("pre_osdi "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// [`portable_deck`] alone on `kept` model text, else followed by `model`.
pub fn feol_spec_with(deck: &str, model: &str, kept: &[(&str, u64)]) -> String {
    let p = portable_deck(deck);
    if crate::bank_card_key::kept(model, kept) {
        p
    } else {
        format!("{p}\n{model}")
    }
}

/// [`portable_deck`] plus `tools`'s model text when off `KEPT[0]` (`SRAM TT 25 °C`) or `KEPT_OSDI` (#586, #606).
pub fn feol_spec(tools: &Tools, deck: &str) -> Result<String, String> {
    let m = crate::bank_card_key::model_text(tools)?;
    Ok(feol_spec_with(deck, &m, &crate::bank_card_key::KEPT[..1]))
}

/// Reject `ngspice` outputs where DC `.op` fell back to `Transient op` or failed.
pub fn check_dc_op(out: &str) -> Result<(), String> {
    if out.contains("Transient op") || out.contains("op failed") {
        return Err(format!(
            "DC .op failed or fell back to Transient op:\n{out}"
        ));
    }
    Ok(())
}

fn run_checked(tools: &Tools, deck: &str) -> Result<String, String> {
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, deck).map_err(|e| e.to_string())?;
    check_dc_op(&out)?;
    Ok(out)
}

fn ac_print_block(src: &str) -> String {
    let [f0, f1, f2] = TRAP_FREQS_HZ;
    format!(
        "op\nlet i_dc = abs(i({src}))\nprint i_dc\n\
         ac lin 1 1e3 1e3\nlet g_dc = -real(i({src}))\n\
         ac lin 3 {f0} {f2}\n\
         let y0 = -i({src})[0] - ac1.g_dc\nlet y1 = -i({src})[1] - ac1.g_dc\nlet y2 = -i({src})[2] - ac1.g_dc\n\
         let c0 = imag(y0)/(2*pi*{f0})\nlet c1 = imag(y1)/(2*pi*{f1})\nlet c2 = imag(y2)/(2*pi*{f2})\n\
         let r0 = real(1/y0)\nlet r1 = real(1/y1)\nlet r2 = real(1/y2)\n\
         print c0\nprint c1\nprint c2\nprint r0\nprint r1\nprint r2\n"
    )
}

fn cached_floats<const N: usize>(
    dir: Option<&Path>,
    kind: &str,
    tag: &str,
    spec: &str,
    valid: impl Fn(&[f64; N]) -> bool,
    compute: impl FnOnce() -> Result<[f64; N], String>,
) -> Result<[f64; N], String> {
    let cp = dir.map(|d| d.join(format!("{}.txt", wire::key(kind, tag, spec))));
    if let Some(p) = cp.as_deref()
        && let Ok(s) = std::fs::read_to_string(p)
        && let Some(v) = s
            .split_whitespace()
            .map(|w| w.parse::<f64>().ok())
            .collect::<Option<Vec<_>>>()
        && let Ok(arr) = <[f64; N]>::try_from(v)
        && arr.iter().all(|x| x.is_finite())
        && valid(&arr)
    {
        return Ok(arr);
    }
    let arr = compute()?;
    if let Some(p) = cp.as_deref() {
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        let s = arr.map(|x| format!("{x:e}")).join(" ") + "\n";
        std::fs::write(p, s).map_err(|e| e.to_string())?;
    }
    Ok(arr)
}

fn run_mos_point(tools: &Tools, deck: &str) -> Result<[f64; 7], String> {
    let out = run_checked(tools, deck)?;
    let v = ngspice::values(&out);
    let keys = ["c0", "c1", "c2", "r0", "r1", "r2", "i_dc"];
    let mut xs = [0.0; 7];
    for (dst, k) in xs.iter_mut().zip(keys) {
        *dst = v
            .get(k)
            .copied()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("MOS cap missing {k}:\n{out}"))?;
    }
    if !(xs[..6].iter().all(|&x| x > 0.0) && xs[6] >= 0.0) {
        return Err(format!("MOS cap out of range:\n{out}"));
    }
    Ok(xs)
}

fn point_of(xs: [f64; 7]) -> MosCapPoint {
    MosCapPoint {
        c_f: [xs[0], xs[1], xs[2]],
        r_esr_ohm: [xs[3], xs[4], xs[5]],
        i_leak_a: xs[6].max(0.0),
    }
}

/// `.op` + `.ac` deck of 1 fin of `s.dev` wired as a 2-terminal MOS gate capacitor.
pub fn mos_cap_deck(tools: &Tools, s: MosCapSpec<'_>) -> String {
    let r_sd = 0.5 * s.rc;
    let (v_sd, v_g, body) = if s.is_pmos {
        (s.vdd, s.vdd - s.v_dc, "vdd")
    } else {
        (0.0, s.v_dc, "0")
    };
    let (hdr, inst, ctl, rg) = (
        devices::header(tools, "ASAP7 1-fin FEOL MOS capacitor", s.temp, s.vdd),
        s.dev.with_nfin(1).instance("mc", "sd", "g", "sd", body),
        devices::control(tools, &ac_print_block("vg")),
        s.rg,
    );
    format!(
        "{hdr}Vg g_p 0 dc {v_g} ac 1\nRg g_p g {rg:e}\nVsd sd_p 0 dc {v_sd}\nRsd sd_p sd {r_sd:e}\n{inst}{ctl}"
    )
}

/// Measure 1-fin [`MosCapPoint`] on calibrated BSIM-CMG OSDI cards (cached in `dir`).
pub fn measure_mos_cap(
    tools: &Tools,
    s: MosCapSpec<'_>,
    dir: Option<&Path>,
) -> Result<MosCapPoint, String> {
    let deck = mos_cap_deck(tools, s);
    cached_floats(
        dir,
        "mos-cap",
        &s.dev.model,
        &feol_spec(tools, &deck)?,
        |xs| xs[..6].iter().all(|&x| x > 0.0) && xs[6] >= 0.0,
        || run_mos_point(tools, &deck),
    )
    .map(point_of)
}

/// `.op` + `.ac` deck of Calibre-PEX [`DECAP_CELL`] biased at `v_dc` across `(VDD, VSS)`.
pub fn decap_pex_deck(
    tools: &Tools,
    pex_sram_sp: &str,
    vdd: f64,
    v_dc: f64,
    temp: f64,
) -> Result<String, String> {
    let sub = pex::extract(pex_sram_sp, DECAP_CELL)
        .ok_or_else(|| format!("missing {DECAP_CELL} in pex_SRAM.sp"))?;
    let ctl = devices::control(tools, &ac_print_block("vp"));
    Ok(format!(
        "* ASAP7 PEX DECAPx10_SRAM\n.include {}\n.temp {temp}\n.options gmin={GMIN}\n\
         Vdd vdd 0 {vdd}\n{sub}Vp p_top 0 dc {v_dc} ac 1\nXdec 0 p_top {DECAP_CELL}\n{ctl}",
        tools.models.display()
    ))
}

/// Measure Calibre-PEX [`DECAP_CELL`] at `v_dc` (`0.0 V` vs `0.70 V`, cached in `dir`).
pub fn measure_decap_pex(
    tools: &Tools,
    tools_dir: &Path,
    vdd: f64,
    v_dc: f64,
    temp: f64,
    dir: Option<&Path>,
) -> Result<MosCapPoint, String> {
    let sp = std::fs::read_to_string(tools_dir.join("asap7-lib/pex_SRAM.sp"))
        .map_err(|e| format!("pex_SRAM.sp: {e}"))?;
    let deck = decap_pex_deck(tools, &sp, vdd, v_dc, temp)?;
    cached_floats(
        dir,
        "decap-pex",
        DECAP_CELL,
        &feol_spec(tools, &deck)?,
        |xs| xs[..6].iter().all(|&x| x > 0.0) && xs[6] >= 0.0,
        || run_mos_point(tools, &deck),
    )
    .map(point_of)
}

/// `.ac` characterization deck of 1 ON fin (`V_g = 0`) and 1 OFF fin (`V_g = V_dd`)
/// of a `V_dd`-referenced `pmos` switch (`S = B = vdd`, drain at `V_dd` DC).
pub fn pmos_switch_deck(tools: &Tools, pmos: &Device, rc: f64, vdd: f64, temp: f64) -> String {
    let (f, one) = (tgate_cap::FREQ, pmos.with_nfin(1));
    let c = format!(
        "ac lin 1 {f} {f}\nlet g_on = -real(i(von))\nlet c_on = -imag(i(von))/(2*pi*{f})\n\
         let g_off = -real(i(voff))\nlet c_off = -imag(i(voff))/(2*pi*{f})\n\
         print g_on\nprint c_on\nprint g_off\nprint c_off\n"
    );
    let (hdr, on, off, ctl) = (
        devices::header(tools, "ASAP7 VDD-referenced PMOS switch", temp, vdd),
        one.instance("on", "d_on", "0", "vdd", "vdd"),
        one.instance("off", "d_off", "vdd", "vdd", "vdd"),
        devices::control(tools, &c),
    );
    format!(
        "{hdr}Von o_on 0 dc {vdd} ac 1\nRon o_on d_on {rc:e}\n{on}\
         Voff o_off 0 dc {vdd} ac 1\nRoff o_off d_off {rc:e}\n{off}{ctl}"
    )
}

/// Measure a `V_dd`-referenced PMOS [`SwitchUnit`] on calibrated BSIM-CMG OSDI cards.
pub fn measure_pmos_switch(
    tools: &Tools,
    pmos: &Device,
    rc: f64,
    vdd: f64,
    temp: f64,
    dir: Option<&Path>,
) -> Result<SwitchUnit, String> {
    let deck = pmos_switch_deck(tools, pmos, rc, vdd, temp);
    let xs = cached_floats(
        dir,
        "cap-psw",
        &pmos.model,
        &feol_spec(tools, &deck)?,
        |a| a[0] > 0.0 && a[1] > 0.0 && a[2] > 0.0 && a[3] >= 0.0,
        || {
            let out = run_checked(tools, &deck)?;
            let v = ngspice::values(&out);
            let g = |k: &str| v.get(k).copied().filter(|x| x.is_finite());
            let (Some(gon), Some(con), Some(goff), Some(coff)) =
                (g("g_on"), g("c_on"), g("g_off"), g("c_off"))
            else {
                return Err(format!("PMOS switch failed:\n{out}"));
            };
            if !(gon > 0.0 && con > 0.0 && goff >= 0.0 && coff > 0.0) {
                return Err(format!("PMOS switch out of range:\n{out}"));
            }
            Ok([1.0 / gon, con, coff, goff])
        },
    )?;
    Ok(SwitchUnit {
        r_on_fin: xs[0],
        c_on_fin: xs[1],
        c_off_fin: xs[2],
        g_off_fin: xs[3],
        r_contact_fin: rc,
    })
}

/// Self-consistent `.op` + `20 MHz` `.ac` check of a 1-trap `Code(c)` actuator
/// with BSIM-CMG MOS capacitors (`igcmod = 1`) and switches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BranchBiasCheck {
    /// DC bias of `tp` (floating on `Nbp` or clamped to `0 V` by `Lbleed`), V.
    pub v_tp_dc: f64,
    /// Floating DC bias of the ON branch internal node, V.
    pub v_on_dc: f64,
    /// Floating DC bias of the OFF branch internal node, V.
    pub v_off_dc: f64,
    /// Small-signal actuator capacitance at `20 MHz`, F.
    pub c_act_20mhz: f64,
    /// Small-signal actuator series resistance `Re(1 / Y)` at `20 MHz`, Ω.
    pub r_act_20mhz: f64,
    /// Total DC `V_dd` supply current (gate tunneling + switch leakage) per trap, A.
    pub i_vdd_dc: f64,
}

/// Configuration for [`vdd_branch_deck`] and [`measure_vdd_branch`].
#[derive(Debug, Clone, Copy)]
pub struct BranchSpec<'a> {
    /// Calibrated 1-fin NMOS (`Nbp` and optional NMOS unit switches).
    pub nmos: &'a Device,
    /// Calibrated 1-fin PMOS (`C_base` MOScap and optional PMOS unit switches/MOScaps).
    pub pmos: &'a Device,
    /// Capacitor + switch bank geometry.
    pub bank: &'a CapBank,
    /// Active integer code (`1 .. max_code`).
    pub code: u32,
    /// PMOS fins per LSB when `mos_array` is `true`.
    pub pmos_nfin_lsb: u32,
    /// Fraction (`0..=1`) of stacked capacitance supplied by FEOL MOS (`1 − mos_share` by MOM).
    pub mos_share: f64,
    /// Measured strong-inversion capacitance of 1 fin of `pmos`, F/fin.
    pub c_pmos_fin: f64,
    /// 1-fin S/D contact resistance, Ω·fin.
    pub rc: f64,
    /// 1-fin gate strap resistance, Ω·fin.
    pub rg: f64,
    /// Supply voltage `V_dd`, V.
    pub vdd: f64,
    /// Temperature, °C.
    pub temp: f64,
    /// `false`: `V_dd`-tied MOS+MOM `C_base` + pure MOM `Con`/`Coff` on NMOS switches;
    /// `true`: `V_dd`-biased MOS+MOM on both `C_base` and `Con`/`Coff` via PMOS switches.
    pub mos_array: bool,
    /// Hold `V(tp)_DC = 0 V` via a `1 H` DC bleed choke (open at `20 MHz`).
    pub dc_bleed_tp: bool,
}

/// Build `.op` + `.ac` deck for [`BranchSpec`] using a zero-capacitance AC
/// current probe (`Iac 0 tp dc 0 ac 1`, `Y = 1 / v(tp)`).
pub fn vdd_branch_deck(tools: &Tools, b: BranchSpec<'_>) -> String {
    let f = TRAP_FREQS_HZ[0];
    let c_on = b.code.min(b.bank.max_code());
    let c_off = b.bank.max_code() - c_on;
    let mom_sh = (1.0 - b.mos_share).clamp(0.0, 1.0);
    let fins_for = |cap_f: f64| ((cap_f * b.mos_share / b.c_pmos_fin).round() as u32).max(1);
    let (nf_cb, cb_mom, r_bp) = (
        fins_for(b.bank.c_base),
        b.bank.c_base * mom_sh,
        b.rc / b.bank.nfin_bypass as f64,
    );
    let (rg_cb, rsd_cb) = (b.rg / nf_cb as f64, 0.5 * b.rc / nf_cb as f64);
    let bleed = if b.dc_bleed_tp {
        "Rbleed tp bld 1e-2\nLbleed bld 0 1.0\n"
    } else {
        ""
    };
    let mut s = format!(
        "* ASAP7 VDD-biased trap actuator check\n.include {}\n.temp {}\n\
         .options rshunt=1e12 gmin=1e-12 reltol=1e-6 abstol=1e-11 vntol=1e-7 itl1=500\n\
         Vdd vdd 0 {}\nIac 0 tp dc 0 ac 1\n{bleed}Rbp tp dbp {r_bp:e}\n{}\
         Cbm tp vdd {cb_mom:e}\nRgcb tp gcb {rg_cb:e}\nRsdcb vdd sdcb {rsd_cb:e}\n{}",
        tools.models.display(),
        b.temp,
        b.vdd,
        b.nmos
            .with_nfin(b.bank.nfin_bypass)
            .instance("bp", "dbp", "0", "0", "0"),
        b.pmos
            .with_nfin(nf_cb)
            .instance("mcb", "sdcb", "gcb", "sdcb", "vdd"),
    );
    for (tag, cnt, is_on) in [("on", c_on, true), ("off", c_off, false)] {
        let cap = cnt as f64 * b.bank.c_lsb;
        if b.mos_array {
            let (nf_sw, nf_mc, c_mom) = (cnt * b.pmos_nfin_lsb, fins_for(cap), cap * mom_sh);
            let (r_sw, rg_m, rsd_m) = (
                b.rc / nf_sw as f64,
                b.rg / nf_mc as f64,
                0.5 * b.rc / nf_mc as f64,
            );
            let gate = if is_on { "0" } else { "vdd" };
            let mc = b.pmos.with_nfin(nf_mc).instance(
                &format!("mc{tag}"),
                &format!("sd{tag}"),
                &format!("g{tag}"),
                &format!("sd{tag}"),
                "vdd",
            );
            let sw = b.pmos.with_nfin(nf_sw).instance(
                &format!("sw{tag}"),
                &format!("d{tag}"),
                gate,
                "vdd",
                "vdd",
            );
            s.push_str(&format!(
                "Cm{tag} tp {tag} {c_mom:e}\nRg{tag} tp g{tag} {rg_m:e}\nRsd{tag} {tag} sd{tag} {rsd_m:e}\n{mc}\
                 Rsw{tag} {tag} d{tag} {r_sw:e}\n{sw}"
            ));
        } else {
            let nf_sw = cnt * b.bank.nfin_lsb;
            let r_sw = b.rc / nf_sw as f64;
            let gate = if is_on { "vdd" } else { "0" };
            let sw = b.nmos.with_nfin(nf_sw).instance(
                &format!("sw{tag}"),
                &format!("d{tag}"),
                gate,
                "0",
                "0",
            );
            s.push_str(&format!(
                "C{tag} tp {tag} {cap:e}\nRsw{tag} {tag} d{tag} {r_sw:e}\n{sw}"
            ));
        }
    }
    let ctl = format!(
        "op\nlet v_tp = v(tp)\nlet v_on = v(on)\nlet v_off = v(off)\nlet i_vdd = abs(i(vdd))\n\
         print v_tp\nprint v_on\nprint v_off\nprint i_vdd\n\
         ac lin 1 {f} {f}\nlet y = 1/v(tp)\nlet c_act = imag(y)/(2*pi*{f})\nlet r_act = real(1/y)\n\
         print c_act\nprint r_act\n"
    );
    s.push_str(&devices::control(tools, &ctl));
    s
}

/// Run [`vdd_branch_deck`] and cache [`BranchBiasCheck`] in `dir`.
pub fn measure_vdd_branch(
    tools: &Tools,
    b: BranchSpec<'_>,
    dir: Option<&Path>,
) -> Result<BranchBiasCheck, String> {
    let deck = vdd_branch_deck(tools, b);
    let xs = cached_floats(
        dir,
        "vdd-br",
        &b.pmos.model,
        &feol_spec(tools, &deck)?,
        |a| a[3] > 0.0 && a[4] > 0.0 && a[5] >= 0.0,
        || {
            let out = run_checked(tools, &deck)?;
            let v = ngspice::values(&out);
            let keys = ["v_tp", "v_on", "v_off", "c_act", "r_act", "i_vdd"];
            let mut res = [0.0; 6];
            for (dst, k) in res.iter_mut().zip(keys) {
                *dst = v
                    .get(k)
                    .copied()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("VDD branch missing {k}:\n{out}"))?;
            }
            if !(res[3] > 0.0 && res[4] > 0.0 && res[5] >= 0.0) {
                return Err(format!("VDD branch out of range:\n{out}"));
            }
            Ok(res)
        },
    )?;
    Ok(BranchBiasCheck {
        v_tp_dc: xs[0],
        v_on_dc: xs[1],
        v_off_dc: xs[2],
        c_act_20mhz: xs[3],
        r_act_20mhz: xs[4],
        i_vdd_dc: xs[5].max(0.0),
    })
}

/// Admittance of `bank` at `code` and `w` when `Bypass` uses `sw_bp` (NMOS to `0`)
/// and the `2^bits − 1` unit cells use `sw_lsb` (e.g. PMOS to `vdd`).
pub fn hybrid_act_y(
    bank: &CapBank,
    sw_bp: &SwitchUnit,
    sw_lsb: &SwitchUnit,
    code: CapCode,
    w: f64,
) -> Cx {
    let max_c = bank.max_code();
    let (bp_on, c_on) = match code {
        CapCode::Bypass => (true, 0),
        CapCode::Code(c) => (false, c.min(max_c)),
    };
    let c_off = max_c - c_on;
    let mut y = Cx::new(0.0, w * bank.c_base) + switch_y(sw_bp, bank.nfin_bypass, bp_on, w);
    for (cnt, on) in [(c_on, true), (c_off, false)] {
        if cnt > 0 {
            let yc = Cx::new(0.0, w * cnt as f64 * bank.c_lsb);
            let ys = switch_y(sw_lsb, cnt * bank.nfin_lsb, on, w);
            let sum = yc + ys;
            if sum.abs() > 0.0 {
                y = y + (yc * ys) / sum;
            }
        }
    }
    y
}

/// Smallest `nfin_lsb` (`1..=120`) for `sw_lsb` keeping `Re(1 / hybrid_act_y) <= r_max`
/// across all `257` codes and `k = 2, 4, 6` of `d`, returning `(nfin_lsb, worst_r)`.
pub fn min_lsb_fins_for_r(
    bank: &CapBank,
    sw_bp: &SwitchUnit,
    sw_lsb: &SwitchUnit,
    d: &Design,
    r_max: f64,
) -> Option<(u32, f64)> {
    for nf in 1..=120 {
        let cand = CapBank {
            nfin_lsb: nf,
            ..*bank
        };
        let mut worst = 0.0_f64;
        for &k in &EVENS {
            for code in
                std::iter::once(CapCode::Bypass).chain((0..=cand.max_code()).map(CapCode::Code))
            {
                let r = (Cx::new(1.0, 0.0) / hybrid_act_y(&cand, sw_bp, sw_lsb, code, d.w(k))).re;
                worst = worst.max(r);
            }
        }
        if worst <= r_max {
            return Some((nf, worst));
        }
    }
    None
}

/// 24-trap capacitor + switch area comparison across DC-bias topologies (`mm²`) `[I]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopologyArea {
    /// Total stacked density (`BEOL_MOM + FEOL_0V`) when plates sit at `0 V` DC, `F/m²` `[I]`.
    pub stacked_0v_f_per_m2: f64,
    /// Total stacked density (`BEOL_MOM + FEOL_VDD`) when plates sit at `0.70 V` DC, `F/m²` `[I]`.
    pub stacked_vdd_f_per_m2: f64,
    /// Pure BEOL M2–M7 MOM across 24 traps (`12.030 nF`), `mm²` `[I]`.
    pub pure_mom_mm2: f64,
    /// Ground-switched (`0 V` DC) FEOL MOS + BEOL MOM across 24 traps, `mm²` `[I]`.
    pub stacked_0v_mm2: f64,
    /// `V_dd`-tied `C_base` (`0.70 V` stacked) + pure BEOL MOM switched array (`0 V`), `mm²` `[I]`.
    pub vdd_cbase_mom_array_mm2: f64,
    /// `V_dd`-tied `C_base` (`0.70 V` stacked) + `0 V`-stacked switched array, `mm²` `[I]`.
    pub vdd_cbase_0v_array_mm2: f64,
    /// Full `0.70 V` strong-inversion stacked FEOL+BEOL (`C_base` + PMOS-switched array), `mm²` `[I]`.
    pub full_vdd_stacked_mm2: f64,
    /// Ground-referenced NMOS switch area (`nfin_lsb = bank.nfin_lsb`), `mm²` `[I]`.
    pub nmos_switch_mm2: f64,
    /// Hybrid NMOS-bypass + `V_dd`-referenced PMOS-array switch area (`pmos_nfin_lsb`), `mm²` `[I]`.
    pub pmos_hybrid_switch_mm2: f64,
}

/// Compute 24-trap [`TopologyArea`] from SPICE-measured `0 V` and `V_dd` FEOL densities.
pub fn compare_topology_areas(
    bank: &CapBank,
    feol_0v_f_per_m2: f64,
    feol_vdd_f_per_m2: f64,
    pmos_nfin_lsb: u32,
) -> TopologyArea {
    let n = TOTAL_TRAPS as f64;
    let c_base_tot = n * bank.c_base;
    let c_sw_tot = n * bank.max_code() as f64 * bank.c_lsb;
    let c_tot = c_base_tot + c_sw_tot;
    let d0 = BEOL_MOM_F_PER_M2 + feol_0v_f_per_m2;
    let dv = BEOL_MOM_F_PER_M2 + feol_vdd_f_per_m2;
    let pmos_fins = bank.nfin_bypass + bank.max_code() * pmos_nfin_lsb;
    TopologyArea {
        stacked_0v_f_per_m2: d0,
        stacked_vdd_f_per_m2: dv,
        pure_mom_mm2: (c_tot / BEOL_MOM_F_PER_M2) * 1e6,
        stacked_0v_mm2: (c_tot / d0) * 1e6,
        vdd_cbase_mom_array_mm2: (c_base_tot / dv + c_sw_tot / BEOL_MOM_F_PER_M2) * 1e6,
        vdd_cbase_0v_array_mm2: (c_base_tot / dv + c_sw_tot / d0) * 1e6,
        full_vdd_stacked_mm2: (c_tot / dv) * 1e6,
        nmos_switch_mm2: n * bank.total_fins() as f64 * AREA_PER_FIN_M2 * 1e6,
        pmos_hybrid_switch_mm2: n * pmos_fins as f64 * AREA_PER_FIN_M2 * 1e6,
    }
}
