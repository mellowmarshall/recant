//! The FinFET-switched ballast without ngspice (issue #724;
//! src/bank_ballast.rs, src/bank_ballast_deck.rs): the recorded trace's
//! plan keeps every rail at `C_REF` in every cycle, the switches scale with
//! their groups, the gates change only inside each phase's low plateau and
//! carry across a restart, the deck holds every switched branch (gates on
//! their drivers) with the rests reduced, a restart sets every ballast
//! node, the store key tells a ballasted deck from a plain one, and the
//! meters read the energies.

use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_ballast::{self as bb, END, FinBallast, Kind, R_ON_FIN, STEP, fins};
use recant_spice::bank_ballast_deck::{self as bbd, BalCycle, EG_C};
use recant_spice::bank_card_key::sample_card;
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern, theta, timing};
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
use recant_spice::bank_cosim_deck as deck;
use recant_spice::bank_cosim_jobs::Block;
use recant_spice::bank_even as be;
use recant_spice::bank_phases as phases;
use recant_spice::bank_slow_block_seg::{self as seg, KeySpec, SEGMENT};
use recant_spice::bank_trace::{Stage, costs, loads};
use recant_spice::clocks::{TICKS, Timing};
use recant_spice::devices::Device;
use recant_spice::energy::{Flow, Table};
use recant_spice::lal2_chain_run::Outcome;
use recant_spice::lal2_prefix as px;
use recant_spice::vdd_flavor::Cond;

pub(crate) const CYCLES: usize = 32;

pub(crate) fn design() -> Design {
    let data = Load {
        c: C_REF,
        tau: 1e-11,
    };
    let none = Load { c: 0.0, tau: 1e-11 };
    be::with_traps(&Design::new(PICKS[0], (data, none), QModel::Equal), 100e-15)
}

pub(crate) fn nmos() -> Device {
    Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    }
}

pub(crate) fn plan() -> (Stage, FinBallast) {
    let s = Stage::of_data().unwrap();
    let fb = FinBallast::new(&bb::trace(), CYCLES, &s, (&nmos(), 0.7)).unwrap();
    (s, fb)
}

/// A block of 7 fF R–C on every phase (as the trapped unit tests').
fn block(d: &Design) -> Block {
    let blk = Load {
        c: 7e-15,
        tau: 1e-11,
    };
    let cycles = |_: usize| {
        let mut i = vec![Cx::default(); ORDER + 1];
        for k in d.bank.harmonics() {
            i[k] = blk.y(d.w(k)) * d.target(k);
        }
        vec![BlockCycle {
            i,
            delivered: 0.0,
            recovered: 0.0,
        }]
    };
    let flow = Flow::default();
    Block {
        pattern: Pattern::Random,
        outcome: Outcome {
            cycles: 1,
            clocks: flow,
            clamps: flow,
            supply: flow,
            gated: flow,
            extra: flow,
            loads: 0.0,
            start: 0.0,
            points: 0,
            units: Vec::new(),
            by_cycle: Vec::new(),
        },
        cycles: cycles(bc::PHASE),
        rails: (0..TICKS).map(cycles).collect(),
    }
}

pub(crate) fn rails(d: &Design, tau: f64) -> Vec<Banked> {
    phases::rails(d, &[block(d)], Pattern::Random, tau).unwrap()
}

pub(crate) fn body() -> String {
    let mut b: String = (0..TICKS)
        .map(|p| format!("Vph{p} ph{p} 0 PWL(0 0 1 1)\n"))
        .collect();
    b.push_str("R0 ph1 n1 10\nC0 n1 0 1e-16\n.nodeset v(n1)=0.1\n");
    b
}

