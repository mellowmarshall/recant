//! The transmission-gate sweep over supply, flavor, corner and temperature
//! (issue #86), and the figures drawn from each curve.
//!
//! Each flavor and corner uses the converted ASAP7 cards of that corner with
//! that case's own `dvtshift` pair on the flavor's models, fitted to its
//! INVx1 Liberty leakage ([`Case::fit`]; issue #94; #86 carried the LVT TT
//! pair, [`calibration::LVT_TT_PAIR`], to every case). The TG is a cell's
//! own, sized and wired as extracted ([`pex_tg`]). The supply is the swept Vdd, not the corner's nominal one (0.70, 0.77 and
//! 0.63 V). Every corner card is run at every temperature of [`TEMPS`], the
//! industrial range −40 to 125 °C: near threshold a TG is weakest cold
//! (temperature inversion), so the corners' Liberty temperatures (TT 25 °C,
//! FF 0 °C, SS 100 °C) would miss the worst case. The ASAP7 Liberty files
//! are characterized only at those three temperatures; the cards state no
//! temperature limit (`tnom` 25 °C, `kt1` 0, temperature behaviour from
//! `ute`, `ua1`, `ucste`, `at`, `tbgasub`/`tbgbsub`), so −40, 0 (for TT and
//! SS), 25 (for FF and SS), 100 (for TT and FF) and 125 °C use the models
//! outside the temperatures their library was characterized at.

use std::path::Path;

use crate::asap7::{CalibratedTools, Case, Flavor};
use crate::calibration;
use crate::devices::{self, Pair, Tg};
use crate::pex_tg;
use crate::tgate::{self, Curve, Sweep};
use crate::threshold::{self, Threshold};

/// The swept supplies, volts.
pub const VDDS: [f64; 7] = [0.40, 0.45, 0.50, 0.55, 0.60, 0.65, 0.70];

/// The swept flavors.
pub const FLAVORS: [Flavor; 3] = [Flavor::Slvt, Flavor::Lvt, Flavor::Rvt];

/// The swept corners.
pub const CORNERS: [&str; 3] = ["TT", "FF", "SS"];

/// The swept temperatures, °C (industrial range, −40 to 125 °C).
pub const TEMPS: [f64; 5] = [-40.0, 0.0, 25.0, 100.0, 125.0];

/// The TG's conductance has collapsed at a supply where the worst-point
/// on-resistance (the largest over `V_in`, which lies near mid-swing at low
/// supplies) exceeds this many times its value at the highest supply.
pub const COLLAPSE_FACTOR: f64 = 10.0;

/// One flavor and corner, ready to simulate.
#[derive(Debug)]
pub struct Bench {
    /// The flavor.
    pub flavor: Flavor,
    /// The corner.
    pub corner: String,
    /// The INVx1 case of this flavor and corner (cards, Liberty, extract).
    pub case: Case,
    /// The `dvtshift` pair `(nmos, pmos)` on the cards, volts.
    pub shift: (f64, f64),
    /// The tools with [`Bench::shift`] applied.
    pub tools: CalibratedTools,
    /// The INVx1 devices as extracted (3 fins).
    pub cell: Pair,
    /// The TG devices with their contact resistance.
    pub tg: Tg,
}

impl Bench {
    /// Load `flavor` at `corner` from the tools directory `t`, with the
    /// case's own fitted shifts and the 1-fin cell TG with its contacts.
    pub fn load(t: &Path, flavor: Flavor, corner: &str) -> Result<Bench, String> {
        let case = Case::load(t, flavor, corner)?;
        let shift = case.fit()?;
        let tg = pex_tg::reference(t, flavor, 1)?.1.tg();
        Bench::new(case, shift, tg)
    }

    /// The #86 configuration: the LVT TT shifts
    /// ([`calibration::LVT_TT_PAIR`]) on every case and the bare 1-fin
    /// INVx1 devices, no contacts. The S2LAL benches keep it (their results
    /// on #15 were taken with it), and the τ summary compares with it.
    pub fn lvt_tt_bare(t: &Path, flavor: Flavor, corner: &str) -> Result<Bench, String> {
        let case = Case::load(t, flavor, corner)?;
        let cell =
            devices::from_extract(case.extract()).ok_or("no devices in the INVx1 extract")?;
        Bench::new(case, calibration::LVT_TT_PAIR, Tg::bare(&cell.with_nfin(1)))
    }

