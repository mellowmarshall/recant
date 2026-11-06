//! Transmission-gate on-resistance on the calibrated ASAP7 cards (issues
//! #86, #94: each case on its own fitted shifts, the cells' TGs with their
//! extracted contacts).
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test tgate -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::tgate::{self, Sweep};
use recant_spice::tgate_sweep::{self, Bench, CORNERS, FLAVORS, TEMPS, VDDS};
use recant_spice::{devices, pex_tg, tgate_cap};

fn bench(flavor: Flavor, corner: &str) -> Bench {
    Bench::load(&asap7::tools_dir(), flavor, corner).expect("bench")
}

/// (a) The symmetric-difference conductance agrees with ngspice's own
/// small-signal (`.ac`) conductance at `Vds = 0` within 1%, at five signal
/// voltages including the worst point, for a strong case (LVT TT 0.70 V:
/// observed under 0.02%) and the weakest one (RVT FF 0.40 V: 0.64% at the
/// worst point, where the curve is sharpest; the error is the `dv²` term,
/// consistent with the halved-`dv` difference of 0.49% there). Halving `dv`
/// changes the conductance by under 1% at every point of every sweep of the
/// issue (every corner and temperature).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn independent_small_signal_method() {
    for (flavor, corner, vdd) in [(Flavor::Lvt, "TT", 0.70), (Flavor::Rvt, "FF", 0.40)] {
        let b = bench(flavor, corner);
        let s = b.sweep(vdd, b.liberty_temp());
        let c = b.run(&s).expect("sweep");
        let iw = tgate_sweep::summary(&c).worst[0].v_in;
        let n = c.v_in.len() - 1;
        let worst = c.v_in.iter().position(|&v| v == iw).unwrap();
        for i in [0, n / 4, worst, 3 * n / 4, n] {
            let ac = tgate::run_ac(&b.tools.tools, &b.tg, &s, c.v_in[i]).expect("ac");
            let e = c.chain[0][i] / ac - 1.0;
            println!(
                "{} {corner} {vdd} V, V_in {:.2}: R_on {:.3} kΩ, .ac {:.3} kΩ ({:+.4}%)",
                flavor.lib(),
                c.v_in[i],
                1e-3 / c.chain[0][i],
                1e-3 / ac,
                100.0 * e
            );
            assert!(e.abs() < 0.01, "differs by {:.3}%", 100.0 * e);
        }
    }
    for flavor in FLAVORS {
        for corner in CORNERS {
            let b = bench(flavor, corner);
            for (vdd, temp) in VDDS.into_iter().flat_map(|v| TEMPS.map(|t| (v, t))) {
                let lin =
                    tgate_sweep::summary(&b.run(&b.sweep(vdd, temp)).expect("sweep")).linearity;
                assert!(lin < 0.01, "{} {corner} {temp} {vdd}: {lin}", flavor.lib());
            }
        }
    }
}

/// (b) Swapping every device's drain and source gives the same conductance
/// at every point, within 1e-4 (observed: identical to the last printed
/// digit, as BSIM-CMG swaps source and drain inside the model). This checks
/// the deck's wiring of the devices, which the swapped deck text changes.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn terminal_swap_symmetry() {
    for (flavor, corner) in [(Flavor::Slvt, "SS"), (Flavor::Rvt, "TT")] {
        let b = bench(flavor, corner);
        for vdd in [0.40, 0.70] {
            let s = b.sweep(vdd, b.liberty_temp());
            let swapped = Sweep { swap: true, ..s };
            let tools = &b.tools.tools;
            assert_ne!(
                tgate::deck(tools, &b.tg, &s),
                tgate::deck(tools, &b.tg, &swapped)
            );
            let (c, w) = (b.run(&s).expect("sweep"), b.run(&swapped).expect("swapped"));
            for (k, (g, gs)) in c.chain.iter().zip(&w.chain).enumerate() {
                let e = g
                    .iter()
                    .zip(gs)
                    .map(|(a, b)| (a / b - 1.0).abs())
                    .fold(0.0, f64::max);
                println!(
                    "{} {corner} {vdd} V, k = {}: max |e| {e:.2e}",
                    flavor.lib(),
                    k + 1
                );
                assert!(e < 1e-4);
            }
        }
    }
}