#[test]
fn the_recorded_trace_keeps_every_rail_at_c_ref() {
    let steps = bb::trace();
    // #18's main trace, gcd(12, 18): 1304 steps of four classes (1340 before
    // #743 lays out the one-iteration marks run once)
    assert_eq!(steps.len(), 1304);
    for c in ["forward", "uncompute", "memory", "control"] {
        assert!(steps.contains(&c), "{c}");
    }
    let (s, fb) = plan();
    assert_eq!((fb.step, fb.lsb), (STEP, f64::from(STEP) * s.c));
    assert_eq!(fb.codes.len(), CYCLES + 1);
    // the trace's first cycles hold three loads, 0.24 C_REF apart at the low
    // end (control 0.9, forward 1, memory 1.14): 8 binary groups of 32 stages
    let data = loads(&steps, CYCLES + 1, END, &s).unwrap();
    let k = costs(END);
    let kc = |c: &str| k.iter().find(|x| x.0 == c).unwrap().1;
    assert!((kc("memory") - kc("control") - 0.24).abs() < 1e-9);
    assert_eq!(fb.bits, 8);
    assert!((fb.swing() - 255.0 * fb.lsb).abs() < 1e-24);
    for c in -1..=CYCLES as i64 + 2 {
        let (dc, bl) = (fb.on_c(c, Kind::Data), fb.on_c(c, Kind::Ballast));
        assert!((dc + bl - fb.swing()).abs() < 1e-6 * fb.swing(), "{c}");
        assert!((dc - fb.code(c) as f64 * fb.lsb).abs() < 1e-6 * fb.swing());
        for g in &fb.groups {
            assert_ne!(fb.on(c, g.bit, Kind::Data), fb.on(c, g.bit, Kind::Ballast));
        }
    }
    // the data groups follow the load to within a step
    for (a, b) in [(0usize, 4usize), (4, 13), (13, 16)] {
        let dl = data[a] - data[b];
        let dg = (fb.code(a as i64) as f64 - fb.code(b as i64) as f64) * fb.lsb;
        assert!((dl - dg).abs() <= fb.lsb, "{a} {b}: {dl:e} {dg:e}");
    }
    assert_eq!(fb.code(-1), fb.code(0));
    // the trace swaps groups in its first 32 cycles
    let swaps: u32 = (1..CYCLES as i64).map(|c| fb.toggles(c)).sum();
    assert!(swaps > 0);
    // every rest takes the swing, the total stays C_REF
    let d = design();
    let r = rails(&d, s.tau);
    let red = fb.rails(&d, &r).unwrap();
    for (a, b) in r.iter().zip(&red) {
        let sp = &b.split;
        let total = sp.rest.c + fb.swing() + sp.replicas as f64 * sp.c_block;
        assert!((total - C_REF).abs() < 1e-9 * C_REF, "φ{}", a.ph);
        assert!(sp.rest.c > 0.0 && sp.rest.tau == a.split.rest.tau);
    }
    let mut small = r.clone();
    small[3].split.rest.c = 0.5 * fb.swing();
    assert!(fb.rails(&d, &small).unwrap_err().contains("φ3"));
    // #18's enables, per toggled ballast stage
    let e = 0.5 * s.c_gate * 0.49 * f64::from(STEP);
    for c in 1..CYCLES {
        let want = e * f64::from(
            (0..fb.bits)
                .filter(|b| (fb.code(c as i64 - 1) ^ fb.code(c as i64)) >> b & 1 == 1)
                .map(|b| 1u32 << b)
                .sum::<u32>(),
        );
        assert!((fb.model_enable[c] - want).abs() < 1e-24, "{c}");
    }
}

#[test]
fn the_switches_scale_with_their_groups() {
    let (s, fb) = plan();
    assert_eq!(fins(32, 2.0, 4.0), 16);
    assert_eq!(fins(1, 1.0, 1e6), 1);
    for (b, g) in fb.groups.iter().enumerate() {
        assert_eq!(g.bit as usize, b);
        // the gate driver charges its gate in TAU_GATE
        let tau = g.r_gate * f64::from(g.nfin) * bb::C_GG_FIN;
        assert!((tau - bb::TAU_GATE).abs() < 1e-9 * bb::TAU_GATE);
        assert_eq!(g.stages, STEP << b);
        assert!((g.c - f64::from(g.stages) * s.c).abs() < 1e-27);
        assert!((g.r * g.c - s.tau).abs() < 1e-6 * s.tau);
        // the switch's conductance matches its stages': R_on ≤ R, within one fin
        assert!(g.r_on() <= g.r * 1.000_001, "{g:?}");
        assert!(R_ON_FIN / f64::from(g.nfin - 1) > g.r, "{g:?}");
        if b > 0 {
            let p = fb.groups[b - 1];
            assert!(g.nfin > p.nfin && g.nfin <= 2 * p.nfin + 1, "{g:?}");
            assert!(g.r_gate < p.r_gate);
        }
    }
    // no tiny or huge switch: 23 fins for 32 stages, 2,931 for 4,096
    let (lo, hi) = (fb.groups[0].nfin, fb.groups[7].nfin);
    assert!(
        (16..=64).contains(&lo) && (2000..=8192).contains(&hi),
        "{lo} {hi}"
    );
    assert_eq!(fb.fins(), 2 * fb.groups.iter().map(|g| g.nfin).sum::<u32>());
}

