//! Step 1 of issue #514 with the bench's OLD window (the run's last cycle
//! inside it, so the bank's figures carry the helper clamp's end effect,
//! `bank_steady`): at which step do its absolute figures converge, and which
//! of #510's kept figures move with the step? The steady-window study is
//! `tests/bank_steady.rs`.
//! The bench is the picks' own (`bank_step::pick_bench`: `vf::bench`'s
//! `SRAM` device on the block's kept card, checked), `bank_margin`'s 2LAL
//! buffer, at `SRAM 0.70 V` on the `10 MHz` ramp and `SRAM 0.60 V` on the
//! `1 MHz` ramp. Every deck runs at `tick / N` for `N` in
//! `bank_step::STEPS` (and finer while the rule asks), the trapezoid too.
//! The rule is in the run notes, written before the runs. Run with
//! `cargo test --release -p recant-spice --test bank_step -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_split::Split;
use recant_spice::bank_step::{self as bs, MOVE, STEPS, Step};
use recant_spice::clocks::{Shape, Timing};

const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const WORKERS: usize = 2;
/// The largest step run when the rule asks for more (`tick / 12800`).
const FINEST: u32 = 12800;
/// The metered devices and loads against the sources' net (issue #510).
const CONSERVED: f64 = 1e-6;

const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

/// #510's 4 single errors (§1).
const LOWERING: [Error; 4] = [
    Error::Phase(7, 20.0),
    Error::Amp(3, 5.0),
    Error::Phase(5, -5.0),
    Error::Amp(9, 50.0),
];

/// A wave: `None` the trapezoid.
type Wave = Option<Error>;

fn timing(vdd: f64, ramp: f64, e: Wave) -> Timing {
    Timing::new(vdd, ramp).with_shape(e.map_or(Shape::Trapezoid, Error::shape))
}