/// (c) At `V_in = 0` the NMOS carries over 90% of the conductance (the PMOS
/// has |Vgs| = 0) and at `V_in = Vdd` the PMOS does, for every flavor,
/// corner and temperature at the lowest and highest supply.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn conductance_split_at_the_rails() {
    for flavor in FLAVORS {
        for corner in CORNERS {
            let b = bench(flavor, corner);
            for (vdd, temp) in [0.40, 0.70].into_iter().flat_map(|v| TEMPS.map(|t| (v, t))) {
                let m = tgate_sweep::summary(&b.run(&b.sweep(vdd, temp)).expect("sweep"));
                println!(
                    "{} {corner} {temp} °C {vdd} V: NMOS share at 0 {:.4}, PMOS share at Vdd {:.4}",
                    flavor.lib(),
                    m.nmos_share_low,
                    m.pmos_share_high
                );
                assert!(m.nmos_share_low > 0.9 && m.pmos_share_high > 0.9);
            }
        }
    }
}

/// (d) The device instances, cards, shifts and options of the TG decks
/// reproduce the INVx1 leakage that #14 matches to the Liberty file: an
/// inverter of the bare INVx1 devices (3 fins, from the extract) draws,
/// with the input low (NMOS off) and high (PMOS off), within 1% of the PEX
/// cell's simulated leakage (observed under 0.1%), both on the case's own
/// fitted shifts, and within 1% of the Liberty value (the fit's tolerance
/// is 0.2%), at the corner's own supply and temperature.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn cross_check_invx1_leakage() {
    let pct = |a: f64, b: f64| 100.0 * (a / b - 1.0);
    for flavor in FLAVORS {
        for corner in CORNERS {
            let b = bench(flavor, corner);
            let c = b.case.conditions;
            let pex = b.case.leakage(b.shift).expect("PEX leakage");
            let bare = |high| {
                devices::run_inverter_leakage(&b.tools.tools, &b.cell, c.temp, c.vdd, high)
                    .expect("bare leakage")
            };
            let (lo, hi) = (bare(false), bare(true));
            println!(
                "{} {corner}: input low {lo:.2} pW (PEX {:+.3}%, Liberty {:+.2}%), \
input high {hi:.2} pW (PEX {:+.3}%, Liberty {:+.2}%)",
                flavor.lib(),
                pct(lo, pex.sim_in_low),
                pct(lo, pex.lib_in_low),
                pct(hi, pex.sim_in_high),
                pct(hi, pex.lib_in_high)
            );
            assert!(pct(lo, pex.sim_in_low).abs() < 1.0);
            assert!(pct(hi, pex.sim_in_high).abs() < 1.0);
            assert!(pct(lo, pex.lib_in_low).abs() < 1.0);
            assert!(pct(hi, pex.lib_in_high).abs() < 1.0);
        }
    }
}

