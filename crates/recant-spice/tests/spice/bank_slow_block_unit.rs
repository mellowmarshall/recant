//! The slow loop on the real 8-phase block without ngspice (issue #716;
//! src/bank_slow_block.rs, src/bank_slow_block_seg.rs): the segments' data,
//! the 8-phase deck and its state nodes, the `.ic` restart and its reading,
//! the store and its key, the margin-exit count and the loops' energy.

use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_card_key::{sample_card, with_osdi};
use recant_spice::bank_cosim::{CoCycle, Drive, Pattern, Split, timing};
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck, trapped_peak};
use recant_spice::bank_phases::{Drivers, of_rails};
use recant_spice::bank_settle::{GUARDED_070, Schedule, WEIGHTS_070, guarded_for};
use recant_spice::bank_slow::{SLOW, STROBES, Slow};
use recant_spice::bank_slow_block::{self as sb, check, energy, exits, phase_seed, seam};
use recant_spice::bank_slow_block_seg::{self as seg, KeySpec, Meta, PhaseCycle, Segment};
use recant_spice::bank_slow_cost::{self as cost, COST};
use recant_spice::clocks::TICKS;
use recant_spice::lal2_prefix as px;
use recant_spice::vdd_flavor::Cond;

fn design() -> Design {
    let data = Load {
        c: C_REF,
        tau: 1e-11,
    };
    let none = Load { c: 0.0, tau: 1e-11 };
    Design::new(PICKS[0], (data, none), QModel::Equal)
}

fn rails(d: &Design) -> Vec<Banked> {
    let split = Split {
        c_block: 7e-15,
        replicas: 100,
        rest: Load {
            c: C_REF - 0.7e-12,
            tau: 1e-11,
        },
    };
    (0..TICKS)
        .map(|ph| Banked {
            ph,
            drive: Drive::locked(d, &split, &[Cx::default(); ORDER + 1]),
            split,
            control: None,
            even: None,
        })
        .collect()
}

/// A block deck body: the eight clocks, a driven input, a cell and its
/// start.
fn body() -> String {
    let mut b: String = (0..TICKS)
        .map(|p| format!("Vph{p} ph{p} 0 PWL(0 0 1 1)\n"))
        .collect();
    b.push_str("va_0h a_0h 0 PWL(0 0 1 0.7)\n");
    b.push_str("N0 ph1_g_ a_0h g_f0h 0 nmos_sram L=2.1e-8 nfin=1\n");
    b.push_str("N1 ph1_g_ a_0h g_f0h vdd pmos_sram L=2.1e-8 nfin=1\n");
    b.push_str("R0 ph1 ph1_g_ 10\nC0 g_f0h 0 1e-16\nVdd vdd 0 0.7\n");
    b.push_str(".nodeset v(g_f0h)=0.1 v(a_0h)=0\n");
    b
}

#[test]
fn segment_chains_carry_one_data_stream() {
    let long = px::chain(&Pattern::Random.waves(64));
    for first in [0, 16, 48] {
        let c = seg::chain(Pattern::Random, false, (first, 16, 64)).unwrap();
        // the sources run one wave past the segment
        assert_eq!(c.cycles, 17);
        for (a, b) in c.signals.iter().zip(&long.signals) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.values[..], b.values[first..first + 18], "{first}");
        }
    }
    assert!(
        seg::chain(Pattern::Random, true, (0, 16, 64))
            .unwrap()
            .balanced
    );
    assert!(seg::chain(Pattern::Random, false, (56, 16, 64)).is_err());
}

