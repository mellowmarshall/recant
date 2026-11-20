//! #274's datapath pick rule on steady cycles (issue #517, item 2;
//! `src/steady_picks.rs`): the plain `N = 9` bank at `10 MHz` and `1 MHz`,
//! the candidates of `steady_picks::candidates`, every datapath cell at the
//! 15 corner × temperature pairs, at the point and one swept step lower, on
//! the steady window ([`cell_steady::measure`]); the old window is #274's
//! merged table (PR #281). Run with
//! `cargo test --release -p recant-spice --test steady_picks -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_step::Step;
use recant_spice::cell_steady::{self, Steady};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::steady_picks::{self as sp, RAMPS};
use recant_spice::vdd_flavor::{self as vf, Cond};
use recant_spice::vdd_flavor_pick::DATAPATH_CELLS;
use recant_spice::vdd_flavor_results::{Results, Run};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The store of this test.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-picks");
/// ngspice runs at once.
const WORKERS: usize = 2;

/// The `SRAM` bench at every corner and temperature (`vf::bench`).
fn benches() -> Vec<(Cond, Bench)> {
    std::fs::create_dir_all(STORE).unwrap();
    let mut cache = Cache::open(Some(Path::new(STORE).join("bench.tsv"))).unwrap();
    let t = asap7::tools_dir();
    Cond::all()
        .into_iter()
        .map(|c| (c, vf::bench(&t, &mut cache, Flavor::Sram, c).unwrap()))
        .collect()
}

/// Steady runs of `jobs` (bench, cell, metered, wave, step), [`WORKERS`]
/// at once, in job order.
fn steady(jobs: &[(&Bench, Cell, bool, Timing, Step)]) -> Vec<Result<Steady, String>> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    let dir = Path::new(STORE);
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(b, cell, meter, t, step)) = jobs.get(i) else {
                        break;
                    };
                    let r = cell_steady::measure(b, (cell, meter), dir, (&t, &t), step);
                    out.lock().unwrap()[i] = Some(r);
                }
            }));
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(Option::unwrap)
        .collect()
}

/// The steady runs as #274's `Run`s (the window's tracking, the outcome
/// over the steady window).
fn as_runs(jobs: &[(Cond, Cell, Timing)], rs: Vec<Result<Steady, String>>) -> Results {
    let runs = jobs
        .iter()
        .zip(rs)
        .map(|(&(cond, cell, timing), r)| {
            let (outcome, window, error) = match r {
                Ok(s) => (Some(s.outcome), Some(s.window), None),
                Err(e) => (None, None, Some(e)),
            };
            Run {
                cell,
                flavor: Flavor::Sram,
                cond,
                timing,
                outcome,
                window,
                rule: None,
                error,
            }
        })
        .collect();
    Results {
        runs,
        ..Results::default()
    }
}

fn bank() -> Shape {
    Shape::Harmonic(sp::bank())
}

/// Every logic run of the rule: (condition, cell, clocks, bench).
fn grid(bs: &[(Cond, Bench)]) -> Vec<(Cond, Cell, Timing, &Bench)> {
    let mut grid = Vec::new();
    for ramp in RAMPS {
        for vdd in sp::supplies(ramp) {
            let t = Timing::new(vdd, ramp).with_shape(bank());
            for cell in DATAPATH_CELLS {
                for (c, b) in bs {
                    grid.push((*c, cell, t, b));
                }
            }
        }
    }
    grid
}

/// The steady logic runs at `step` as #274's results.
fn steady_logic(bs: &[(Cond, Bench)], step: Step) -> Results {
    let g = grid(bs);
    let sj: Vec<_> = g
        .iter()
        .map(|&(_, cell, t, b)| (b, cell, false, t, step))
        .collect();
    let keys: Vec<_> = g.iter().map(|&(c, cell, t, _)| (c, cell, t)).collect();
    as_runs(&keys, steady(&sj))
}

