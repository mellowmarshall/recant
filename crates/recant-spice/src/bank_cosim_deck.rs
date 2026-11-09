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
    /// The node's even phasors `v[2], v[4], v[6]` to start from (V, the
    /// phase's reference; issue #398): the rail model's steady state, for
    /// a bank with traps ([`crate::bank_even::with_traps`]), whose envelope
    /// (hundreds of cycles at Q 3500) a run of a few cycles cannot fill.
    /// `None`: the odd target wave only.
    pub even: Option<[Cx; 3]>,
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
    let srcs: Vec<String> = rails
        .iter()
        .map(|r| format!("Vph{} ph{} 0 ", r.ph, r.ph))
        .collect();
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
    // the even start: Σ_k Re{x_k e^{jkθ₀}} over k = 2, 4, 6
    let ev = |x: &dyn Fn(usize, Cx) -> Cx| -> f64 {
        r.even.map_or(0.0, |e| {
            crate::bank_even::EVENS
                .iter()
                .zip(e)
                .map(|(&k, v)| (x(k, v) * Cx::polar(1.0, k as f64 * th0)).re)
                .sum()
        })
    };
    ic.push((format!("bk{p}"), d.target_at(th0) + ev(&|_, v| v)));
    let _ = writeln!(
        out,
        "Vph{p} ph{p} bk{p} 0\nFblk{p} 0 bk{p} Vph{p} {}",
        s.replicas - 1
    );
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
        let ie = |k: usize, v: Cx| v / res.z(w(k));
        ic.push((format!("x{p}_{m}"), (wave(d, &im, th0) + ev(&ie)) / g));
        let vc = |k: usize| im(k) / Cx::new(0.0, w(k) * res.cm);
        let ve = |k: usize, v: Cx| ie(k, v) / Cx::new(0.0, w(k) * res.cm);
        ic.push((format!("b{p}_{m}"), dc + wave(d, &vc, th0) + ev(&ve)));
    }
    if s.rest.c > 0.0 {
        let _ = writeln!(
            out,
            "RL{p} bk{p} l{p} {:e}\nCL{p} l{p} 0 {:e}",
            s.rest.r(),
            s.rest.c
        );
        let vl = |k: usize| d.target(k) / Cx::new(1.0, d.w(k) * s.rest.tau);
        let el = |k: usize, v: Cx| v / Cx::new(1.0, d.w(k) * s.rest.tau);
        ic.push((format!("l{p}"), dc + wave(d, &vl, th0) + ev(&el)));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Load, PICKS, QModel};
    use crate::bank_cosim::timing;
    use crate::clocks::TICKS;
    use crate::lal2_prefix as px;
    use std::f64::consts::PI;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[1], (data, none), QModel::Equal)
    }

    fn split() -> Split {
        Split {
            c_block: 7e-15,
            replicas: 1000,
            rest: Load {
                c: C_REF - 7e-12,
                tau: 1e-11,
            },
        }
    }

    fn drive(d: &Design) -> Drive {
        Drive {
            j: d.bank
                .harmonics()
                .map(|k| Cx::new(1e-6 * k as f64, 2e-6))
                .collect(),
            dc: 3e-9,
        }
    }

    /// The sum of the deck's sine sources into `dr<ph>` at time `x`.
    fn sum_at(text: &str, ph: usize, x: f64) -> f64 {
        let mut sum = 0.0;
        for line in text
            .lines()
            .filter(|l| l.starts_with(&format!("I{ph}_")) && l.contains(&format!(" 0 dr{ph} SIN(")))
        {
            let args = line.split_once("SIN(").map_or("", |x| x.1);
            let f: Vec<f64> = args
                .split([')', ' '])
                .filter_map(|w| w.parse().ok())
                .collect();
            // SIN(0 amp f 0 0 ph)
            sum += f[1] * (2.0 * PI * f[2] * x + f[5].to_radians()).sin();
        }
        sum
    }

    #[test]
    fn every_phase_has_its_bank_and_its_drive_in_phase() {
        let d = design();
        let t = timing(&px::PICKS[1]);
        let (s, j) = (split(), drive(&d));
        let body: String = (0..TICKS)
            .map(|p| format!("Vph{p} ph{p} 0 PWL(0 0 1 1)\n"))
            .chain(["Vin in 0 0\n".to_string()])
            .collect();
        let rails: Vec<Rail> = (0..TICKS)
            .map(|ph| Rail {
                ph,
                split: &s,
                drive: sines(&d, &t, ph, &j),
                even: None,
            })
            .collect();
        let text = deck(&body, &d, &t, &rails).unwrap();
        assert!(text.contains("Vin in 0 0\n"));
        for p in 0..TICKS {
            assert!(!text.contains(&format!("Vph{p} ph{p} 0 ")), "{p}");
            assert!(text.contains(&format!(
                "Vph{p} ph{p} bk{p} 0\nFblk{p} 0 bk{p} Vph{p} 999\n"
            )));
            assert!(text.contains(&format!("CS{p} bk{p} 0 {:e}\n", d.c0())));
            assert!(text.contains(&format!("Vdrv{p} dr{p} bk{p} 0\n")));
            for (m, r) in d.res.iter().enumerate() {
                assert!(text.contains(&format!("R{p}_{m} bk{p} a{p}_{m} {:e}\n", r.rm)));
                assert!(text.contains(&format!(
                    "CX{p}_{m} x{p}_{m} 0 {:e}\n",
                    r.lm * GYRATOR * GYRATOR
                )));
                assert!(text.contains(&format!("CM{p}_{m} b{p}_{m} 0 {:e}\n", r.cm)));
            }
            // each phase starts on its own target and its sines are
            // Re{J e^{jkθ}} at its own bank phase
            let th0 = theta(&t, p, 0.0);
            assert!(text.contains(&format!("v(bk{p})={:e}", d.target_at(th0))));
            for x in [0.0, 0.123 * t.cycle(), 0.77 * t.cycle()] {
                let (got, want) = (sum_at(&text, p, x) + j.dc, j.at(&d, theta(&t, p, x)));
                assert!(
                    (got - want).abs() < 1e-9 * want.abs().max(1e-6),
                    "{got} {want}"
                );
            }
            assert!(text.contains(&format!("IDC{p} 0 dr{p} DC 3e-9")));
        }
        assert_eq!(text.matches("\nGL").count(), TICKS * d.res.len());
        // a deck without one of the rails' sources is refused
        assert!(deck("Vph2 ph2 0 0\n", &d, &t, &rails).is_err());
        // the analysis reads every phase's bank
        let v = vectors(&d, 5, &s);
        assert_eq!(v[0], "v(bk5)");
        assert_eq!(v.len(), 1 + 3 * d.res.len() + 3);
    }

    #[test]
    fn a_trapped_rail_starts_at_its_even_steady_state() {
        // with an even start, the node and the trap at 2ω start with the
        // even phasors by hand: the node Re{V₂ e^{j2θ₀}}, the trap's
        // motional current Re{V₂/Z(2ω) e^{j2θ₀}} (its gyrator node, over
        // g); without one the deck is the odd wave's
        let d = crate::bank_even::with_traps(&design(), 100e-15);
        let t = timing(&px::PICKS[1]);
        let (s, j) = (split(), drive(&d));
        let e = [Cx::new(2e-3, -1e-3), Cx::default(), Cx::default()];
        let text = |even| {
            let r = Rail {
                ph: 3,
                split: &s,
                drive: sines(&d, &t, 3, &j),
                even,
            };
            deck("Vph3 ph3 0 0\n", &d, &t, &[r]).unwrap()
        };
        let ic = |text: &str, n: &str| -> f64 {
            let key = format!("v({n})=");
            let at = text.find(&key).unwrap() + key.len();
            let end = text[at..].find([' ', '\n']).unwrap();
            text[at..at + end].parse().unwrap()
        };
        let (with, without) = (text(Some(e)), text(None));
        let th0 = theta(&t, 3, 0.0);
        let at = |x: Cx| (x * Cx::polar(1.0, 2.0 * th0)).re;
        let dv = ic(&with, "bk3") - ic(&without, "bk3");
        assert!((dv - at(e[0])).abs() < 1e-12, "{dv} {}", at(e[0]));
        let m = d.res.iter().position(|r| r.k == 2).unwrap();
        let tr = d.res[m];
        let dx = ic(&with, &format!("x3_{m}")) - ic(&without, &format!("x3_{m}"));
        let want = at(e[0] / tr.z(d.w(2))) / GYRATOR;
        assert!((dx - want).abs() < 1e-9 * want.abs(), "{dx} {want}");
        // the trap carries the even current: much more than an odd resonator
        let dx0 = ic(&with, "x3_0") - ic(&without, "x3_0");
        assert!(dx.abs() > 100.0 * dx0.abs(), "{dx} {dx0}");
    }
}