/// (e) Trends that must hold physically, on the simulated sweeps (every
/// corner card at every temperature of [`TEMPS`]): the worst-point R_on
/// falls as Vdd rises; SLVT < LVT < RVT and FF < TT < SS at every corner,
/// temperature and supply; and a chain of k TGs is k times one TG within
/// 0.1% (small-signal, the chain's internal nodes sit near `V_in`).
/// Temperature: at 0.40 V the TG is weakest cold, R_on falling strictly
/// from −40 to 125 °C for every flavor and corner (temperature inversion:
/// near threshold the falling |Vt| outweighs the falling mobility). At
/// 0.70 V the order is mixed (observed: SLVT and LVT weakest hot, RVT still
/// weakest cold), so the test prints it there and asserts only the 0.40 V
/// inversion.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn physical_trends() {
    let t = asap7::tools_dir();
    let mut worst = std::collections::BTreeMap::new();
    for flavor in FLAVORS {
        for corner in CORNERS {
            let b = Bench::load(&t, flavor, corner).expect("bench");
            for (ti, temp) in TEMPS.iter().enumerate() {
                let r = tgate_sweep::run_case(&b, *temp, &VDDS).expect("case");
                let rw = r.worst_r();
                assert!(
                    rw.windows(2).all(|w| w[1] < w[0]),
                    "{} {corner} {temp}: {rw:?}",
                    flavor.lib()
                );
                for p in &r.points {
                    for k in [1, 2] {
                        assert!(p.summary.chain_dev[k] < 1e-3, "{:?}", p.summary.chain_dev);
                    }
                }
                worst.insert((flavor.lib(), corner, ti), rw);
            }
        }
    }
    for (i, _) in VDDS.iter().enumerate() {
        for (ti, _) in TEMPS.iter().enumerate() {
            for corner in CORNERS {
                let r = |f: Flavor| worst[&(f.lib(), corner, ti)][i];
                assert!(r(Flavor::Slvt) < r(Flavor::Lvt) && r(Flavor::Lvt) < r(Flavor::Rvt));
            }
            for flavor in FLAVORS {
                let r = |c: &str| worst[&(flavor.lib(), c, ti)][i];
                assert!(r("FF") < r("TT") && r("TT") < r("SS"));
            }
        }
    }
    for flavor in FLAVORS {
        for corner in CORNERS {
            let over_t = |i: usize| -> Vec<f64> {
                (0..TEMPS.len())
                    .map(|ti| worst[&(flavor.lib(), corner, ti)][i])
                    .collect()
            };
            let (low, high) = (over_t(0), over_t(VDDS.len() - 1));
            let kohm = |r: &[f64]| {
                r.iter()
                    .map(|x| format!("{:.1}", x / 1e3))
                    .collect::<Vec<_>>()
            };
            println!(
                "{} {corner}, −40..125 °C: 0.40 V {:?} kΩ; 0.70 V {:?} kΩ",
                flavor.lib(),
                kohm(&low),
                kohm(&high)
            );
            assert!(
                low.windows(2).all(|w| w[1] < w[0]),
                "no inversion at 0.40 V"
            );
        }
    }
}

/// (f) The checks reject broken decks that ngspice runs without an error:
/// a PMOS whose source is left on an unconnected node (a typo), and a sweep
/// that stops halfway; and a deck whose model fails to load is an error.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn checks_catch_broken_decks() {
    let b = bench(Flavor::Lvt, "TT");
    let s = b.sweep(0.55, b.liberty_temp());
    let tools = &b.tools.tools;
    let deck = tgate::deck(tools, &b.tg, &s);
    assert!(tgate::run_deck(tools, &s, &deck).is_ok());
    let typo = deck.replace("Nt1p0p t1p0px 0 t1p0py vdd", "Nt1p0p t1p0px 0 t1p0pz vdd");
    assert_ne!(typo, deck);
    let e = tgate::run_deck(tools, &s, &typo).unwrap_err();
    println!("typo: {}", e.lines().next().unwrap_or(""));
    assert!(e.contains("terminal currents differ") || e.contains("is not NMOS + PMOS"));
    let short = deck.replace("dc vin 0 0.55 0.01", "dc vin 0 0.27 0.01");
    assert_ne!(short, deck);
    let e = tgate::run_deck(tools, &s, &short).unwrap_err();
    println!("short: {}", e.lines().next().unwrap_or(""));
    assert!(e.contains("has 28 points, expected 56"));
    let no_model = deck.replace("pre_osdi ", "pre_osdi /nonexistent/");
    assert!(tgate::run_deck(tools, &s, &no_model).is_err());
}