    /// The bench of `case` with the shifts `shift` and the TG `tg`.
    pub fn new(case: Case, shift: (f64, f64), tg: Tg) -> Result<Bench, String> {
        let tools = case.tools(shift)?;
        let cell =
            devices::from_extract(case.extract()).ok_or("no devices in the INVx1 extract")?;
        Ok(Bench {
            flavor: case.flavor(),
            corner: case.corner().to_string(),
            case,
            shift,
            tools,
            cell,
            tg,
        })
    }

    /// The issue's sweep at supply `vdd` and temperature `temp` (°C).
    pub fn sweep(&self, vdd: f64, temp: f64) -> Sweep {
        Sweep::new(vdd, temp)
    }

    /// This corner's Liberty temperature, °C.
    pub fn liberty_temp(&self) -> f64 {
        self.case.conditions.temp
    }

    /// Run the TG sweep `s`.
    pub fn run(&self, s: &Sweep) -> Result<Curve, String> {
        tgate::run(&self.tools.tools, &self.tg, s)
    }

    /// The INVx1 devices' thresholds at `temp` °C.
    pub fn threshold(&self, temp: f64) -> Result<Threshold, String> {
        threshold::run(&self.tools.tools, &self.cell, temp)
    }
}

/// The worst (largest) on-resistance of a curve and where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worst {
    /// Signal voltage, volts.
    pub v_in: f64,
    /// On-resistance, ohms.
    pub r: f64,
}

/// The figures of one curve.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// The worst point of each chain, `worst[k - 1]` for `k` TGs.
    pub worst: Vec<Worst>,
    /// One TG's on-resistance at `V_in = 0` and at `V_in = Vdd`, ohms.
    pub r_edges: (f64, f64),
    /// One TG's on-resistance at mid-swing, `V_in = Vdd / 2` (conductance
    /// interpolated linearly between the two nearest points), ohms.
    pub r_mid: f64,
    /// The NMOS share of one TG's conductance at `V_in = 0`.
    pub nmos_share_low: f64,
    /// The PMOS share of one TG's conductance at `V_in = Vdd`.
    pub pmos_share_high: f64,
    /// The NMOS and PMOS shares at one TG's worst point.
    pub shares_worst: (f64, f64),
    /// Largest `|G(dv / 2) / G(dv) − 1|` over the sweep (linearity).
    pub linearity: f64,
    /// For each chain, the largest `|R_k / (k R_1) − 1|` over the sweep.
    pub chain_dev: Vec<f64>,
    /// For each chain, `R_k,worst / (k R_1,worst) − 1`.
    pub chain_worst_dev: Vec<f64>,
}

/// The figures of `c` (which must have at least two points).
pub fn summary(c: &Curve) -> Summary {
    let worst = |g: &[f64]| {
        let i = (0..g.len())
            .min_by(|&i, &j| g[i].total_cmp(&g[j]))
            .unwrap_or(0);
        Worst {
            v_in: c.v_in[i],
            r: 1.0 / g[i],
        }
    };
    let worst_all: Vec<Worst> = c.chain.iter().map(|g| worst(g)).collect();
    let g1 = &c.chain[0];
    let n = g1.len();
    let iw = (0..n).min_by(|&i, &j| g1[i].total_cmp(&g1[j])).unwrap_or(0);
    let max_abs = |f: &dyn Fn(usize) -> f64| (0..n).map(|i| f(i).abs()).fold(0.0, f64::max);
    Summary {
        r_edges: (1.0 / g1[0], 1.0 / g1[n - 1]),
        r_mid: 1.0 / mid(&c.v_in, g1),
        nmos_share_low: c.nmos[0] / g1[0],
        pmos_share_high: c.pmos[n - 1] / g1[n - 1],
        shares_worst: (c.nmos[iw] / g1[iw], c.pmos[iw] / g1[iw]),
        linearity: max_abs(&|i| c.half[i] / g1[i] - 1.0),
        chain_dev: (1..=c.chain.len())
            .map(|k| max_abs(&|i| g1[i] / (k as f64 * c.chain[k - 1][i]) - 1.0))
            .collect(),
        chain_worst_dev: (1..=c.chain.len())
            .map(|k| worst_all[k - 1].r / (k as f64 * worst_all[0].r) - 1.0)
            .collect(),
        worst: worst_all,
    }
}