fn report(label: &str, r: &Results) {
    eprintln!("### {label}");
    for ramp in RAMPS {
        for &p in sp::candidates(ramp) {
            let v = sp::verdict(r, &bank(), p, ramp);
            let row: Vec<String> = DATAPATH_CELLS
                .iter()
                .map(|&c| {
                    let e = recant_spice::vdd_flavor_pick::typical_energy(
                        r,
                        &bank(),
                        c,
                        Flavor::Sram,
                        p,
                        ramp,
                    );
                    format!(
                        "{} {}",
                        c.name(),
                        e.map_or("—".into(), |e| format!("{:.3}", e * 1e18))
                    )
                })
                .collect();
            eprintln!(
                "  {} SRAM {p:.2} V TT 25 °C energy with the bank (aJ): {}",
                sp::mhz(ramp),
                row.join(", ")
            );
            eprintln!(
                "  {} SRAM {p:.2} V: {} (point worst {:.3}, droop worst {:.3}; binding {})",
                sp::mhz(ramp),
                v.verdict,
                v.point,
                v.droop,
                v.binding
            );
        }
        eprintln!(
            "  {} the rule's pick: {:?}; #274's search: {:?}",
            sp::mhz(ramp),
            sp::pick(r, &bank(), ramp),
            sp::search(r, &bank(), ramp)
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_pick_rule_on_the_steady_window() {
    let bs = benches();
    let t0 = std::time::Instant::now();
    let r = steady_logic(&bs, Step::trap(400));
    eprintln!("{} runs, {:.0} s", r.runs.len(), t0.elapsed().as_secs_f64());
    report("steady window, tick/400", &r);
    // the pinned figures (src/steady_picks.rs) and the picks
    for (ramp, vdd, point, droop) in sp::STEADY {
        let v = sp::verdict(&r, &bank(), vdd, ramp);
        assert!(
            (v.point - point).abs() < 5e-4 && (v.droop - droop).abs() < 5e-4,
            "{vdd} {ramp}: {v:?}"
        );
    }
    let at = |ramp: f64| sp::pick(&r, &bank(), ramp).map(|p| p.vdd);
    assert_eq!((at(RAMPS[0]), at(RAMPS[1])), (Some(0.60), Some(0.65)));
    assert_eq!(
        (
            sp::firm_search(&r, &bank(), RAMPS[0]),
            sp::firm_search(&r, &bank(), RAMPS[1])
        ),
        (Some(0.60), Some(0.70))
    );
}

/// The bench at TT 25 °C.
fn typical(bs: &[(Cond, Bench)]) -> &Bench {
    &bs.iter().find(|(c, _)| *c == Cond::TYPICAL).unwrap().1
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_picks_energies_and_binding_runs_on_steady_cycles() {
    let bs = benches();
    let b = typical(&bs);
    let mut jobs = Vec::new();
    for ramp in RAMPS {
        for &vdd in sp::candidates(ramp) {
            for shape in [bank(), Shape::Trapezoid] {
                // the rule ranks by the buffer: it alone at the fine steps
                // (run notes, the choice of 21:46)
                let t = Timing::new(vdd, ramp).with_shape(shape);
                jobs.push((b, Cell::Buffer, true, t, Step::trap(3200)));
                jobs.push((b, Cell::Buffer, true, t, Step::trap(1600)));
            }
        }
    }
    let t0 = std::time::Instant::now();
    let rs = steady(&jobs);
    eprintln!(
        "{} metered runs, {:.0} s",
        jobs.len(),
        t0.elapsed().as_secs_f64()
    );
    let e = |vdd: f64, ramp: f64, shape: Shape, n: u32| -> f64 {
        let t = Timing::new(vdd, ramp).with_shape(shape);
        let i = jobs
            .iter()
            .position(|j| j.3 == t && j.4 == Step::trap(n))
            .unwrap();
        let s = rs[i].as_ref().unwrap();
        assert!(s.conserved(1e-6), "{vdd} {ramp}: not conserved");
        s.per_op()
    };
    for ramp in RAMPS {
        eprintln!(
            "### {} buffer energy per op at TT 25 °C, steady window (aJ)",
            sp::mhz(ramp)
        );
        for &vdd in sp::candidates(ramp) {
            let at = |n: u32| {
                let (h, t) = (e(vdd, ramp, bank(), n), e(vdd, ramp, Shape::Trapezoid, n));
                format!(
                    "bank {:.4} trapezoid {:.4} (bank − trapezoid {:+.4})",
                    h * 1e18,
                    t * 1e18,
                    (h - t) * 1e18
                )
            };
            eprintln!(
                "  SRAM {vdd:.2} V: tick/3200 {}; tick/1600 {}",
                at(3200),
                at(1600)
            );
            let row = sp::STEADY
                .iter()
                .position(|x| x.0 == ramp && x.1 == vdd)
                .unwrap();
            let want = sp::BUFFER_AJ[row];
            let got = [
                e(vdd, ramp, bank(), 3200),
                e(vdd, ramp, Shape::Trapezoid, 3200),
                e(vdd, ramp, bank(), 1600),
            ];
            assert!(
                got.iter()
                    .zip(want)
                    .all(|(g, w)| (g * 1e18 - w).abs() < 6e-5),
                "{got:?}"
            );
        }
    }
    // R1 (i): each candidate's binding run (point and droop) at tick/3200
    let logic = steady_logic(&bs, Step::trap(400));
    let mut bind: Vec<(Cond, Cell, Timing, f64, f64)> = Vec::new();
    for ramp in RAMPS {
        for &vdd in sp::candidates(ramp) {
            for (v, lim) in [(vdd, 0.5), (vdd - 0.05, 1.0)] {
                let v = (v * 100.0f64).round() / 100.0;
                let t = Timing::new(v, ramp).with_shape(bank());
                let w = logic
                    .runs
                    .iter()
                    .filter(|r| r.timing == t)
                    .max_by(|a, b| {
                        let u = |r: &Run| recant_spice::vdd_flavor_pick::used(Some(r));
                        u(a).total_cmp(&u(b))
                    })
                    .unwrap();
                bind.push((
                    w.cond,
                    w.cell,
                    t,
                    lim,
                    recant_spice::vdd_flavor_pick::used(Some(w)),
                ));
            }
        }
    }
    // only runs within 20 % of their limit (run notes, the choice of 21:58)
    bind.retain(|b| (b.4 / b.3 - 1.0).abs() <= 0.2);
    // the 2 closest to their limit (run notes, 22:02 and 00:22)
    bind.sort_by(|a, b| (a.4 / a.3 - 1.0).abs().total_cmp(&(b.4 / b.3 - 1.0).abs()));
    bind.truncate(2);
    let bj: Vec<_> = bind
        .iter()
        .map(|&(c, cell, t, _, _)| {
            let b = &bs.iter().find(|x| x.0 == c).unwrap().1;
            (b, cell, false, t, Step::trap(3200))
        })
        .collect();
    let fine = steady(&bj);
    eprintln!("### binding runs, used at tick/400 → tick/3200 (limit)");
    for ((c, cell, t, lim, u), f) in bind.iter().zip(fine) {
        let f = f.map(|s| s.used());
        eprintln!(
            "  {} SRAM {:.2} V {} {}: {u:.3} → {:?} (limit {lim})",
            sp::mhz(t.ramp),
            t.vdd,
            cell.name(),
            c.label(),
            f
        );
    }
}

/// The old window (`after 0`) against the steady one on this host's card,
/// TT 25 °C, buffer, `tick/400`, at #274's two table points (`1 MHz` `SRAM
/// 0.55 V`, `10 MHz` `SRAM 0.65 V`): the bank and the trapezoid on the old
/// window, the bank on the steady window (the trapezoid is periodic).
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_old_window_against_the_steady_one_on_this_card() {
    let bs = benches();
    let b = typical(&bs);
    let dir = Path::new(STORE);
    let step = Step::trap(400);
    for (i, (ramp, vdd)) in [(100e-9, 0.55), (10e-9, 0.65)].into_iter().enumerate() {
        let (h, tr) = (
            Timing::new(vdd, ramp).with_shape(bank()),
            Timing::new(vdd, ramp),
        );
        let at = |t: &Timing, after: usize| {
            cell_steady::measure_after(b, (Cell::Buffer, false), dir, (t, t), (step, after))
                .unwrap()
                .per_op()
                * 1e18
        };
        let got = [at(&h, 0), at(&tr, 0), at(&h, cell_steady::AFTER)];
        eprintln!(
            "  {} SRAM {vdd:.2} V buffer, TT 25 °C, tick/400: old bank {:.4} aJ, old trapezoid {:.4} aJ (the bank adds {:+.4}); steady bank {:.4} aJ ({:+.4})",
            sp::mhz(ramp),
            got[0],
            got[1],
            got[0] - got[1],
            got[2],
            got[2] - got[1]
        );
        let want = sp::OLD_POINT[i];
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 6e-5),
            "{got:?}"
        );
    }
}