#[test]
fn the_gates_change_only_inside_the_low_plateau() {
    let (_, fb) = plan();
    let px_t = timing(&px::PICKS[0]);
    let trap = Timing::new(px_t.vdd, px_t.ramp);
    for t in [px_t, trap] {
        let tc = t.cycle();
        let e = bbd::EDGE * t.ramp / 2.0;
        for ph in 0..TICKS {
            let times = bbd::toggle_times(&t, ph, SEGMENT);
            assert!(times.len() >= SEGMENT);
            for &b in &times {
                // bank phase π: the low plateau's centre
                let th = theta(&t, ph, b).rem_euclid(2.0 * std::f64::consts::PI);
                assert!((th - std::f64::consts::PI).abs() < 1e-9, "φ{ph} {th}");
                // the trapezoid's own low plateau holds the whole edge
                let lo = (ph as f64 * t.tick() + 4.0 * t.tick() + t.ramp).rem_euclid(tc);
                let x = (b - e - lo).rem_euclid(tc);
                assert!(x > 0.0 && x + 2.0 * e < 4.0 * t.tick() - t.ramp, "φ{ph}");
                assert!(b - e > 0.0);
            }
            // each pulse of phase ph sees its own cycle's code
            for first in [0, 16] {
                for n in 0..SEGMENT {
                    let x = n as f64 * tc + t.peak(ph) % tc;
                    // phase 7's pulse of cycle 0 falls in the second window
                    let pulse = n as i64 + first as i64 - (t.peak(ph) / tc).floor() as i64;
                    assert_eq!(bbd::cycle_at(&t, ph, first, x), pulse, "φ{ph} {n}");
                }
            }
            for g in &fb.groups {
                for k in Kind::BOTH {
                    let pts = bbd::gate_points(&fb, &t, ph, (0, SEGMENT), (g.bit, k));
                    assert!(pts.windows(2).all(|w| w[1].0 > w[0].0));
                    // every value is 0 or V, and only edges at the low plateau
                    for w in pts.windows(2).filter(|w| w[0].1 != w[1].1) {
                        let mid = 0.5 * (w[0].0 + w[1].0);
                        assert!(times.iter().any(|b| (b - mid).abs() < 1e-15), "φ{ph}");
                        assert!((w[1].0 - w[0].0 - 2.0 * e).abs() < 1e-15);
                    }
                    // a restart's gates start where the last segment's stop
                    let next = bbd::gate_points(&fb, &t, ph, (16, SEGMENT), (g.bit, k));
                    let end = SEGMENT as f64 * tc;
                    let last = pts.iter().rfind(|p| p.0 <= end).unwrap().1;
                    let edge = pts.iter().any(|p| p.0 > end - e && p.0 < end + e);
                    assert!(edge || last == next[0].1, "φ{ph} {} {k:?}", g.bit);
                }
            }
        }
    }
}