#[test]
fn every_rail_is_banked_and_every_state_is_named() {
    let (d, t) = (design(), timing(&px::PICKS[0]));
    let r = rails(&d);
    let text = coupled_deck(&body(), &d, &t, &r).unwrap();
    for p in 0..TICKS {
        assert!(text.contains(&format!("Vph{p} ph{p} bk{p} 0\n")), "φ{p}");
        assert!(text.contains(&format!("Vdrv{p} dr{p} bk{p} 0\n")), "φ{p}");
        assert!(text.contains(&format!("IDC{p} 0 dr{p} DC ")), "φ{p}");
    }
    let bank = seg::bank_states(&d, &r);
    assert_eq!(bank.len(), TICKS * (2 + 2 * d.res.len()));
    assert!(bank.contains(&"bk7".to_string()) && bank.contains(&"l0".to_string()));
    // the block's nodes: its devices', not ground nor any source's
    let block = seg::block_states(&body());
    assert_eq!(block, ["ph1_g_", "g_f0h"]);
    let no_rest: Vec<Banked> = r
        .iter()
        .map(|b| Banked {
            split: Split {
                rest: Load {
                    c: 0.0,
                    ..b.split.rest
                },
                ..b.split
            },
            ..b.clone()
        })
        .collect();
    assert_eq!(
        seg::bank_states(&d, &no_rest).len(),
        TICKS * (1 + 2 * d.res.len())
    );
}

#[test]
fn a_restart_starts_from_the_captured_state() {
    let (d, t) = (design(), timing(&px::PICKS[0]));
    let r = rails(&d);
    let own = coupled_deck(&body(), &d, &t, &r).unwrap();
    let mut names = seg::bank_states(&d, &r);
    names.extend(seg::block_states(&body()));
    let st: seg::State = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), 0.01 * i as f64))
        .collect();
    let next = seg::restart(&own, &st);
    assert!(own.contains(".nodeset ") && !next.contains(".nodeset "));
    assert_eq!(next.matches(".ic ").count(), names.len().div_ceil(8));
    for (n, x) in &st {
        assert_eq!(next.matches(&format!("v({n})={x:e}")).count(), 1, "{n}");
    }
    // the elements are untouched
    let body_lines = |s: &str| s.lines().filter(|l| !l.starts_with('.')).count();
    assert_eq!(body_lines(&own), body_lines(&next));
    // the state is read back from ngspice's prints
    let p = seg::prints(&names);
    assert_eq!(p.matches("print v(").count(), 2 * names.len());
    let out: String = st
        .iter()
        .map(|(n, x)| format!("v({n})[0] = {:e}\nv({n})[n_end] = {:e}\n", x + 1.0, x))
        .collect();
    let (first, last) = seg::read_prints(&format!("noise\n{out}"), &names).unwrap();
    assert_eq!(last, st);
    assert!((first[3].1 - st[3].1 - 1.0).abs() < 1e-12);
    assert!(seg::read_prints("v(bk0)[0] = 1\n", &names).is_err());
}

fn co(v: Vec<Cx>, e: f64) -> CoCycle {
    CoCycle {
        v,
        wave: 0.0,
        band: 0.0,
        res: 6e-14 * e,
        delivered: 4e-12 * e,
        recovered: 3.9e-12 * e,
        block: (2e-12, 1.9e-12),
        sustained: 1.6e-13 * e,
        stored: (1e-12, 1e-12),
    }
}

/// The target's harmonics (`on`) and the 9th 25% high (`off`: out of both
/// margins).
fn on_off(d: &Design) -> (Vec<Cx>, Vec<Cx>) {
    let on: Vec<Cx> = (0..=ORDER)
        .map(|k| match k {
            0 => Cx::new(d.pick.vdd / 2.0, 0.0),
            k if k % 2 == 1 => d.target(k),
            _ => Cx::default(),
        })
        .collect();
    let mut off = on.clone();
    off[9] = off[9].scale(1.25);
    (on, off)
}