/// `g` at the middle of the range of `v` (ascending), interpolated linearly.
fn mid(v: &[f64], g: &[f64]) -> f64 {
    let (first, last) = (v[0], v[v.len() - 1]);
    let x = (first + last) / 2.0;
    let i = v.iter().position(|&vi| vi >= x).unwrap_or(0).max(1);
    g[i - 1] + (g[i] - g[i - 1]) * (x - v[i - 1]) / (v[i] - v[i - 1])
}

/// Where the worst-point conductance collapses (see [`COLLAPSE_FACTOR`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collapse {
    /// The highest swept supply at which the worst-point on-resistance
    /// exceeds the factor times its value at the highest supply, volts.
    pub grid: f64,
    /// The supply where it crosses the factor, interpolating `ln R`
    /// linearly between that supply and the next higher one, volts.
    pub crossing: f64,
}

/// The collapse supply of worst-point on-resistances `r` at supplies `vdd`
/// (ascending), for `factor` (see [`COLLAPSE_FACTOR`]): `None` if no supply
/// exceeds it (or there are fewer than two points).
pub fn collapse(vdd: &[f64], r: &[f64], factor: f64) -> Option<Collapse> {
    let last = vdd.len().min(r.len()).checked_sub(1)?;
    let limit = factor * r[last];
    let i = (0..last).rev().find(|&i| r[i] > limit)?;
    let (l0, l1, lt) = (r[i].ln(), r[i + 1].ln(), limit.ln());
    Some(Collapse {
        grid: vdd[i],
        crossing: vdd[i] + (vdd[i + 1] - vdd[i]) * (l0 - lt) / (l0 - l1),
    })
}

/// One supply of a case.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Supply, volts.
    pub vdd: f64,
    /// The sweep.
    pub curve: Curve,
    /// Its figures.
    pub summary: Summary,
}

/// One flavor, corner and temperature over the supplies.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseResult {
    /// The flavor.
    pub flavor: Flavor,
    /// The corner.
    pub corner: String,
    /// Temperature, °C.
    pub temp: f64,
    /// The INVx1 devices' thresholds.
    pub threshold: Threshold,
    /// One point per supply, ascending.
    pub points: Vec<Point>,
    /// Where one TG's worst-point conductance collapses.
    pub collapse: Option<Collapse>,
}