#[test]
fn the_deck_holds_every_switched_branch_and_reduced_rests() {
    let (s, fb) = plan();
    let (d, t) = (design(), timing(&px::PICKS[0]));
    let r = rails(&d, s.tau);
    let red = fb.rails(&d, &r).unwrap();
    let plain = coupled_deck(&body(), &d, &t, &r).unwrap();
    let own = coupled_deck(&body(), &d, &t, &red).unwrap();
    let text = bbd::patch(&own, (&d, &t), &red, &fb, (0, SEGMENT));
    assert!(text.starts_with(&own) && text.contains(bbd::TAG));
    for (a, b) in r.iter().zip(&red) {
        let p = a.ph;
        let cl = |deck: &str| -> f64 {
            let l = deck
                .lines()
                .find(|l| l.starts_with(&format!("CL{p} ")))
                .unwrap();
            l.split_whitespace().nth(3).unwrap().parse().unwrap()
        };
        assert!((cl(&plain) - cl(&text) - fb.swing()).abs() < 1e-9 * fb.swing());
        assert!(text.contains(&format!("RL{p} bk{p} l{p} {:e}\n", b.split.rest.r())));
        assert!(text.contains(&format!("Vbal{p} bk{p} bs{p} 0\n")));
        for g in &fb.groups {
            for k in Kind::BOTH {
                let n = |pre: &str| bbd::node(pre, p, g.bit, k);
                let (m, sn, gt, w) = (n("blm"), n("bls"), n("blg"), n("blw"));
                assert!(text.contains(&format!("R{} bs{p} {m} {:e}\n", n("bl"), g.r)));
                assert!(text.contains(&format!("C{} {m} {sn} {:e}\n", n("bl"), g.c)));
                let inst = format!(
                    "N{} {sn} {gt} 0 0 nmos_sram L=2e-8 nfin={}\n",
                    n("bl"),
                    g.nfin
                );
                assert!(text.contains(&inst), "{inst}");
                // the gate's driver: the PWL drive in Norton form through R_g
                assert!(text.contains(&format!("V{w} {w} 0 PWL(0e0 ")));
                let gm = 1.0 / g.r_gate;
                assert!(text.contains(&format!(
                    "G{gt} 0 {gt} {w} 0 {gm:e}\nR{gt} {gt} 0 {:e}\n",
                    g.r_gate
                )));
                let pw = format!("(v({w})*(v({w})-v({gt}))*{gm:e})");
                assert!(text.contains(&format!("max({pw},0)")));
            }
        }
        assert!(text.contains(&format!("Begp{p} 0 egp{p} I=")));
        assert!(text.contains(&format!("Cegn{p} egn{p} 0 {EG_C:e}\n")));
    }
    // 8 rails × 8 bits × a data and a ballast switch: 128 BSIM-CMG switches
    assert_eq!(text.matches("\nNbl").count(), TICKS * 2 * fb.bits as usize);
    // the store key tells the ballasted deck from the plain and the reduced
    let card = sample_card(1.80);
    let key = |deck: &str, first| {
        seg::key(&KeySpec {
            pattern: Pattern::Random,
            deck,
            steps: 8192,
            tmax: t.cycle() / 8192.0,
            timing: &t,
            first,
            cond: Cond::TYPICAL,
            bench: 7,
            model: &card,
            uic: false,
        })
        .unwrap()
    };
    let other = bbd::patch(&own, (&d, &t), &red, &fb, (16, SEGMENT));
    let keys = [key(&plain, 0), key(&own, 0), key(&text, 0), key(&other, 16)];
    for (i, a) in keys.iter().enumerate() {
        assert!(keys[i + 1..].iter().all(|b| a != b), "{i}");
    }
    let mut fewer = fb.clone();
    fewer.codes[5] ^= 1;
    let changed = bbd::patch(&own, (&d, &t), &red, &fewer, (0, SEGMENT));
    assert_ne!(key(&changed, 0), key(&text, 0));
}

#[test]
fn a_restart_sets_every_ballast_node_and_the_start_is_settled() {
    let (s, fb) = plan();
    let (d, t) = (design(), timing(&px::PICKS[0]));
    let red = fb.rails(&d, &rails(&d, s.tau)).unwrap();
    let own = coupled_deck(&body(), &d, &t, &red).unwrap();
    let text = bbd::patch(&own, (&d, &t), &red, &fb, (0, SEGMENT));
    let held = bbd::ballast_states(&red, &fb);
    assert_eq!(held.len(), TICKS * fb.bits as usize * 2 * 3);
    assert!(
        held.iter()
            .all(|n| ["blm", "bls", "blg"].iter().any(|x| n.starts_with(x)))
    );
    let ic = |n: &str| -> f64 {
        let key = format!("v({n})=");
        let at = text.find(&key).unwrap() + key.len();
        let end = text[at..].find([' ', '\n']).unwrap();
        text[at..at + end].parse().unwrap()
    };
    for r in &red {
        let p = r.ph;
        let rail = ic(&format!("bk{p}"));
        for g in &fb.groups {
            for k in Kind::BOTH {
                let (m, sn) = (
                    ic(&bbd::node("blm", p, g.bit, k)),
                    ic(&bbd::node("bls", p, g.bit, k)),
                );
                let on = fb.on(bbd::cycle_at(&t, p, 0, 0.0), g.bit, k);
                // a gate starts at its drive
                assert_eq!(
                    ic(&bbd::node("blg", p, g.bit, k)),
                    if on { 0.7 } else { 0.0 }
                );
                if on {
                    // settled: the capacitor near the rail (τ ≪ T), the
                    // switch's drop small
                    assert!(((m - sn) - rail).abs() < 0.02 && sn.abs() < 0.02, "φ{p}");
                    assert!(sn != 0.0);
                } else {
                    assert!(
                        (m - rail).abs() < 1e-12 && (sn - rail).abs() < 1e-12,
                        "φ{p}"
                    );
                }
            }
        }
    }
    let mut names = seg::bank_states(&d, &red);
    names.extend(seg::block_states(&body()));
    names.extend(held.iter().cloned());
    let st: seg::State = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), 1e-4 * i as f64 - 0.1))
        .collect();
    let next = format!("{}{}", seg::restart(&text, &st), bbd::meter_ic(&red));
    for (n, x) in &st {
        let at = format!("v({n})=");
        assert_eq!(next.matches(&at).count(), 1, "{n}");
        assert!(next.contains(&format!("{at}{x:e}")), "{n}");
    }
    // the drives (sources) are never states; every gate-energy integrator
    // (`egp`/`egn`) is zeroed by `.ic` on both cold start and restart
    let ics = |s: &str| -> String { s.lines().filter(|l| l.starts_with(".ic ")).collect() };
    for (label, deck) in [("start", &text), ("restart", &next)] {
        let ic_lines = ics(deck);
        assert!(
            !ic_lines.contains("v(blw") && ic_lines.contains("v(blg"),
            "{label}"
        );
        for r in &red {
            for e in ["egp", "egn"] {
                let pat = format!("v({e}{})=0e0", r.ph);
                assert_eq!(ic_lines.matches(&pat).count(), 1, "{label} {pat}");
            }
        }
    }
    let elements = |s: &str| s.lines().filter(|l| !l.starts_with('.')).count();
    assert_eq!(elements(&text), elements(&next));
}

