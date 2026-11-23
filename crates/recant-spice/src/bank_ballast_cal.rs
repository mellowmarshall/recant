//! The FinFET-switched ballast's measured draw on the target wave (issue
//! #729; the plan: [`crate::bank_ballast`], its deck:
//! [`crate::bank_ballast_deck`]): the start drive of a calibrated ballast
//! run ([`crate::bank_ballast::FinBallast::rails`] with
//! [`crate::bank_ballast::FinBallast::cal`]).
//!
//! **Why.** #724's start takes the switched swing `G_p` out of each rail's
//! R–C rest and leaves the drive as it was, so it assumes the switched
//! groups draw what an R–C of `G_p` at the stage time constant draws. They
//! do not: each on group has its switch's `R_on` in series (about twice
//! the stage's time constant), every off switch adds its drain and Miller
//! capacitance, and the switches are not linear. The rail then starts off
//! its target.
//!
//! **The deck** ([`deck`]): one rail, `bk0`, held on phase 0's target wave
//! by the ideal source `Vph0 bk0 0` (a PWL of
//! [`crate::bank::Design::target_at`] at the timing's knots), with the
//! ballast of [`crate::bank_ballast_deck::patch`] on it: the same `Vbal0`
//! meter, `Rbl`/`Cbl` groups, BSIM-CMG `Nbl` switches, Norton gate drivers,
//! gate meters and `.ic` start. Every data group is on and every ballast
//! group off for the whole run (a constant code `2^bits − 1`): the
//! switched capacitance is `G_p`, as in every cycle of a run.
//!
//! **The measurement** ([`measure`]): [`CYCLES`] cycles; the draw
//! `i(Vbal0)` (current from the rail into the groups, as
//! [`crate::bank_cosim::cosim_cycles`] adds it to the rail's load) over
//! cycle 1 and cycle 2, its harmonics `0 ..= ORDER` in phase 0's reference
//! and its delivered and recovered energy. Cycle 2 is the result; the
//! largest harmonic change from cycle 1 to cycle 2 over `|i₂[1]|`
//! ([`BallastCal::drift_12`]) shows how near steady state it is. The
//! effective capacitance is `c_eff = Im(i[1] / V₁) / ω`.
//!
//! **The store** ([`key`], #603/#606): the deck, the largest step, the
//! clocks' ramp and flat time, the corner and its finite temperature, the
//! bench's fingerprint, the model text with the BSIM-CMG binary's
//! fingerprint ([`crate::bank_card_key::model_text`]) and [`VERSION`]; a
//! stored value is read only if it is finite, whole and `c_eff > 0`.
//!
//! **The sign.** `Vbal0 bk0 bs0 0`'s current flows from the rail into the
//! groups, so the draw is `+i(Vbal0)` (as
//! [`crate::bank_cosim::cosim_cycles`] adds it to the rail's load); its
//! fundamental leads the target by about 90° and `c_eff > 0`.
//!
//! **Measured** (ngspice 45.2, 2026-11-23, the 10 MHz pick with #18's
//! traps, gcd plan at step 32, 8 bits; 2.2 s; the run:
//! tests/spice/bank_slow_block_ballast_cal.rs): `c_eff` 8.5152 pF against
//! the swing `G_p` 8.4562 pF, a parasitic +0.0590 pF (+0.70 %: the off
//! switches' drain and Miller capacitance). The fundamental's real part is
//! 3.144e-7 A against an ideal R–C's 1.452e-7 A (2.17×: `R_on` about
//! doubles each on group's time constant); 3rd–9th 2.0–2.1× too. DC
//! 1.284e-8 A; even draw 1.2–2.2 nA (k = 2, 4, 6, 8). Cycle 2: 2,241.54 fJ
//! in, 2,225.49 fJ back, 16.04 fJ net. `drift_12` 4.7e-8.

use crate::bank::{Cx, Design, Load, ORDER};
use crate::bank_ballast::FinBallast;
use crate::bank_ballast_deck as bbd;
use crate::bank_cosim::{Drive, Split, harmonics, span, theta};
use crate::bank_cosim_jobs::{Banked, Ctx, cosim_tmax};
use crate::clocks::{Timing, pwl};
use crate::lal2_chain_jobs::fingerprint;
use crate::s2lal_tran::{Run, col, steered_threads};
use crate::vdd_flavor::Cond;
use std::path::Path;

