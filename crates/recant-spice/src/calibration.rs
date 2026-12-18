//! Leakage calibration of the ASAP7 cards on BSIM-CMG 111.
//!
//! The ASAP7 cards target BSIM-CMG 107; on the 111 code their subthreshold
//! leakage is low by a factor equal to a small threshold-voltage offset
//! (issue #14: INVx1 LVT TT leakage −44% with the input low, −21% with it
//! high). A `dvtshift` per polarity, fitted to the two LVT TT Liberty leakage
//! values only, removes the gap. Checks against Liberty data that the fit did
//! not use (2026-11-02; ngspice 45.2, gmin 1e-18, the Liberty driver
//! waveforms, all 49 table points, differences under 1 ps not counted):
//!
//! - LVT TT delays and transitions: within 3.1% (uncalibrated: the output
//!   fall delay was off by up to 41%, mean 8.8%).
//! - The same shifts on SLVT, RVT and SRAM at TT, on SLVT, LVT, RVT and SRAM
//!   at SS (0.63 V, 100 °C), and on SLVT, LVT and RVT at FF (0.77 V, 0 °C):
//!   delays within 4.5% (mean absolute error 1.4–2.6%), leakage within 7.2%
//!   except RVT FF with the input high (−13.6%). On SRAM FF (0.77 V, 0 °C),
//!   the same shifts keep delays within 3.3% (mean absolute error 1.3%), with
//!   leakage +5.4% input-low and −37.0% input-high (uncalibrated +4% / −52%).
//! - Each case's own fit lands near the same values (NMOS −15.0 to −17.9 mV,
//!   PMOS −4.8 to −9.7 mV, including SRAM SS at −16.9 / −4.8 mV, #2098),
//!   except SRAM TT NMOS (+0.3 mV) and SRAM FF (0.77 V, 0 °C), where
//!   PMOS input-high leakage is responsive (−52% uncalibrated, −37.0% with
//!   LVT-TT) but BSIM-CMG 111's non-subthreshold NMOS-off floor sits above
//!   Liberty's 18.3236 pW target (+4% uncalibrated, +5.4% at −16.1 mV) so
//!   `fit` cannot converge.

/// A threshold-voltage shift for one model card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift<'a> {
    /// The model name, e.g. `nmos_lvt`.
    pub model: &'a str,
    /// The `dvtshift` value, volts.
    pub dvtshift: f64,
}

/// LVT devices, TT corner, 25 °C: fitted to the INVx1_ASAP7_75t_L leakage
/// of `asap7sc7p5t_INVBUF_LVT_TT_nldm_220122.lib` (2026-11-02).
pub const LVT_TT: [Shift<'static>; 2] = [
    Shift {
        model: "nmos_lvt",
        dvtshift: -0.0161,
    },
    Shift {
        model: "pmos_lvt",
        dvtshift: -0.0062,
    },
];

/// The [`LVT_TT`] shifts as `(nmos, pmos)`, volts: the values #14 carries
/// unchanged to every flavor and corner (see the module notes). The T-gate
/// sweep fits each case instead (#94, `Case::fit`); the S2LAL benches keep
/// these.
pub const LVT_TT_PAIR: (f64, f64) = (LVT_TT[0].dvtshift, LVT_TT[1].dvtshift);

/// Apply `shifts` to a converted model library; `None` if a model is missing.
pub fn apply(lib: &str, shifts: &[Shift<'_>]) -> Option<String> {
    shifts.iter().try_fold(lib.to_string(), |acc, s| {
        crate::card::set_param(&acc, s.model, "dvtshift", &s.dvtshift.to_string())
    })
}

/// Fit the `dvtshift` of an NMOS and a PMOS model so that an inverting
/// cell's leakage matches `target = (input low, input high)` (pW) within the
/// fraction `tol`. With the input low the NMOS is off and sets the leakage;
/// with it high the PMOS does. `leak(dn, dp)` simulates both leakages for the
/// shifts `dn`, `dp` (volts). Each shift takes secant steps on the logarithm
/// of its leakage (subthreshold current is exponential in the threshold),
/// starting from 0 and −10 mV. Returns `(dn, dp)`.
pub fn fit(
    target: (f64, f64),
    tol: f64,
    mut leak: impl FnMut(f64, f64) -> Result<(f64, f64), String>,
) -> Result<(f64, f64), String> {
    let (tn, tp) = (target.0.ln(), target.1.ln());
    let mut prev = (0.0, 0.0);
    let l = leak(prev.0, prev.1)?;
    let mut lprev = (l.0.ln(), l.1.ln());
    let mut cur = (-0.01, -0.01);
    for _ in 0..12 {
        let l = leak(cur.0, cur.1)?;
        let lc = (l.0.ln(), l.1.ln());
        if (lc.0 - tn).abs() < tol && (lc.1 - tp).abs() < tol {
            return Ok(cur);
        }
        let step = |x: f64, xp: f64, y: f64, yp: f64, t: f64| {
            if (y - yp).abs() < 1e-12 {
                x
            } else {
                x - (y - t) * (x - xp) / (y - yp)
            }
        };
        let next = (
            step(cur.0, prev.0, lc.0, lprev.0, tn),
            step(cur.1, prev.1, lc.1, lprev.1, tp),
        );
        (prev, lprev, cur) = (cur, lc, next);
    }
    Err(format!("no fit within {tol} after 12 steps (last {cur:?})"))
}