/// Run the bench `b` at `temp` °C over the supplies `vdds` (ascending).
pub fn run_case(b: &Bench, temp: f64, vdds: &[f64]) -> Result<CaseResult, String> {
    let at = |e: String| format!("{} {} {temp} °C: {e}", b.flavor.lib(), b.corner);
    let points = vdds
        .iter()
        .map(|&vdd| {
            let curve = b.run(&b.sweep(vdd, temp))?;
            let summary = summary(&curve);
            Ok(Point {
                vdd,
                curve,
                summary,
            })
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(at)?;
    let r: Vec<f64> = points.iter().map(|p| p.summary.worst[0].r).collect();
    Ok(CaseResult {
        flavor: b.flavor,
        corner: b.corner.clone(),
        temp,
        threshold: b.threshold(temp).map_err(at)?,
        collapse: collapse(vdds, &r, COLLAPSE_FACTOR),
        points,
    })
}

impl CaseResult {
    /// The worst-point one-TG on-resistance at each supply, ohms.
    pub fn worst_r(&self) -> Vec<f64> {
        self.points.iter().map(|p| p.summary.worst[0].r).collect()
    }
}

/// The largest value at each supply over the series `r` (one per case, on
/// one supply grid): the envelope over corners and temperatures.
pub fn envelope(r: &[Vec<f64>]) -> Vec<f64> {
    let n = r.iter().map(Vec::len).min().unwrap_or(0);
    (0..n)
        .map(|i| r.iter().map(|x| x[i]).fold(f64::NEG_INFINITY, f64::max))
        .collect()
}

/// The index of the lowest supply from which `ok` holds at it and at every
/// higher one, of `n` supplies (ascending); `n` if it fails at the highest.
pub fn lowest_from(n: usize, ok: impl Fn(usize) -> bool) -> usize {
    (0..n).rev().take_while(|&i| ok(i)).last().unwrap_or(n)
}

/// The index of the lowest supply from which every series of `r` stays
/// within `factor` times its own value at the highest supply (the
/// complement of [`collapse`]); the series length if none does.
pub fn lowest_by_ratio(r: &[Vec<f64>], factor: f64) -> usize {
    let n = r.iter().map(Vec::len).min().unwrap_or(0);
    lowest_from(n, |i| {
        r.iter()
            .all(|x| x[i..n].iter().all(|&v| v <= factor * x[n - 1]))
    })
}

/// The index of the lowest supply from which the series `r` stays at or
/// below `level`; `r.len()` if it exceeds it at the highest.
pub fn lowest_under(r: &[f64], level: f64) -> usize {
    lowest_from(r.len(), |i| r[i] <= level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowest_supplies_and_envelope() {
        let a = vec![1000.0, 100.0, 5.0, 1.0];
        let b = vec![30.0, 9.0, 4.0, 2.0];
        assert_eq!(envelope(&[a.clone(), b.clone()]), [1000.0, 100.0, 5.0, 2.0]);
        // a exceeds 10x its 1.0 at 0.5 V (index 1), b never exceeds 20
        assert_eq!(lowest_by_ratio(std::slice::from_ref(&a), 10.0), 2);
        assert_eq!(lowest_by_ratio(std::slice::from_ref(&b), 20.0), 0);
        assert_eq!(lowest_by_ratio(&[a.clone(), b.clone()], 10.0), 2);
        let vdd = [0.4, 0.5, 0.6, 0.7];
        assert_eq!(collapse(&vdd, &a, 10.0).map(|c| c.grid), Some(vdd[2 - 1]));
        // a dip below the level at a low supply does not count
        assert_eq!(lowest_under(&[5.0, 50.0, 8.0, 6.0], 10.0), 2);
        assert_eq!(lowest_under(&[5.0, 4.0], 10.0), 0);
        assert_eq!(lowest_under(&[5.0, 40.0], 10.0), 2);
        assert_eq!(lowest_from(0, |_| true), 0);
    }

    #[test]
    fn collapse_criterion() {
        let vdd = [0.4, 0.5, 0.6, 0.7];
        // 10x the 0.7 V value is 10; 0.5 V is the highest supply above it
        let c = collapse(&vdd, &[1000.0, 100.0, 5.0, 1.0], 10.0).unwrap();
        assert_eq!(c.grid, 0.5);
        // ln R falls from ln 100 to ln 5; ln 10 is ln 10 / ln 20 of the way
        let want = 0.5 + 0.1 * (100f64.ln() - 10f64.ln()) / (100f64.ln() - 5f64.ln());
        assert!((c.crossing - want).abs() < 1e-12);
        assert_eq!(collapse(&vdd, &[9.0, 5.0, 2.0, 1.0], 10.0), None);
        assert_eq!(collapse(&[0.7], &[1.0], 10.0), None);
        assert_eq!(collapse(&[], &[], 10.0), None);
        // a non-monotonic curve reports the highest supply that exceeds it
        let c = collapse(&vdd, &[20.0, 5.0, 11.0, 1.0], 10.0).unwrap();
        assert_eq!(c.grid, 0.6);
    }

    #[test]
    fn summary_figures() {
        let c = Curve {
            v_in: vec![0.0, 0.2, 0.4],
            chain: vec![vec![4.0, 1.0, 2.0], vec![2.0, 0.5, 0.9]],
            nmos: vec![3.0, 0.6, 0.5],
            pmos: vec![1.0, 0.4, 1.5],
            half: vec![4.0, 1.01, 2.0],
        };
        let s = summary(&c);
        assert_eq!(
            s.worst,
            [Worst { v_in: 0.2, r: 1.0 }, Worst { v_in: 0.2, r: 2.0 }]
        );
        assert_eq!(s.r_edges, (0.25, 0.5));
        assert!((s.r_mid - 1.0).abs() < 1e-12, "{}", s.r_mid);
        let odd = Curve {
            v_in: vec![0.0, 0.1, 0.2, 0.3],
            chain: vec![vec![4.0, 1.0, 3.0, 2.0]],
            nmos: vec![1.0; 4],
            pmos: vec![1.0; 4],
            half: vec![1.0; 4],
        };
        assert!((summary(&odd).r_mid - 0.5).abs() < 1e-12);
        assert_eq!((s.nmos_share_low, s.pmos_share_high), (0.75, 0.75));
        assert_eq!(s.shares_worst, (0.6, 0.4));
        assert!((s.linearity - 0.01).abs() < 1e-12);
        assert_eq!(s.chain_dev[0], 0.0);
        assert!((s.chain_dev[1] - (2.0 / 1.8 - 1.0)).abs() < 1e-12);
        assert_eq!(s.chain_worst_dev, [0.0, 0.0]);
    }
}