/// The store format's tag (in every key).
pub const VERSION: &str = "ballast-cal v1";

/// Cycles run: cycle 0 settles, cycles 1 and 2 are read.
pub const CYCLES: usize = 3;

/// The phase of the deck's rail.
pub const PH: usize = 0;

/// The run's estimated peak, bytes (one rail, 16 switches, two vectors
/// written).
pub const PEAK: u64 = 256 << 20;

/// The ballast's measured steady-state draw (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct BallastCal {
    /// Its effective capacitance at the fundamental, F.
    pub c_eff: f64,
    /// The current it draws from the rail, harmonics `0 ..= ORDER`, A
    /// (phase 0's reference; every rail's in its own).
    pub i: Vec<Cx>,
    /// Energy into the groups over cycle 2 while they took energy, J.
    pub delivered: f64,
    /// Energy back from them over cycle 2, J.
    pub recovered: f64,
    /// `max_k |i₂[k] − i₁[k]| / |i₂[1]|`.
    pub drift_12: f64,
    /// The run's wall time, s.
    pub wall: f64,
}

impl BallastCal {
    /// An error unless every value is finite, `i` has `ORDER + 1`
    /// harmonics and `c_eff > 0`.
    pub fn check(&self) -> Result<(), String> {
        let nums = [
            self.c_eff,
            self.delivered,
            self.recovered,
            self.drift_12,
            self.wall,
        ];
        let finite = nums.iter().all(|x| x.is_finite())
            && self.i.iter().all(|x| x.re.is_finite() && x.im.is_finite());
        if !finite || self.i.len() != ORDER + 1 || self.c_eff <= 0.0 {
            return Err(format!("not a ballast calibration: {self:?}"));
        }
        Ok(())
    }

    /// Its stored text.
    pub fn encode(&self) -> String {
        let mut out = format!(
            "cal {:e} {:e} {:e} {:e} {:e}\n",
            self.c_eff, self.delivered, self.recovered, self.drift_12, self.wall
        );
        for x in &self.i {
            out.push_str(&format!("i {:e} {:e}\n", x.re, x.im));
        }
        out
    }

    /// A stored calibration (none if anything is missing or fails
    /// [`BallastCal::check`]).
    pub fn parse(s: &str) -> Option<BallastCal> {
        let mut head = None;
        let mut i = Vec::new();
        for l in s.lines() {
            let mut w = l.split(' ');
            let tag = w.next()?;
            let x: Vec<f64> = w.map(|v| v.parse().ok()).collect::<Option<_>>()?;
            match (tag, x.len()) {
                ("cal", 5) => head = Some(x),
                ("i", 2) => i.push(Cx::new(x[0], x[1])),
                _ => return None,
            }
        }
        let h = head?;
        let cal = BallastCal {
            c_eff: h[0],
            i,
            delivered: h[1],
            recovered: h[2],
            drift_12: h[3],
            wall: h[4],
        };
        cal.check().ok().map(|_| cal)
    }
}

/// `fb` with every data group on and every ballast group off in every
/// cycle (the code `2^bits − 1`).
pub fn steady(fb: &FinBallast) -> FinBallast {
    FinBallast {
        codes: vec![fb.top()],
        cal: None,
        ..fb.clone()
    }
}

/// A rail of phase [`PH`] with no load of its own: what
/// [`bbd::patch`] reads of it (its phase, no even start).
fn bare() -> Banked {
    Banked {
        ph: PH,
        split: Split {
            c_block: 0.0,
            replicas: 0,
            rest: Load { c: 0.0, tau: 0.0 },
        },
        drive: Drive {
            j: Vec::new(),
            dc: 0.0,
        },
        control: None,
        even: None,
    }
}

/// The calibration deck of `fb` on `d`'s target at `t` (module notes).
pub fn deck(d: &Design, t: &Timing, fb: &FinBallast) -> String {
    let src = pwl(&t.knots(CYCLES), |x| d.target_at(theta(t, PH, x)));
    let body = format!("* ballast calibration, phase {PH}\nVph{PH} bk{PH} 0 {src}\n");
    bbd::patch(&body, (d, t), &[bare()], &steady(fb), (0, CYCLES))
}