#[test]
fn a_stored_segment_reads_back() {
    let d = design();
    let (on, off) = on_off(&d);
    let names: Vec<String> = ["bk0", "x0_0", "g_f0h"].map(String::from).to_vec();
    let st = |x: f64| names.iter().map(|n| (n.clone(), x)).collect::<Vec<_>>();
    let pc = |v: &Vec<Cx>, e| PhaseCycle {
        co: co(v.clone(), e),
        strobed: (0..STROBES).map(|j| 0.1 * j as f64).collect(),
    };
    let s = Segment {
        cycles: (0..2)
            .map(|p| {
                (0..seg::SEGMENT)
                    .map(|n| pc(if n % 3 == p { &off } else { &on }, 1.5))
                    .collect()
            })
            .collect(),
        start: st(0.25),
        end: st(0.5),
        meta: Meta {
            wall: 12.5,
            peak: 3 << 30,
            points: 140_000,
        },
    };
    let text = seg::encode(&s);
    assert_eq!(
        seg::parse(&text, (2, seg::SEGMENT), &names),
        Some(s.clone())
    );
    // a logic line (issue #754) is the logic's, not the segment's
    let logged = text.clone() + "l g_ 0e0 0e0 0e0 0e0 0e0\n";
    assert_eq!(seg::parse(&logged, (2, seg::SEGMENT), &names), Some(s));
    // another shape or other nodes are no hit
    assert!(seg::parse(&text, (3, seg::SEGMENT), &names).is_none());
    assert!(seg::parse(&text, (2, 8), &names).is_none());
    assert!(seg::parse(&text, (2, seg::SEGMENT), &names[..2]).is_none());
    assert!(seg::parse("c 0 1\n", (2, seg::SEGMENT), &names).is_none());
}

/// Issue #754: a segment that checks its block's logic has a key of its
/// own (`cosim v2 logic`); without the check the key is `cosim v1`'s.
#[test]
fn the_logic_check_has_its_own_store_key() {
    let t = timing(&px::PICKS[0]);
    let card = sample_card(1.80);
    let spec = KeySpec {
        pattern: Pattern::Random,
        deck: "N0 a b c 0 nmos\n",
        steps: 8192,
        tmax: t.cycle() / 8192.0,
        timing: &t,
        first: 0,
        cond: Cond::TYPICAL,
        bench: 0x1234,
        model: &card,
        uic: false,
    };
    let v1 = seg::key(&spec).unwrap();
    assert_eq!(seg::key_with(&spec, false).unwrap(), v1);
    let v2 = seg::key_with(&spec, true).unwrap();
    assert_ne!(v2, v1);
    assert_eq!(seg::key_with(&spec, true).unwrap(), v2);
}

