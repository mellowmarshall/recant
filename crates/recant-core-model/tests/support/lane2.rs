//! #404's dual figures restated with the second lane priced the first
//! lane's way (#413): each run's core energy summed by pricing (#404 as
//! merged, #413's figure, the restated core of #410) and configuration (as
//! run, idle stopped, full barrel), and the figures `dual.rs` and
//! `lifted.rs` print and pin from it: dual over single, the break-even
//! pairing rate ρ*, the second EX gated to bundles, M and the verdicts.

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices};
use recant_core_model::events::{Bits, Events};
use recant_core_model::report::{Row, dual_verdict, pays_at};

use super::configs::{CONFIGS, f};

type Pair = (f64, f64);

/// The pricings: #404's core figure as merged (the second lane's 1,583
/// held bits), #413's (the second lane's front end in place of the
/// proxy), and the restated core (#410, both lanes' front ends).
pub const PRICINGS: [&str; 3] = ["#404 as merged", "#413", "restated (#410)"];

/// By pricing: dual over single as run, idle stopped and with a full
/// barrel; ρ* the same; and as run with the second EX gated to bundles,
/// dual over single and ρ*.
pub type Dual = [Pair; 8];

/// A run's core energy (J) by pricing and configuration, the cycles each
/// configuration spreads it over, and as run with the second EX pulsed
/// only for a bundle, summed over the run's groups.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sums {
    pub e: [[Pair; 3]; 3],
    pub cycles: [f64; 3],
    pub gated: [Pair; 3],
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

fn scale(x: Pair, k: f64) -> Pair {
    (x.0 * k, x.1 * k)
}

fn ratio(a: Pair, b: Pair) -> Pair {
    (a.0 / b.0, a.1 / b.1)
}

impl Sums {
    /// Add one group's run `ev` on `bits` at `p` and `eta`: as run and
    /// idle stopped its clocked ledger, a full barrel its instructions at
    /// the barrel's energy per instruction over its instructions per slot.
    pub fn add(&mut self, ev: &Events, bits: &Bits, p: &Prices, eta: f64) {
        let l = |h| Ledger::of(ev, bits, p, eta, Gating::Clocked, h);
        let (all, st) = (l(Hold::All), l(Hold::Stopped));
        let (k, n) = (ev.per_slot(), ev.retired as f64);
        let reads = (ev.id_reads + ev.wb_uncomputes) as f64 / n;
        let barrel = [
            Ledger::full_barrel_per_slot(bits, p, eta, k),
            Ledger::full_barrel_lane2(bits, p, eta, k),
            Ledger::full_barrel_restated(bits, p, eta, k, reads),
        ];
        let runs = [
            [all.core(), st.core()],
            [all.core_lane2(), st.core_lane2()],
            [all.core_restated(), st.core_restated()],
        ];
        let idle = match bits.lane2 {
            0 => 0.0,
            _ => (ev.cycles - ev.bundles) as f64,
        };
        let gate = scale(p.pass_at(eta), -idle);
        for (i, (run, fb)) in runs.iter().zip(barrel).enumerate() {
            self.e[i][0] = add(self.e[i][0], run[0]);
            self.e[i][1] = add(self.e[i][1], run[1]);
            self.e[i][2] = add(self.e[i][2], scale(fb, n));
            self.gated[i] = add(self.gated[i], add(run[0], gate));
        }
        let c = ev.cycles as f64;
        let cycles = [c, c, n / k];
        for (s, c) in self.cycles.iter_mut().zip(cycles) {
            *s += c;
        }
    }

    /// The core energy per cycle of pricing `i`, configuration `k`.
    fn per_cycle(&self, i: usize, k: usize) -> Pair {
        scale(self.e[i][k], 1.0 / self.cycles[k])
    }

    /// Dual (`self`) against single (`one`), priced by pricing `i`.
    pub fn against(&self, one: &Sums, i: usize) -> Dual {
        let r = |k: usize| ratio(self.e[i][k], one.e[i][k]);
        let rho = |k: usize| pays_at(one.per_cycle(i, k), self.per_cycle(i, k));
        let gated = scale(self.gated[i], 1.0 / self.cycles[0]);
        [
            r(0),
            r(1),
            r(2),
            rho(0),
            rho(1),
            rho(2),
            ratio(self.gated[i], one.e[i][0]),
            pays_at(one.per_cycle(i, 0), gated),
        ]
    }

    /// M per run against `b` of pricing `i`, configuration `k`.
    pub fn m(&self, b: &Baseline, i: usize, k: usize) -> Pair {
        let e = self.e[i][k];
        (b.energy / e.1, b.energy / e.0)
    }

    /// The same figures as a report row: core energy per run (one run) and
    /// per cycle.
    pub fn agrees(&self, i: usize, k: usize, row: &Row) -> bool {
        let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-12;
        let (e, c) = (self.e[i][k], self.per_cycle(i, k));
        close(e.0, row.run.0) && close(e.1, row.run.1) && close(c.0, row.per_cycle.0)
    }
}

/// One point (pick, η) of a run: single and dual sums.
pub struct Point<'a> {
    pub p: &'a Prices,
    pub eta: f64,
    pub one: Sums,
    pub two: Sums,
}

