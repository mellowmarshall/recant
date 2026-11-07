//! The decks of the bank co-simulation ([`crate::bank_cosim`], issue #295):
//! a chain deck with the ideal clock source of each banked phase replaced
//! by #18's bank on that phase's rail, the replicated block and the R–C
//! rest.
//!
//! **Per banked phase `p`** (node and element names carry `p`): the chain's
//! source `Vph<p> ph<p> 0 …` becomes the 0 V meter `Vph<p> ph<p> bk<p> 0`,
//! so every device on the rail draws from the bank node `bk<p>`; the
//! current mirror `Fblk<p>` adds `R − 1` copies of the block's rail
//! current; the rest of the rail is #18's R–C (`RL<p>`, `CL<p>`); the
//! bank is the static capacitance `CS<p>` and per resonator `m` the
//! motional resistance, a gyrator inductor (`L = C_x/g²`, [`GYRATOR`]) and
//! the motional capacitor. The sustainer injects into `dr<p>`, metered into
//! the node by `Vdrv<p>`. Each bank state starts at the operating point of
//! its phase's target wave (`.ic`). Every phase's bank is the same design,
//! shifted to its own phase.

use crate::bank::{Cx, Design};
use crate::bank_cosim::{Drive, Split, theta};
use crate::clocks::Timing;
use std::fmt::Write as _;

/// The gyrators' transconductance, S.
pub const GYRATOR: f64 = 1e-3;

/// One banked phase of a deck: the phase, its split and its sustainer's
/// lines (current into `dr<p>`).
pub struct Rail<'a> {
    /// The phase.
    pub ph: usize,
    /// The rail split.
    pub split: &'a Split,
    /// The sustainer's deck lines.
    pub drive: String,
}

/// `Σ_k Re{x_k e^{jkθ}}` over the bank's harmonics.
pub fn wave(d: &Design, x: &dyn Fn(usize) -> Cx, th: f64) -> f64 {
    d.bank
        .harmonics()
        .map(|k| (x(k) * Cx::polar(1.0, k as f64 * th)).re)
        .sum()
}

/// The steady-state drive `j` of phase `ph` as sources into `dr<ph>`: per
/// harmonic a sine at the bank's phase, and the DC term.
pub fn sines(d: &Design, t: &Timing, ph: usize, j: &Drive) -> String {
    let mut out = String::new();
    let tp = t.peak(ph);
    for (k, jk) in d.bank.harmonics().zip(&j.j) {
        // Re{J e^{jk(ωx − ωt_p)}} = a cos kωx + b sin kωx
        let jj = *jk * Cx::polar(1.0, -d.w(k) * tp);
        let (a, b) = (jj.re, -jj.im);
        let deg = a.atan2(b).to_degrees();
        let f = d.pick.f * k as f64;
        let _ = writeln!(
            out,
            "I{ph}_{k} 0 dr{ph} SIN(0 {:e} {f:e} 0 0 {deg:e})",
            a.hypot(b)
        );
    }
    let _ = writeln!(out, "IDC{ph} 0 dr{ph} DC {:e}", j.dc);
    out
}

/// The co-simulation deck: the chain deck `body` with every rail of
/// `rails` banked (timing `t`).
pub fn deck(body: &str, d: &Design, t: &Timing, rails: &[Rail]) -> Result<String, String> {
    let srcs: Vec<String> = rails.iter().map(|r| format!("Vph{} ph{} 0 ", r.ph, r.ph)).collect();
    for s in &srcs {
        if !body.lines().any(|l| l.starts_with(s.as_str())) {
            return Err(format!("no source `{s}` in the chain deck"));
        }
    }
    let mut out: String = body
        .lines()
        .filter(|l| !srcs.iter().any(|s| l.starts_with(s.as_str())))
        .map(|l| format!("{l}\n"))
        .collect();
    let mut ic = Vec::new();
    for r in rails {
        bank(&mut out, &mut ic, d, t, r);
    }
    for c in ic.chunks(8) {
        let v: Vec<String> = c.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        let _ = writeln!(out, ".ic {}", v.join(" "));
    }
    Ok(out)
}

/// The lines and the start of one banked rail.
fn bank(out: &mut String, ic: &mut Vec<(String, f64)>, d: &Design, t: &Timing, r: &Rail) {
    let (p, s) = (r.ph, r.split);
    let th0 = theta(t, p, 0.0);
    let dc = d.pick.vdd / 2.0;
    let g = GYRATOR;
    ic.push((format!("bk{p}"), d.target_at(th0)));
    let _ = writeln!(out, "Vph{p} ph{p} bk{p} 0\nFblk{p} 0 bk{p} Vph{p} {}", s.replicas - 1);
    let _ = writeln!(out, "CS{p} bk{p} 0 {:e}", d.c0());
    for (m, res) in d.res.iter().enumerate() {
        let w = |k: usize| d.w(k);
        let im = |k: usize| d.target(k) / res.z(w(k));
        let _ = writeln!(out, "R{p}_{m} bk{p} a{p}_{m} {:e}", res.rm);
        let _ = writeln!(
            out,
            "GL{p}_{m} a{p}_{m} b{p}_{m} x{p}_{m} 0 {g:e}\nGX{p}_{m} 0 x{p}_{m} a{p}_{m} b{p}_{m} {g:e}"
        );
        let _ = writeln!(
            out,
            "CX{p}_{m} x{p}_{m} 0 {:e}\nCM{p}_{m} b{p}_{m} 0 {:e}",
            res.lm * g * g,
            res.cm
        );
        ic.push((format!("x{p}_{m}"), wave(d, &im, th0) / g));
        let vc = |k: usize| im(k) / Cx::new(0.0, w(k) * res.cm);
        ic.push((format!("b{p}_{m}"), dc + wave(d, &vc, th0)));
    }
    if s.rest.c > 0.0 {
        let _ = writeln!(out, "RL{p} bk{p} l{p} {:e}\nCL{p} l{p} 0 {:e}", s.rest.r(), s.rest.c);
        let vl = |k: usize| d.target(k) / Cx::new(1.0, d.w(k) * s.rest.tau);
        ic.push((format!("l{p}"), dc + wave(d, &vl, th0)));
    }
    let _ = writeln!(out, "Vdrv{p} dr{p} bk{p} 0");
    out.push_str(&r.drive);
}

/// The vectors of phase `ph`'s bank the co-simulation analysis reads, in
/// the order [`crate::bank_cosim::cosim_cycles`] reads them.
pub fn vectors(d: &Design, ph: usize, s: &Split) -> Vec<String> {
    let mut v = vec![format!("v(bk{ph})")];
    for m in 0..d.res.len() {
        v.extend([
            format!("v(a{ph}_{m})"),
            format!("v(b{ph}_{m})"),
            format!("v(x{ph}_{m})"),
        ]);
    }
    if s.rest.c > 0.0 {
        v.push(format!("v(l{ph})"));
    }
    v.extend([format!("i(vph{ph})"), format!("i(vdrv{ph})")]);
    v
}