#[test]
fn the_store_key_holds_every_setting_of_the_run() {
    let t = timing(&px::PICKS[0]);
    let card = sample_card(1.80);
    let deck = "N0 a b c 0 nmos\n.ic v(bk0)=1.5e-1 v(x0_0)=2e-3\n";
    let base = KeySpec {
        pattern: Pattern::Random,
        deck,
        steps: 8192,
        tmax: t.cycle() / 8192.0,
        timing: &t,
        first: 16,
        cond: Cond::TYPICAL,
        bench: 0x1234,
        model: &card,
        uic: false,
    };
    let k0 = seg::key(&base).unwrap();
    assert_eq!(seg::key(&base).unwrap(), k0);
    assert!(k0.starts_with("1-slowblk-Random-"), "{k0}");
    let ic = deck.replace("2e-3", "2.000001e-3");
    let (ramp, flat) = (
        recant_spice::clocks::Timing {
            ramp: t.ramp * 1.01,
            ..t
        },
        recant_spice::clocks::Timing {
            flat: t.flat * 1.01,
            ..t
        },
    );
    let refit = sample_card(1.81);
    let osdi = with_osdi((0xdead_beef, 1000), card.clone(), &[]);
    let hot = Cond {
        temp: 85.0,
        ..Cond::TYPICAL
    };
    let ss = Cond {
        corner: "SS",
        ..Cond::TYPICAL
    };
    let mutants = [
        KeySpec { deck: &ic, ..base },
        KeySpec {
            steps: 4096,
            ..base
        },
        KeySpec {
            tmax: base.tmax * 2.0,
            ..base
        },
        KeySpec {
            timing: &ramp,
            ..base
        },
        KeySpec {
            timing: &flat,
            ..base
        },
        KeySpec { first: 32, ..base },
        KeySpec { cond: hot, ..base },
        KeySpec { cond: ss, ..base },
        KeySpec {
            bench: 0x1235,
            ..base
        },
        KeySpec {
            model: &refit,
            ..base
        },
        KeySpec {
            model: &osdi,
            ..base
        },
        KeySpec {
            pattern: Pattern::Seeded(1),
            ..base
        },
        KeySpec {
            pattern: Pattern::Seeded(2),
            ..base
        },
    ];
    let mut keys = vec![k0];
    for m in &mutants {
        let k = seg::key(m).unwrap();
        assert!(!keys.contains(&k), "{k}");
        keys.push(k);
    }
    // no key at a temperature, step, ramp or flat time that is not finite
    for temp in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let c = Cond {
            temp,
            ..Cond::TYPICAL
        };
        assert!(seg::key(&KeySpec { cond: c, ..base }).is_err(), "{temp}");
    }
    assert!(
        seg::key(&KeySpec {
            tmax: f64::NAN,
            ..base
        })
        .is_err()
    );
    let bad = recant_spice::clocks::Timing {
        flat: f64::NAN,
        ..t
    };
    assert!(
        seg::key(&KeySpec {
            timing: &bad,
            ..base
        })
        .is_err()
    );
}

#[test]
fn the_estimate_holds_the_kept_nodes() {
    assert_eq!(seg::bytes((8, 16, 0), (0, 8192)), trapped_peak(8, 16, 0));
    let more = seg::bytes((8, 16, 3), (700, 8192)) - trapped_peak(8, 16, 3);
    assert_eq!(more, 700 * 8192 * 16 * seg::NODE_POINT);
}

#[test]
fn exits_count_each_departure_once() {
    let d = design();
    let (on, off) = on_off(&d);
    let pc = |v: &Vec<Cx>| PhaseCycle {
        co: co(v.clone(), 1.0),
        strobed: vec![0.0; STROBES],
    };
    let a: Vec<PhaseCycle> = [&on, &off, &off, &on, &off].map(pc).to_vec();
    let b: Vec<PhaseCycle> = [&off, &on, &on, &on, &on].map(pc).to_vec();
    let c = vec![a, b];
    for derived in [false, true] {
        let e = exits(&d, &c, 0..5, derived);
        assert_eq!((e.out.clone(), e.exits.clone()), (vec![3, 1], vec![2, 1]));
        assert_eq!((e.total_out(), e.total()), (4, 3));
        // a range that starts out of the margins: no exit at its start
        let late = exits(&d, &c, 2..5, derived);
        assert_eq!((late.out, late.exits), (vec![2, 0], vec![1, 0]));
    }
    // 5% on the 9th: out of #18's margins only
    let mut five = on.clone();
    five[9] = five[9].scale(1.05);
    let f = vec![vec![pc(&on), pc(&five)]];
    assert_eq!(exits(&d, &f, 0..2, false).total(), 1);
    assert_eq!(exits(&d, &f, 0..2, true).total(), 0);
    let w = sb::worst(&d, &f[0]);
    assert_eq!(w.amp.1, 9);
    assert!((w.amp.0 - 0.05).abs() < 1e-9, "{w:?}");
}