/// `x → y`, each a range to 3 places.
fn to(x: Pair, y: Pair) -> String {
    format!("{} → {}", f(x, 1.0, 3), f(y, 1.0, 3))
}

/// The range over `xs`: the least low end to the greatest high end.
pub fn span(xs: impl IntoIterator<Item = Pair>) -> Pair {
    xs.into_iter()
        .map(|x| (x.0.min(x.1), x.0.max(x.1)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| {
            (a.0.min(x.0), a.1.max(x.1))
        })
}

/// Against Baseline A, by pricing (#404 as merged, #413): the dual-issue
/// core energy per run as run (nJ), then M as run, idle stopped and with a
/// full barrel; and single issue's M (the same in both).
#[derive(Clone, Copy, Debug)]
pub struct Against {
    pub dual: [[Pair; 4]; 2],
    pub single: [Pair; 3],
}

/// One point's figures: #404's [`Dual`] as merged, #413's, the restated
/// ρ* by configuration, and against Baseline A if the run has a row.
#[derive(Clone, Copy, Debug)]
pub struct Got {
    pub cur: Dual,
    pub new: Dual,
    pub restated: [Pair; 3],
    pub b: Option<Against>,
}

impl Got {
    /// The figures of `x`, against `b` if given.
    pub fn of(x: &Point, b: Option<&Baseline>) -> Got {
        let re = x.two.against(&x.one, 2);
        let b = b.map(|b| {
            let dual = |i: usize| {
                [
                    scale(x.two.e[i][0], 1e9),
                    x.two.m(b, i, 0),
                    x.two.m(b, i, 1),
                    x.two.m(b, i, 2),
                ]
            };
            Against {
                dual: [dual(0), dual(1)],
                single: std::array::from_fn(|k| x.one.m(b, 0, k)),
            }
        });
        Got {
            cur: x.two.against(&x.one, 0),
            new: x.two.against(&x.one, 1),
            restated: [re[3], re[4], re[5]],
            b,
        }
    }

    /// The pricing's [`Dual`]: 0 as merged, 1 #413's.
    fn dual(&self, j: usize) -> &Dual {
        if j == 0 { &self.cur } else { &self.new }
    }

    /// The pinned figures, flat: #404's [`Dual`], #413's, the restated ρ*,
    /// and against Baseline A each pricing's energy and M.
    pub fn flat(&self) -> Vec<Pair> {
        let mut v = [self.cur.as_slice(), &self.new, &self.restated].concat();
        if let Some(a) = self.b {
            v.extend(a.dual.concat());
        }
        v
    }
}

/// A run's figures at every point, printed as tables, #404 as merged → #413
/// in each cell, the restated ρ* beside; against `b`, if given, the dual
/// core energy per run and M too.
pub fn print(name: &str, points: &[Point], b: Option<&Baseline>) -> Vec<Got> {
    let with = b.is_some();
    println!(
        "\n#### {name}: #404's dual figures, as merged → the second lane priced the first lane's way (#413)\n\n\
         Core only, UNCALIBRATED, every second-lane figure [I]; each cell #404 as merged → #413. `dual / single`: \
         the core energy dual over single. `pays at ρ*`: the pairing rate at which a lone thread pays for the \
         second lane, 2·(1 − e₁/e₂). `ρ* restated`: the same in the restated core (#410), both lanes' front ends \
         priced [I].\n\n\
         | pick | η | configuration | {}dual / single [I] | pays at ρ* [I] | ρ* restated (#410) [I] |\n\
         |---|---|---|{}---|---|---|",
        if with {
            "dual [I] nJ | single M | dual [I] M | "
        } else {
            ""
        },
        if with { "---|---|---|" } else { "" },
    );
    let mut out = Vec::new();
    let mut gated = String::new();
    for x in points {
        let g = Got::of(x, b);
        for (k, cfg) in CONFIGS.iter().enumerate() {
            let money = match g.b {
                Some(a) => format!(
                    "{} | {} | {} | ",
                    match k {
                        0 => format!("{} → {}", f(a.dual[0][0], 1.0, 2), f(a.dual[1][0], 1.0, 2)),
                        _ => String::from("—"),
                    },
                    f(a.single[k], 1.0, 3),
                    to(a.dual[0][1 + k], a.dual[1][1 + k]),
                ),
                None => String::new(),
            };
            println!(
                "| {} | {} | {cfg} | {money}{} | {} | {} |",
                x.p.name,
                x.eta,
                to(g.cur[k], g.new[k]),
                to(g.cur[3 + k], g.new[3 + k]),
                f(g.restated[k], 1.0, 3),
            );
        }
        gated += &format!(
            "| {} | {} | {} | {} |\n",
            x.p.name,
            x.eta,
            to(g.cur[6], g.new[6]),
            to(g.cur[7], g.new[7])
        );
        out.push(g);
    }
    println!(
        "\nSensitivity [I], as run: the second EX pulsed only for a bundle (the second lane's front end still \
         clocked every cycle), #404 as merged → #413.\n\n\
         | pick | η | dual / single, second EX gated [I] | pays at ρ*, gated [I] |\n|---|---|---|---|\n{gated}"
    );
    out
}

/// The verdicts of a run's points, by pricing (#404 as merged, #413): as
/// run, at every configuration, and as run with the second EX gated.
pub fn verdicts(got: &[Got]) -> [[&'static str; 3]; 2] {
    std::array::from_fn(|j| {
        let as_run: Vec<Pair> = got.iter().map(|x| x.dual(j)[0]).collect();
        let all: Vec<Pair> = got.iter().flat_map(|x| x.dual(j)[..3].to_vec()).collect();
        let gated: Vec<Pair> = got.iter().map(|x| x.dual(j)[6]).collect();
        [
            dual_verdict(&as_run),
            dual_verdict(&all),
            dual_verdict(&gated),
        ]
    })
}

/// A summary's lists, each of point labels (`pick η eta configuration`),
/// printed with their figures and pinned: by [`PRICINGS`] (the restated
/// core's too), where ρ* is above 1 at the high end; against Baseline A,
/// by pricing (#404 as merged, #413), where single issue's M wins at the
/// low end and dual issue's does not (`lost`), and of those, where dual
/// issue's is below 1 at both ends (`below`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    pub never: [Vec<String>; 3],
    pub lost: [Vec<String>; 2],
    pub below: [Vec<String>; 2],
}

/// [`Lists`] as pinned.
pub type Pinned = (
    [&'static [&'static str]; 3],
    [&'static [&'static str]; 2],
    [&'static [&'static str]; 2],
);

