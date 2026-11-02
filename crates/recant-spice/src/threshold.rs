//! Threshold voltage of the ASAP7 devices by the constant-current method
//! (issue #86).
//!
//! The threshold is the gate-source voltage at which the drain current
//! reaches `I_crit = I0 × W_eff / L` at a small drain-source voltage
//! [`VDS`] (the linear-region threshold, the one that governs a TG, whose
//! devices conduct at `Vds ≈ 0`). `W_eff = nfin × (2 hfin + tfin)` is the
//! fin perimeter, from the card's `hfin` and `tfin` (ASAP7: 32 nm and
//! 6.5 nm, so 70.5 nm per fin), and `I0` is [`I0`]. The devices are the
//! INVx1 cell's (3 fins), with source and body at 0, so there is no body
//! bias; the PMOS gate is driven at minus the NMOS gate voltage. In a TG the
//! NMOS source rises with `V_in` above its grounded body (and the PMOS
//! source falls below its body at Vdd), so its threshold there is the
//! zero-bias value plus the (small, in a FinFET) body effect.

use crate::deck::Tools;
use crate::devices::{self, Pair};
use crate::{card, ngspice};

/// Current per square (`W_eff / L`) at the threshold, amperes.
pub const I0: f64 = 100e-9;

/// Drain-source voltage magnitude of the measurement, volts.
pub const VDS: f64 = 0.05;

/// Gate-voltage step of the sweep, volts.
pub const STEP: f64 = 0.001;

/// Gate-voltage magnitude at the end of the sweep, volts.
pub const VMAX: f64 = 0.8;

/// The thresholds of one NMOS and one PMOS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Threshold {
    /// NMOS threshold, volts.
    pub vtn: f64,
    /// PMOS threshold magnitude, volts.
    pub vtp: f64,
    /// NMOS criterion current, amperes.
    pub icrit_n: f64,
    /// PMOS criterion current, amperes.
    pub icrit_p: f64,
}

/// The sweep deck: both devices' drain-current magnitudes `idn` and `idp`
/// (amperes) against the NMOS gate voltage `v(g)` from 0 to [`VMAX`].
pub fn deck(tools: &Tools, p: &Pair, temp: f64) -> String {
    format!(
        "{}Vg g 0 0\nEgp gp 0 g 0 -1\nVdn dn 0 {VDS}\nVdp dp 0 -{VDS}\n{}{}{}",
        devices::header(tools, "constant-current threshold", temp, VMAX),
        p.nmos.instance("n", "dn", "g", "0", "0"),
        p.pmos.instance("p", "dp", "gp", "0", "0"),
        devices::control(
            tools,
            &format!("dc vg 0 {VMAX} {STEP}\nlet idn = -i(vdn)\nlet idp = i(vdp)\nprint idn idp\n")
        )
    )
}

/// The first `x` at which `y` rises through `target`, interpolating `ln y`
/// linearly (the subthreshold current is exponential in the gate voltage);
/// `None` if `y` never reaches `target` from below or a value at the
/// crossing is not positive.
pub fn crossing(x: &[f64], y: &[f64], target: f64) -> Option<f64> {
    let i = (1..y.len().min(x.len())).find(|&i| y[i - 1] < target && y[i] >= target)?;
    if y[i - 1] <= 0.0 {
        return None;
    }
    let (l0, l1, lt) = (y[i - 1].ln(), y[i].ln(), target.ln());
    Some(x[i - 1] + (x[i] - x[i - 1]) * (lt - l0) / (l1 - l0))
}

/// The criterion current of `nfin` fins of `model` in the converted card
/// library `lib`: [`I0`] × `nfin (2 hfin + tfin) / L`.
pub fn icrit(lib: &str, model: &str, nfin: u32, l: f64) -> Result<f64, String> {
    let get = |k: &str| card::param(lib, model, k).ok_or(format!("no {k} in {model}"));
    Ok(I0 * f64::from(nfin) * (2.0 * get("hfin")? + get("tfin")?) / l)
}

/// Measure both thresholds of `p` at `temp` °C. Fails unless both currents
/// are positive and rise through their criterion inside the sweep.
pub fn run(tools: &Tools, p: &Pair, temp: f64) -> Result<Threshold, String> {
    let lib = std::fs::read_to_string(&tools.models).map_err(|e| e.to_string())?;
    let icrit_n = icrit(&lib, &p.nmos.model, p.nmos.nfin, p.nmos.l)?;
    let icrit_p = icrit(&lib, &p.pmos.model, p.pmos.nfin, p.pmos.l)?;
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &deck(tools, p, temp))
        .map_err(|e| e.to_string())?;
    let t = ngspice::table(&out)?;
    let col = |n: &str| t.get(n).ok_or(format!("no {n} in the output:\n{out}"));
    let (vg, idn, idp) = (col("v-sweep")?, col("idn")?, col("idp")?);
    let want = (VMAX / STEP).round() as usize + 1;
    if vg.len() != want || idn.iter().chain(idp).any(|&i| i.is_nan() || i <= 0.0) {
        return Err(format!(
            "threshold sweep failed ({} of {want} points, or a current not positive)",
            vg.len()
        ));
    }
    let vt = |id: &[f64], ic: f64, name: &str| {
        crossing(vg, id, ic).ok_or(format!("{name} never reaches {ic:e} A"))
    };
    Ok(Threshold {
        vtn: vt(idn, icrit_n, "NMOS")?,
        vtp: vt(idp, icrit_p, "PMOS")?,
        icrit_n,
        icrit_p,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_is_log_linear() {
        let x = [0.0, 0.1, 0.2, 0.3];
        let y = [1e-9, 1e-8, 1e-7, 1e-6];
        let v = crossing(&x, &y, 1e-7 * 10f64.sqrt()).unwrap();
        assert!((v - 0.25).abs() < 1e-12, "{v}");
        assert_eq!(crossing(&x, &y, 1e-7), Some(0.2));
        assert_eq!(crossing(&x, &y, 1e-5), None);
        assert_eq!(crossing(&x, &y, 1e-10), None);
        assert_eq!(crossing(&x, &[0.0, 1e-8, 1e-7, 1e-6], 1e-9), None);
    }

    #[test]
    fn criterion_current_from_the_card() {
        let lib = ".model nmos_lvt bsimcmg_va type=1\n+ hfin=3.2e-008\n+ tfin=6.5e-009\n\
.model pmos_lvt bsimcmg_va type=-1\n+ hfin=3.2e-008\n";
        let i = icrit(lib, "nmos_lvt", 3, 2e-8).unwrap();
        assert!((i - 100e-9 * 3.0 * 70.5e-9 / 20e-9).abs() < 1e-15, "{i}");
        assert_eq!(
            icrit(lib, "pmos_lvt", 3, 2e-8).unwrap_err(),
            "no tfin in pmos_lvt"
        );
    }
}