#[test]
fn the_loops_energy_is_paid_at_the_cadence() {
    let d = design();
    let (on, _) = on_off(&d);
    let s = Slow { m: 32, ..SLOW };
    let cycles: Vec<Vec<PhaseCycle>> = (0..TICKS)
        .map(|p| {
            (0..64)
                .map(|n| PhaseCycle {
                    co: co(on.clone(), 1.0 + 0.01 * (p + n) as f64),
                    strobed: vec![0.0; STROBES],
                })
                .collect()
        })
        .collect();
    // two updates per phase in 64 cycles at M = 32: the per-cycle account
    let e = energy(&d, (&s, &COST), &cycles, 2 * TICKS);
    let n = (TICKS * 64) as f64;
    assert!(
        (e.total.0 / (n * e.per_cycle.0) - 1.0).abs() < 1e-12,
        "{e:?}"
    );
    assert!(
        (e.total.1 / (n * e.per_cycle.1) - 1.0).abs() < 1e-12,
        "{e:?}"
    );
    // one update fewer: one step less
    let less = energy(&d, (&s, &COST), &cycles, 2 * TICKS - 1);
    assert!(((e.total.0 - less.total.0) / COST.step.0 - 1.0).abs() < 1e-6);
    let co: Vec<Vec<CoCycle>> = cycles
        .iter()
        .map(|x| x.iter().map(|y| y.co.clone()).collect())
        .collect();
    let open = of_rails(&d, &co, Drivers::Each);
    assert_eq!(e.open, open);
    assert_eq!(e.eta[0], cost::eta(&d, &open, e.per_cycle.0));
    assert_eq!(e.eta[1], cost::eta(&d, &open, e.per_cycle.1));
    assert!(e.eta[1][0] <= e.eta[0][0]);
}

#[test]
fn the_run_takes_whole_segments_and_updates() {
    assert!(check(&Slow { m: 32, ..SLOW }, 64).is_ok());
    assert!(check(&Slow { m: 32, ..SLOW }, 48).is_err());
    assert!(check(&Slow { m: 24, ..SLOW }, 48).is_err());
    assert!(check(&Slow { m: 0, ..SLOW }, 64).is_err());
    // each phase draws its own noise
    let s: Vec<u64> = (0..TICKS).map(|p| phase_seed(7, p)).collect();
    for (i, a) in s.iter().enumerate() {
        assert!(*a != 7 && s[i + 1..].iter().all(|b| b != a));
    }
    // the hold is the pick's promoted one
    assert_eq!(
        guarded_for(&design()),
        Schedule::Guarded(GUARDED_070, WEIGHTS_070)
    );
}

#[test]
fn seam_distinguishes_smooth_drift_from_boundary_jump() {
    let d = design();
    let (base, _) = on_off(&d);
    let scaled = |step: usize, rate: f64| {
        let mut h = base.clone();
        let f = 1.0 + rate * step as f64;
        h[3] = Cx::new(h[3].re * f, h[3].im * f);
        PhaseCycle {
            co: co(h, 1.0),
            strobed: vec![0.0; STROBES],
        }
    };
    // phase 0 drifts strongly, phase 1 stays quiet
    let smooth: Vec<Vec<PhaseCycle>> = vec![
        (0..6).map(|i| scaled(i, 0.02)).collect(),
        (0..6).map(|i| scaled(i, 0.0005)).collect(),
    ];
    assert!(seam(&d, &smooth, 0).is_none());
    assert!(seam(&d, &smooth, 1).is_none());
    assert!(seam(&d, &smooth, 5).is_none());
    let s = seam(&d, &smooth, 3).expect("interior boundary");
    assert!((s.amp_ratio - 1.0).abs() < 1e-6, "{s:?}");
    // inject a small 0.5% step on quiet phase 1 (smaller than phase 0's 2% drift):
    // per-(phase, harmonic) comparison still catches it clearly
    let mut jumped = smooth;
    for c in &mut jumped[1][3..] {
        c.co.v[3].re *= 1.005;
        c.co.v[3].im *= 1.005;
    }
    let j = seam(&d, &jumped, 3).expect("jumped boundary");
    assert!(j.amp_ratio > 8.0, "{j:?}");
}