/// The splits of `jobs` (rail wave, gate-drive wave, step), [`WORKERS`] at
/// once; every run conserves energy.
fn runs(
    b: &recant_spice::s2lal_sweep::Bench,
    (vdd, ramp): (f64, f64),
    jobs: &[(Wave, Wave, Step)],
) -> Vec<Split> {
    let out: Vec<Split> = jobs
        .chunks(WORKERS)
        .flat_map(|ch| {
            std::thread::scope(|s| {
                let hs: Vec<_> = ch
                    .iter()
                    .map(|&(r, g, st)| {
                        let (r, g) = (timing(vdd, ramp, r), timing(vdd, ramp, g));
                        s.spawn(recant_meter::carry(move || {
                            bs::measure(b, Flavor::Sram, MARGIN.as_ref(), (&r, &g), st)
                        }))
                    })
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().unwrap().unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for (j, x) in jobs.iter().zip(&out) {
        assert!(
            x.conserved(CONSERVED),
            "{j:?}: devices {} + loads {} against the net {}",
            x.devices(),
            x.loads,
            x.net()
        );
    }
    out
}

/// `D`: the trapezoid's power-clock delivered energy per op at its own
/// stored step (`ramp / 40`), as #510.
fn d_of(b: &recant_spice::s2lal_sweep::Bench, vdd: f64, ramp: f64) -> (f64, f64) {
    let p = bm::measure_on(b, (Flavor::Sram, vdd), MARGIN.as_ref(), &[(ramp, None)]).unwrap();
    let o = &p[0].outcome;
    (o.power_clock().delivered / o.ops as f64, o.per_op())
}

/// The decks of one step: the 6 plain waves, then per wave of
/// `[LOWERING.., trapezoid]` the rail alone `(e, nominal)` and the gate
/// drives alone `(nominal, e)`.
fn decks(st: Step) -> Vec<(Wave, Wave, Step)> {
    let nom = Some(Error::None);
    let mut v: Vec<(Wave, Wave, Step)> = vec![(None, None, st), (nom, nom, st)];
    v.extend(LOWERING.map(|e| (Some(e), Some(e), st)));
    let others: Vec<Wave> = LOWERING.iter().map(|&e| Some(e)).chain([None]).collect();
    for e in others {
        v.extend([(e, nom, st), (nom, e, st)]);
    }
    v
}

/// The figures of one step's splits `s` (in [`decks`]' order), fractions of
/// `d`: names and values.
fn figures(s: &[Split], (d, trap): (f64, f64)) -> Vec<(String, f64)> {
    let net = |k: usize| s[k].net() / d;
    let mut v = vec![
        ("trapezoid net".to_string(), net(0)),
        ("nominal net".to_string(), net(1)),
        ("nominal over the trapezoid".to_string(), net(1) - net(0)),
        (STORED.to_string(), net(1) - trap / d),
    ];
    for (n, e) in LOWERING.iter().enumerate() {
        v.push((format!("{e:?} vs nominal"), net(2 + n) - net(1)));
    }
    for (n, e) in LOWERING
        .iter()
        .map(|e| format!("{e:?}"))
        .chain(["trapezoid".into()])
        .enumerate()
    {
        v.push((format!("{e} rail alone"), net(6 + 2 * n) - net(1)));
        v.push((format!("{e} gate drives alone"), net(7 + 2 * n) - net(1)));
    }
    v.push((
        "share of the gate drives".into(),
        (net(15) - net(1)) / (net(0) - net(1)),
    ));
    v.push(("nominal loads".into(), s[1].loads / d));
    v.push(("trapezoid loads".into(), s[0].loads / d));
    v.push(("nominal clamp sources' net".into(), s[1].sources[2] / d));
    v
}

/// Nominal over the trapezoid's stored run at its own step (`ramp / 40`),
/// as #510 measured it.
const STORED: &str = "nominal over the stored trapezoid (ramp/40)";

/// The figures of #510 and the converged old-window figures:
/// `bank_gate_drives::KEPT_510` and `OLD_CONVERGED` (guarded in Tier 1).
use recant_spice::bank_gate_drives::{KEPT_510, OLD_CONVERGED as CONVERGED};

/// One pick's figures per step, the steps run.
fn study(pick: usize) -> (Vec<u32>, Vec<Vec<(String, f64)>>) {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    let (label, vdd, ramp) = PICKS[pick];
    let dt = d_of(&b, vdd, ramp);
    let d = dt.0;
    let mut steps: Vec<u32> = STEPS.to_vec();
    let mut per = Vec::new();
    let mut k = 0;
    while k < steps.len() {
        let t0 = std::time::Instant::now();
        let s = runs(&b, (vdd, ramp), &decks(Step::trap(steps[k])));
        eprintln!(
            "  {label} tick/{}: {} runs, {:.1} s",
            steps[k],
            s.len(),
            t0.elapsed().as_secs_f64()
        );
        per.push(figures(&s, dt));
        k += 1;
        // the rule: a finer step while the last two absolute figures differ
        if k == steps.len() && k >= 2 && steps[k - 1] < FINEST {
            let moved = (0..3).any(|i| (per[k - 1][i].1 - per[k - 2][i].1).abs() > MOVE);
            if moved {
                steps.push(2 * steps[k - 1]);
            }
        }
    }
    eprintln!("### {label}: D {:.4} aJ per op; points of D", d * 1e18);
    let head: Vec<String> = steps.iter().map(|n| format!("tick/{n}")).collect();
    eprintln!(
        "  | figure | {} | converged at | moved from tick/400 |",
        head.join(" | ")
    );
    for (i, (name, _)) in per[0].iter().enumerate() {
        let fs: Vec<(u32, f64)> = steps.iter().zip(&per).map(|(n, f)| (*n, f[i].1)).collect();
        let at = bs::converged_at(&fs, MOVE).map_or("not".into(), |n| format!("tick/{n}"));
        let vals: Vec<String> = fs.iter().map(|x| format!("{:+.4}", 100.0 * x.1)).collect();
        eprintln!(
            "  | {name} | {} | {at} | {:+.4} |",
            vals.join(" | "),
            100.0 * (fs[fs.len() - 1].1 - fs[0].1)
        );
    }
    (steps, per)
}

/// The value of figure `name` at every step.
fn series(steps: &[u32], per: &[Vec<(String, f64)>], name: &str) -> Vec<(u32, f64)> {
    let i = per[0].iter().position(|x| x.0 == name).unwrap();
    steps.iter().zip(per).map(|(n, f)| (*n, f[i].1)).collect()
}

fn judge(pick: usize) {
    let (steps, per) = study(pick);
    let mut fails = Vec::new();
    // tick/400 reproduces #510's stored figures (its own runs, other keys)
    for (name, a, b) in KEPT_510 {
        let want = [a, b][pick] / 100.0;
        let got = series(&steps, &per, name)[0].1;
        if (got - want).abs() > 2e-6 {
            fails.push(format!("{name} at tick/400: {got} against #510's {want}"));
        }
    }
    // the rule ran to tick/6400 and stopped there at both picks
    if steps != [400, 800, 1600, 3200, 6400] {
        fails.push(format!("steps run {steps:?}"));
    }
    // the converged figures at the finest step, points of D (to 5e-5 pt),
    // and the step where each converges under the rule
    for (name, at, a, b) in CONVERGED {
        let fs = series(&steps, &per, name);
        let (got, want) = (fs[fs.len() - 1].1, [a, b][pick] / 100.0);
        let conv = bs::converged_at(&fs, MOVE);
        if (got - want).abs() > 6e-7 || conv != Some(at) {
            fails.push(format!(
                "{name}: {got} at the finest step, converged at {conv:?}"
            ));
        }
    }
    // the pinned series of the nominal bank's extra loss (both at tick/N)
    let fs = series(&steps, &per, "nominal over the trapezoid");
    for ((n, got), want) in fs
        .iter()
        .zip(recant_spice::bank_gate_drives::OLD_STEP_SERIES[pick])
    {
        if (100.0 * got - want).abs() > 5.1e-5 {
            fails.push(format!(
                "nominal over the trapezoid at tick/{n}: {got}, pinned {want}"
            ));
        }
    }
    // every absolute figure converges under the rule
    for name in ["trapezoid net", "nominal net", "nominal over the trapezoid"] {
        if bs::converged_at(&series(&steps, &per, name), MOVE).is_none() {
            fails.push(format!(
                "{name}: not converged at tick/{}",
                steps[steps.len() - 1]
            ));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_step_convergence_of_the_old_window_ten_mhz() {
    judge(0);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_step_convergence_of_the_old_window_one_mhz() {
    judge(1);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_method_check_trap_against_gear() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    let nom = Some(Error::None);
    for (label, vdd, ramp) in PICKS {
        let d = d_of(&b, vdd, ramp).0;
        let mut jobs = Vec::new();
        for n in [400, 1600] {
            for st in [Step::trap(n), Step::gear(n)] {
                jobs.extend([(None, None, st), (nom, nom, st)]);
            }
        }
        let s = runs(&b, (vdd, ramp), &jobs);
        eprintln!("### {label}: trapezoidal rule against Gear's, points of D");
        eprintln!(
            "  | step | method | trapezoid net | nominal net | nominal over the trapezoid | nominal loads |"
        );
        for (k, pair) in s.chunks(2).enumerate() {
            let st = jobs[2 * k].2;
            eprintln!(
                "  | tick/{} | {:?} | {:.4} | {:.4} | {:+.4} | {:+.5} |",
                st.per_tick,
                st.method,
                100.0 * pair[0].net() / d,
                100.0 * pair[1].net() / d,
                100.0 * (pair[1].net() - pair[0].net()) / d,
                100.0 * pair[1].loads / d
            );
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_searched_targets_at_the_converged_step() {
    use recant_spice::bank_target as bt;
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    let nom = Some(Error::None);
    let targets = [bt::SEARCHED_070, bt::SEARCHED_060];
    for ((label, vdd, ramp), p) in PICKS.into_iter().zip(targets) {
        let tg = Some(Error::Target(bt::bank_of(&p)));
        let (d, trap) = d_of(&b, vdd, ramp);
        let mut jobs = Vec::new();
        for n in [400, 3200] {
            jobs.extend([(nom, nom, Step::trap(n)), (tg, tg, Step::trap(n))]);
        }
        let s = runs(&b, (vdd, ramp), &jobs);
        eprintln!("### {label}: #510's cell-bench target, points of D over the stored trapezoid");
        for (k, n) in [400, 3200].iter().enumerate() {
            let (sn, st) = (&s[2 * k], &s[2 * k + 1]);
            eprintln!(
                "  | tick/{n} | nominal {:.4} | target {:.4} | target − nominal {:+.4} |",
                100.0 * (sn.net() - trap) / d,
                100.0 * (st.net() - trap) / d,
                100.0 * (st.net() - sn.net()) / d
            );
        }
    }
}