impl Lists {
    /// The lists are `want`.
    pub fn is(&self, want: &Pinned) -> bool {
        let eq =
            |a: &[String], b: &[&str]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y);
        let (n, l, b) = want;
        (0..3).all(|j| eq(&self.never[j], n[j]))
            && (0..2).all(|j| eq(&self.lost[j], l[j]) && eq(&self.below[j], b[j]))
    }
}

/// Print `name`'s verdicts, its ranges over every point by configuration
/// (dual over single, ρ*, the restated ρ*, and the gated ones), #404 as
/// merged → #413, and its [`Lists`]. Returns the verdicts and the lists.
pub fn summary(name: &str, points: &[Point], got: &[Got]) -> ([[&'static str; 3]; 2], Lists) {
    let v = verdicts(got);
    println!(
        "verdict: {name}: as run {} → {}; at every configuration {} → {}; second EX gated {} → {}",
        v[0][0], v[1][0], v[0][1], v[1][1], v[0][2], v[1][2]
    );
    let r = |j: usize, i: usize| span(got.iter().map(|x| x.dual(j)[i]));
    for (k, cfg) in CONFIGS.iter().enumerate() {
        println!(
            "ranges: {name}: {cfg}: dual / single {}; ρ* {}; ρ* restated (#410) {}",
            to(r(0, k), r(1, k)),
            to(r(0, 3 + k), r(1, 3 + k)),
            f(span(got.iter().map(|x| x.restated[k])), 1.0, 3),
        );
    }
    println!(
        "ranges: {name}: second EX gated: dual / single {}; ρ* {}",
        to(r(0, 6), r(1, 6)),
        to(r(0, 7), r(1, 7)),
    );
    let mut lists = Lists::default();
    if points.is_empty() {
        return (v, lists);
    }
    // each (point, configuration) with its label and figures
    let cells = || {
        points.iter().zip(got).flat_map(|(x, g)| {
            CONFIGS
                .iter()
                .enumerate()
                .map(move |(k, cfg)| (format!("{} η {} {cfg}", x.p.name, x.eta), g, k))
        })
    };
    for (j, pricing) in PRICINGS.iter().enumerate() {
        let mut shown = Vec::new();
        for (at, g, k) in cells() {
            let rho = if j < 2 {
                g.dual(j)[3 + k]
            } else {
                g.restated[k]
            };
            if rho.0.max(rho.1) > 1.0 {
                shown.push(format!("{at}: {}", f(rho, 1.0, 3)));
                lists.never[j].push(at);
            }
        }
        println!("ρ* above 1 at the high end: {name}: {pricing}: {shown:?}");
    }
    if got.iter().all(|g| g.b.is_none()) {
        return (v, lists);
    }
    for (j, pricing) in PRICINGS.iter().enumerate().take(2) {
        let (mut lost, mut below) = (Vec::new(), Vec::new());
        for (at, g, k) in cells() {
            let a = g.b.expect("against Baseline A");
            let (s, d) = (a.single[k], a.dual[j][1 + k]);
            let shown = format!("{at}: {} → {}", f(s, 1.0, 3), f(d, 1.0, 3));
            if s.0 > 1.0 && d.0 <= 1.0 {
                lost.push(shown.clone());
                lists.lost[j].push(at.clone());
            }
            if s.0 > 1.0 && d.1 < 1.0 {
                below.push(shown);
                lists.below[j].push(at);
            }
        }
        println!("M single wins, dual does not: {name}: {pricing}: {lost:?}");
        println!("M single wins, dual below 1 at both ends: {name}: {pricing}: {below:?}");
    }
    (v, lists)
}
