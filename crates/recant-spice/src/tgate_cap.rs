//! The capacitance a transmission gate puts on its own output node
//! (issue #94): junction, overlap and channel charge of both devices, as
//! the stage's load sees it.
//!
//! **Method.** One TG (with its contacts) between `a` and `y`, both at the
//! DC signal voltage `V_in` (`Vds = 0`, the TG on: NMOS gate at Vdd, PMOS
//! gate at 0). A 1 V small-signal source drives the output side, the other
//! side is held at AC ground, and ngspice's `.ac` admittance at [`FREQ`]
//! gives `C = Im(Y) / ω`. At that frequency the TG's own `R·C` corner (tens
//! of GHz) adds a relative error of order `(ω R C)²`, under 1e-6. Every
//! gate, body and the held side are AC ground, so the value counts each
//! device capacitance from the output node once.

use crate::deck::Tools;
use crate::devices::{self, Tg};
use crate::{ngspice, tgate};

/// The small-signal frequency, hertz.
pub const FREQ: f64 = 1e6;

/// The capacitance deck for `p` at supply `vdd`, `temp` °C and signal
/// voltage `v_in`; `side` 1 drives the TG's second node (`contact.1`),
/// 0 its first. Prints `c_out` (F) and `g_out` (S).
pub fn deck(tools: &Tools, p: &Tg, vdd: f64, temp: f64, v_in: f64, side: usize) -> String {
    let (x, y) = if side == 1 { ("h", "o") } else { ("o", "h") };
    format!(
        "{}Vo o 0 dc {v_in} ac 1\nVh h 0 dc {v_in}\n{}{}",
        devices::header(tools, "transmission gate output capacitance", temp, vdd),
        tgate::tg(p, "1", x, y, false, true, true),
        devices::control(
            tools,
            &format!(
                "ac lin 1 {FREQ} {FREQ}\nlet c_out = -imag(i(vo))/(2*pi*{FREQ})\n\
                 let g_out = -real(i(vo))\nprint c_out\nprint g_out\n"
            )
        )
    )
}

/// Run [`deck`]: the capacitance in farads. Fails unless the capacitance
/// and the conductance are positive and finite (ngspice can return a
/// failed operating point without an error).
pub fn run(
    tools: &Tools,
    p: &Tg,
    vdd: f64,
    temp: f64,
    v_in: f64,
    side: usize,
) -> Result<f64, String> {
    let out = ngspice::run(
        &tools.ngspice,
        &tools.lib_dir,
        &deck(tools, p, vdd, temp, v_in, side),
    )
    .map_err(|e| e.to_string())?;
    let v = ngspice::values(&out);
    match (v.get("c_out"), v.get("g_out")) {
        (Some(&c), Some(&g)) if c.is_finite() && c > 0.0 && g.is_finite() && g > 0.0 => Ok(c),
        _ => Err(format!(
            "output capacitance run failed at {v_in} V, side {side}:\n{out}"
        )),
    }
}

/// The largest output capacitance of `p` on `side` over `V_in` = 0,
/// `vdd / 2` and `vdd`, farads.
pub fn max_over_swing(
    tools: &Tools,
    p: &Tg,
    vdd: f64,
    temp: f64,
    side: usize,
) -> Result<f64, String> {
    [0.0, vdd / 2.0, vdd]
        .iter()
        .map(|&v| run(tools, p, vdd, temp, v, side))
        .try_fold(0.0, |m, c| Ok(f64::max(m, c?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    #[test]
    fn deck_text() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 3,
        };
        let tg = Tg {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
            contact: (10.0, 20.0),
        };
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        };
        let s = deck(&tools, &tg, 0.7, 25.0, 0.35, 1);
        assert!(s.contains("Vo o 0 dc 0.35 ac 1\nVh h 0 dc 0.35\n"), "{s}");
        // side 1: the driven node is the TG's second node, behind contact.1
        assert!(
            s.contains("R1ny o 1ny 20\n") && s.contains("R1nx h 1nx 10\n"),
            "{s}"
        );
        assert!(s.contains("N1n 1nx vdd 1ny 0 nmos_lvt L=2e-8 nfin=3\n"));
        assert!(s.contains("ac lin 1 1000000 1000000\nlet c_out = -imag(i(vo))/(2*pi*1000000)\n"));
        let s0 = deck(&tools, &tg, 0.7, 25.0, 0.35, 0);
        assert!(s0.contains("R1nx o 1nx 10\n"), "{s0}");
    }
}
