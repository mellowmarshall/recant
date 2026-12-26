use super::*;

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
        tools,
        &deck,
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