/// (g) The cells' TGs from the real PEX netlists (issue #94): every
/// reference cell has exactly one TG of its size in every flavor, the
/// same layout in each (contact resistances equal across flavors up to
/// the order of the two nets), each net's NMOS–PMOS resistance of the
/// 1-fin TG includes at least the two 19.38 Ω `V0LISD` vias the extract
/// states (on one net of the 3-fin TG the two contacts share a `LISD`
/// strap and no via: 22.8 Ω), and the
/// contacts raise R_on by a small amount (the cell TG against the bare
/// 1-fin pair on the same fitted cards, LVT TT 0.70 V: observed +0.98% at
/// the worst point; asserted between 0 and 5%).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn cell_tgs_and_their_contacts() {
    let t = asap7::tools_dir();
    for (base, nfin) in pex_tg::REFERENCE_CELLS {
        let mut seen = Vec::new();
        for flavor in FLAVORS {
            let (cell, g) = pex_tg::reference(&t, flavor, nfin).expect("reference TG");
            println!(
                "{cell}: {} / {} nfin {nfin}, nets {:?}, R_np {:.2?} Ω, C_net {:.4?} fF",
                g.nmos.0,
                g.pmos.0,
                g.nets,
                g.r_np,
                g.c_net.map(|c| c * 1e15)
            );
            assert!(g.c_net.iter().all(|&c| c > 0.01e-15 && c < 2e-15));
            assert!(cell.starts_with(base));
            let floor = if nfin == 1 { 2.0 * 19.37 } else { 10.0 };
            assert!(g.r_np.iter().all(|&r| r > floor && r < 500.0));
            let mut r = g.r_np;
            r.sort_by(f64::total_cmp);
            seen.push(r);
        }
        assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
    }
    let b = bench(Flavor::Lvt, "TT");
    let s = b.sweep(0.70, b.liberty_temp());
    let cell = tgate_sweep::summary(&b.run(&s).expect("cell TG")).worst[0].r;
    let bare = devices::Tg::bare(&b.cell.with_nfin(1));
    let r0 = tgate_sweep::summary(&tgate::run(&b.tools.tools, &bare, &s).expect("bare")).worst[0].r;
    let up = cell / r0 - 1.0;
    println!(
        "LVT TT 0.70 V worst R_on: cell TG {cell:.1} Ω, bare {r0:.1} Ω ({:+.2}%)",
        100.0 * up
    );
    assert!(up > 0.0 && up < 0.05);
}

/// (h) The TG's own output capacitance (issue #94, [`tgate_cap`]) is a
/// capacitance: the same at 1 and 10 MHz within 0.1% (observed: equal to
/// the printed digits), and
/// it scales with the fins: the 3-fin cell TG's is 2 to 3.5 times the
/// 1-fin's (observed 2.82–3.07×;
/// LVT TT 25 °C, 0.70 V, both sides, V_in at 0, Vdd/2, Vdd).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn tg_output_capacitance() {
    let t = asap7::tools_dir();
    let b = bench(Flavor::Lvt, "TT");
    let temp = b.liberty_temp();
    let tools = &b.tools.tools;
    let big = pex_tg::reference(&t, Flavor::Lvt, 3).expect("3-fin").1.tg();
    for side in [0, 1] {
        for v in [0.0, 0.35, 0.70] {
            let c1 = tgate_cap::run(tools, &b.tg, 0.70, temp, v, side).expect("1 fin");
            let deck = tgate_cap::deck(tools, &b.tg, 0.70, temp, v, side)
                .replace("ac lin 1 1000000 1000000", "ac lin 1 10000000 10000000")
                .replace("(2*pi*1000000)", "(2*pi*10000000)");
            let out = recant_spice::ngspice::run(&tools.ngspice, &tools.lib_dir, &deck)
                .expect("10 MHz run");
            let c10 = recant_spice::ngspice::values(&out)["c_out"];
            let c3 = tgate_cap::run(tools, &big, 0.70, temp, v, side).expect("3 fins");
            println!(
                "side {side}, V_in {v}: 1 fin {:.4} fF (10 MHz {:+.2e}), 3 fins {:.4} fF ({:.2}×)",
                c1 * 1e15,
                c10 / c1 - 1.0,
                c3 * 1e15,
                c3 / c1
            );
            assert!((c10 / c1 - 1.0).abs() < 1e-3);
            assert!(c3 / c1 > 2.0 && c3 / c1 < 3.5);
        }
    }
}