/// The store key of a calibration (module notes); none at a non-finite
/// temperature, step, ramp or flat time.
pub fn key(
    deck: &str,
    (tmax, t): (f64, &Timing),
    cond: Cond,
    (bench, model): (u64, &str),
) -> Result<String, String> {
    for (what, x) in [
        ("temperature", cond.temp),
        ("tmax", tmax),
        ("ramp", t.ramp),
        ("flat", t.flat),
    ] {
        if !x.is_finite() {
            return Err(format!("no store key at {what} {x}"));
        }
    }
    let text = format!(
        "{deck}* tmax {tmax:e} cycles {CYCLES} ph {PH} order {ORDER}\n* ramp {:e} flat {:e} vdd {:e}\n* corner {} temp {:e}\n* bench {bench:016x}\n* model {:016x}\n* {VERSION}\n",
        t.ramp,
        t.flat,
        t.vdd,
        cond.corner,
        cond.temp,
        fingerprint(model)
    );
    Ok(format!("ballast-cal-{:016x}", fingerprint(&text)))
}

/// The calibration from a run's table `tab` (`time`, `v(bk0)`, `i(vbal0)`)
/// of `wall` s (module notes).
pub fn extract(
    tab: &crate::energy::Table,
    d: &Design,
    t: &Timing,
    wall: f64,
) -> Result<BallastCal, String> {
    let time = col(tab, "time")?;
    let v = col(tab, &format!("v(bk{PH})"))?;
    let i = col(tab, &format!("i(vbal{PH})"))?;
    let tc = t.cycle();
    let at = |c: usize| {
        harmonics(
            &span(time, &[i], c as f64 * tc, (c + 1) as f64 * tc),
            t,
            PH,
            ORDER,
        )
    };
    let (i1, i2) = (at(1), at(2));
    let f = crate::energy::integrate(time, v, i, 1.0, 2.0 * tc, 3.0 * tc);
    let base = i2[1].abs();
    let drift_12 = i1
        .iter()
        .zip(&i2)
        .map(|(a, b)| (*b - *a).abs() / base)
        .fold(0.0, f64::max);
    let cal = BallastCal {
        c_eff: (i2[1] / d.target(1)).im / d.w(1),
        i: i2,
        delivered: f.delivered,
        recovered: f.returned,
        drift_12,
        wall,
    };
    cal.check()?;
    Ok(cal)
}

/// The calibration of `fb` at the pick of `cx`, through the store `dir`
/// (module notes); also whether it was read from the store.
pub fn measure(cx: &Ctx, fb: &FinBallast, dir: &Path) -> Result<(BallastCal, bool), String> {
    let (d, t, b) = (&cx.design, &cx.timing, &cx.bench);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = deck(d, t, fb);
    let tmax = cosim_tmax(t.cycle(), cx.tmax(t), cx.cosim_steps);
    let bench = crate::bank_card_key::bench_fingerprint(&b.setup, b.tg.shift);
    let model = crate::bank_card_key::model_text(b.tools())?;
    let path = dir.join(format!(
        "{}.txt",
        key(&text, (tmax, t), cx.cond, (bench, &model))?
    ));
    if let Some(hit) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| BallastCal::parse(&s))
    {
        return Ok((hit, true));
    }
    let cols = vec![
        "time".to_string(),
        format!("v(bk{PH})"),
        format!("i(vbal{PH})"),
    ];
    let r = Run {
        title: "ballast calibration on the target wave",
        temp: b.setup.temp,
        vdd: t.vdd,
        tstop: CYCLES as f64 * t.cycle(),
        tmax,
        saved: Some(&[]),
    };
    let clock = std::time::Instant::now();
    let threads = cx.threads.max(1);
    let (tab, _) = crate::ngspice::sized(PEAK, || {
        steered_threads(b.tools(), &r, threads, &text, ("", ""), &cols)
    })?;
    let cal = extract(&tab, d, t, clock.elapsed().as_secs_f64())?;
    std::fs::write(&path, cal.encode()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((cal, false))
}