#[test]
fn the_meters_read_the_ballast_and_gate_energies() {
    let t = timing(&px::PICKS[0]);
    let tc = t.cycle();
    let n = 400;
    let time: Vec<f64> = (0..=n).map(|i| 3.0 * tc * i as f64 / n as f64).collect();
    let mut tab = Table::new();
    tab.insert("time".into(), time.clone());
    // the rail at 0.5 V; 2 µA into the groups in cycle 1, −1 µA in cycle 2;
    // the gate integrators ramp 3 fJ and 1 fJ per cycle
    tab.insert("v(bk2)".into(), vec![0.5; n + 1]);
    tab.insert("v(l2)".into(), vec![0.5; n + 1]);
    let i: Vec<f64> = time
        .iter()
        .map(|x| if *x < 2.0 * tc { 2e-6 } else { -1e-6 })
        .collect();
    tab.insert("i(vbal2)".into(), i);
    tab.insert(
        "v(egp2)".into(),
        time.iter().map(|x| 3e-15 / EG_C * x / tc).collect(),
    );
    tab.insert(
        "v(egn2)".into(),
        time.iter().map(|x| 1e-15 / EG_C * x / tc).collect(),
    );
    let c = bbd::cycles(&tab, &t, 2, 3).unwrap();
    assert_eq!(c.len(), 2);
    let near = |a: f64, b: f64| (a - b).abs() < 2e-2 * b.abs().max(1e-30);
    assert!(near(c[0].delivered, 1e-6 * tc) && c[0].recovered < 2e-2 * c[0].delivered);
    assert!(near(c[1].recovered, 0.5e-6 * tc) && c[1].delivered < 2e-2 * c[1].recovered);
    assert!(near(c[0].gate, 3e-15) && near(c[1].gate_net, 1e-15));
    // the stored lines read back, and a short or missing phase is no hit
    let all = vec![c.clone(), c.clone()];
    let text = bbd::encode(&all);
    assert_eq!(bbd::parse(&text, (2, 2)), Some(all));
    assert!(bbd::parse(&text, (3, 2)).is_none() && bbd::parse(&text, (2, 3)).is_none());
    let one = BalCycle {
        delivered: 1.0,
        recovered: 2.0,
        gate: 3.0,
        gate_net: 4.0,
    };
    assert_eq!(
        bbd::parse("b 0 1e0 2e0 3e0 4e0\n", (1, 1)),
        Some(vec![vec![one]])
    );
    // the rail's account takes the metered draw as more load, and without
    // a meter it is unchanged
    let d = design();
    let sp = rails(&d, 1e-11)[2].split;
    for name in deck::vectors(&d, 2, &sp) {
        tab.entry(name).or_insert_with(|| vec![0.0; n + 1]);
    }
    let with = bc::cosim_cycles(&tab, &t, &d, (2, &sp), 3).unwrap();
    tab.remove("i(vbal2)");
    let without = bc::cosim_cycles(&tab, &t, &d, (2, &sp), 3).unwrap();
    assert!(near(with[0].delivered - without[0].delivered, 1e-6 * tc));
    assert!(near(with[1].recovered - without[1].recovered, 0.5e-6 * tc));
    assert_eq!(with[0].sustained, without[0].sustained);
}
