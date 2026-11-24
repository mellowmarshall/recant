//! The ballast's calibrated start without ngspice (issue #729;
//! src/bank_ballast_cal.rs, src/bank_ballast.rs): an ideal R–C ballast of
//! the measured `c_eff` leaves every drive and even start as it was, a
//! real one moves them by exactly its excess draw, a bad calibration is
//! refused, the calibration deck is one rail on the target wave with every
//! data group on, its store key holds every setting, a stored calibration
//! reads back, the extraction reads a capacitor's draw, and a calibrated
//! run's first two segment decks are the same at 32 and 2048 cycles.

use crate::bank_ballast_unit::{CYCLES, body, design, nmos, plan, rails};
use recant_spice::bank::{Cx, Design, Load, ORDER};
use recant_spice::bank_ballast::{self as bb, FinBallast, Kind};
use recant_spice::bank_ballast_cal::{self as cal, BallastCal};
use recant_spice::bank_ballast_deck::{self as bbd};
use recant_spice::bank_card_key::sample_card;
use recant_spice::bank_cosim::{Pattern, theta, timing};
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_slow_block_seg::{self as seg, SEGMENT};
use recant_spice::bank_trace::Stage;
use recant_spice::energy::Table;
use recant_spice::lal2_prefix as px;
use recant_spice::vdd_flavor::Cond;

/// A calibration whose odd harmonics are an R–C of `c` and time constant
/// `tau` on the target, with `dc` and `even` (k = 2, 4, 6) besides.
fn rc_cal(d: &Design, (c, tau): (f64, f64), dc: f64, even: [Cx; 3]) -> BallastCal {
    let mut i = vec![Cx::default(); ORDER + 1];
    for k in d.bank.harmonics() {
        i[k] = Load { c, tau }.y(d.w(k)) * d.target(k);
    }
    i[0] = Cx::new(dc, 0.0);
    for (k, e) in EVENS.iter().zip(even) {
        i[*k] = e;
    }
    BallastCal {
        c_eff: c,
        i,
        delivered: 1e-12,
        recovered: 0.9e-12,
        drift_12: 0.0,
        wall: 1.0,
    }
}

fn setup() -> (Design, Stage, FinBallast, Vec<Banked>) {
    let (s, fb) = plan();
    let d = design();
    let r = rails(&d, s.tau);
    assert!(r.iter().all(|x| x.even.is_some()), "trapped rails");
    (d, s, fb, r)
}

#[test]
fn an_ideal_rc_ballast_of_c_eff_leaves_the_start_as_it_was() {
    let (d, s, fb, r) = setup();
    let zero = [Cx::default(); 3];
    for c_eff in [fb.swing(), 1.07 * fb.swing(), 0.8 * fb.swing()] {
        let calibrated = fb.clone().with_cal(rc_cal(&d, (c_eff, s.tau), 0.0, zero));
        let got = calibrated.rails(&d, &r).unwrap();
        for (a, b) in r.iter().zip(&got) {
            assert!((a.split.rest.c - c_eff - b.split.rest.c).abs() < 1e-24);
            assert_eq!(a.split.rest.tau, b.split.rest.tau);
            assert!((a.drive.dc - b.drive.dc).abs() < 1e-15);
            for (x, y) in a.drive.j.iter().zip(&b.drive.j) {
                assert!((*x - *y).abs() < 1e-15, "φ{}: {x:?} {y:?}", a.ph);
                assert!((*x - *y).abs() <= 1e-12 * x.abs(), "φ{}", a.ph);
            }
            for (x, y) in a.even.unwrap().iter().zip(b.even.unwrap()) {
                assert!((*x - y).abs() < 1e-15, "φ{}", a.ph);
            }
        }
    }
    // at c_eff = G_p the rests are the uncalibrated run's
    let plain = fb.rails(&d, &r).unwrap();
    let same = fb
        .clone()
        .with_cal(rc_cal(&d, (fb.swing(), s.tau), 0.0, zero))
        .rails(&d, &r)
        .unwrap();
    for (a, b) in plain.iter().zip(&same) {
        assert!((a.split.rest.c - b.split.rest.c).abs() < 1e-24);
        assert_eq!(a.drive.j.len(), b.drive.j.len());
        assert_eq!(a.even.is_some(), b.even.is_some());
    }
}

#[test]
fn a_real_ballast_moves_the_start_by_its_excess_draw() {
    let (d, s, fb, r) = setup();
    // switches double the time constant; off switches add 9 % capacitance
    let c_eff = 1.09 * fb.swing();
    let even = [
        Cx::new(2e-7, -1e-7),
        Cx::new(-5e-8, 3e-8),
        Cx::new(1e-8, 1e-8),
    ];
    let c = rc_cal(&d, (c_eff, 2.0 * s.tau), 3e-7, even);
    let got = fb.clone().with_cal(c.clone()).rails(&d, &r).unwrap();
    for (a, b) in r.iter().zip(&got) {
        let (old, new) = (a.split.rest, b.split.rest);
        assert!((old.c - c_eff - new.c).abs() < 1e-24);
        for ((k, x), y) in d.bank.harmonics().zip(&a.drive.j).zip(&b.drive.j) {
            let w = d.w(k);
            let want = *x + (new.y(w) - old.y(w)) * d.target(k) + c.i[k];
            assert!((want - *y).abs() < 1e-15, "φ{} k {k}", a.ph);
            // the excess of a slower R–C: both parts move
            let shift = *y - *x;
            let ideal = Load {
                c: c_eff,
                tau: s.tau,
            }
            .y(w)
                * d.target(k);
            let excess = c.i[k] - ideal;
            assert!((shift - excess).abs() < 1e-15, "φ{} k {k}", a.ph);
            assert!(
                shift.re.abs() > 1e-12 && shift.im.abs() > 1e-12,
                "{shift:?}"
            );
        }
        // AC-coupled Cbl groups have 0 steady-state DC, so drive.dc stays unchanged
        assert!((b.drive.dc - a.drive.dc).abs() < 1e-18);
        for ((x, y), (k, e)) in a
            .even
            .unwrap()
            .iter()
            .zip(b.even.unwrap())
            .zip(EVENS.iter().zip(even))
        {
            // as the block's even draw starts the rail (bank_phases::rails)
            let v = Cx::default() - e / be::rail_y(&d, &a.split, old.tau, &[], *k);
            assert!((*x + v - y).abs() < 1e-15, "φ{} k {k}", a.ph);
            assert!(v.abs() > 0.0);
        }
    }
    // refused: a rest not above c_eff, a non-finite or short calibration
    let rest = r.iter().map(|x| x.split.rest.c).fold(f64::MAX, f64::min);
    for bad_c in [rest, 1.5 * rest] {
        let mut x = c.clone();
        x.c_eff = bad_c;
        let e = fb.clone().with_cal(x).rails(&d, &r).unwrap_err();
        assert!(e.contains("not above"), "{e}");
    }
    let mut bad = vec![c.clone(); 4];
    bad[0].c_eff = f64::NAN;
    bad[1].i[3] = Cx::new(f64::INFINITY, 0.0);
    bad[2].i.pop();
    bad[3].c_eff = -1e-12;
    for x in bad {
        assert!(fb.clone().with_cal(x).rails(&d, &r).is_err());
    }
}

#[test]
fn the_calibration_deck_is_one_rail_on_the_target_with_data_groups_on() {
    let (d, _, fb, _) = setup();
    let t = timing(&px::PICKS[0]);
    let text = cal::deck(&d, &t, &fb);
    assert!(text.contains("\nVph0_dc vs0_0 0 DC "));
    assert_eq!(
        text.matches("\nVph0_").count(),
        1 + d.bank.harmonics().count()
    );
    assert!(!text.contains("Vph0 bk0 0 PWL"));
    assert!(text.contains("Vbal0 bk0 bs0 0\n"));
    assert_eq!(text.matches("\nNbl0_").count(), 2 * fb.bits as usize);
    assert!(!text.contains("bk1") && !text.contains("RL0") && !text.contains("CL0"));
    let ic = |n: &str| -> f64 {
        let key = format!("v({n})=");
        let at = text.find(&key).unwrap() + key.len();
        let end = text[at..].find([' ', '\n']).unwrap();
        text[at..at + end].parse().unwrap()
    };
    for g in &fb.groups {
        assert_eq!(ic(&bbd::node("blg", 0, g.bit, Kind::Data)), fb.vdd);
        assert_eq!(ic(&bbd::node("blg", 0, g.bit, Kind::Ballast)), 0.0);
        // the gates never move: one point per drive
        for k in Kind::BOTH {
            let w = bbd::node("blw", 0, g.bit, k);
            let line = text
                .lines()
                .find(|l| l.starts_with(&format!("V{w} ")))
                .unwrap();
            assert_eq!(line.matches("e").count(), 2, "{line}");
        }
    }
    // the series DC + SIN chain evaluates to the exact target wave at arbitrary times
    let dc_line = text.lines().find(|l| l.starts_with("Vph0_dc ")).unwrap();
    let v_dc: f64 = dc_line.split_whitespace().nth(4).unwrap().parse().unwrap();
    let sin_sources: Vec<(f64, f64, f64)> = text
        .lines()
        .filter(|l| l.starts_with("Vph0_") && l.contains(" SIN("))
        .map(|l| {
            let inner = l.split("SIN(").nth(1).unwrap().trim_end_matches(')');
            let nums: Vec<f64> = inner
                .split_whitespace()
                .map(|w| w.parse().unwrap())
                .collect();
            (nums[1], nums[2], nums[5])
        })
        .collect();
    assert_eq!(sin_sources.len(), d.bank.harmonics().count());
    let tc = t.cycle();
    for x in [0.0, tc / 7.0, 0.37 * tc, 0.83 * tc] {
        let sum: f64 = v_dc
            + sin_sources
                .iter()
                .map(|&(va, f, deg)| {
                    va * (2.0 * std::f64::consts::PI * f * x + deg.to_radians()).sin()
                })
                .sum::<f64>();
        assert!(
            (sum - d.target_at(theta(&t, 0, x))).abs() < 1e-12,
            "x={x:e}: sum={sum} target={}",
            d.target_at(theta(&t, 0, x))
        );
    }
    // every cycle's code is the top
    let st = cal::steady(&fb);
    assert!((0..40).all(|c| st.code(c) == fb.top()) && st.cal.is_none());
}

#[test]
fn the_calibration_store_key_holds_every_setting() {
    let (d, _, fb, _) = setup();
    let t = timing(&px::PICKS[0]);
    let card = sample_card(1.80);
    let text = cal::deck(&d, &t, &fb);
    let tmax = t.cycle() / 8192.0;
    let k = |deck: &str, tmax: f64, t: &recant_spice::clocks::Timing, cond: Cond, model: &str| {
        cal::key(deck, (tmax, t), cond, (7, model)).unwrap()
    };
    let base = k(&text, tmax, &t, Cond::TYPICAL, &card);
    assert_eq!(base, k(&text, tmax, &t, Cond::TYPICAL, &card));
    let hot = Cond {
        temp: 85.0,
        ..Cond::TYPICAL
    };
    let mut slow = t;
    slow.ramp *= 1.01;
    let mut other = fb.clone();
    other.groups[2].nfin += 1;
    let mut cooler = fb.clone();
    cooler.vdd = 0.65;
    let keys = [
        base.clone(),
        k(&text, tmax, &t, hot, &card),
        k(&text, tmax, &t, Cond::TYPICAL, &sample_card(1.81)),
        k(&text, 0.5 * tmax, &t, Cond::TYPICAL, &card),
        k(&text, tmax, &slow, Cond::TYPICAL, &card),
        k(&cal::deck(&d, &t, &other), tmax, &t, Cond::TYPICAL, &card),
        k(&cal::deck(&d, &t, &cooler), tmax, &t, Cond::TYPICAL, &card),
        cal::key(&text, (tmax, &t), Cond::TYPICAL, (8, &card)).unwrap(),
    ];
    for (i, a) in keys.iter().enumerate() {
        assert!(keys[i + 1..].iter().all(|b| a != b), "{i}");
    }
    for temp in [f64::NAN, f64::INFINITY] {
        let c = Cond {
            temp,
            ..Cond::TYPICAL
        };
        assert!(cal::key(&text, (tmax, &t), c, (7, &card)).is_err());
    }
    assert!(cal::key(&text, (f64::NAN, &t), Cond::TYPICAL, (7, &card)).is_err());
    // the plan's codes are not in the deck (every data group is on)
    let mut recoded = fb.clone();
    recoded.codes[3] ^= 1;
    assert_eq!(cal::deck(&d, &t, &recoded), text);
}

#[test]
fn a_stored_calibration_reads_back_and_a_bad_one_is_no_hit() {
    let d = design();
    let c = rc_cal(&d, (9e-12, 2e-11), 1e-7, [Cx::new(1e-8, 2e-8); 3]);
    let text = c.encode();
    assert_eq!(BallastCal::parse(&text), Some(c.clone()));
    let short: String = text.lines().take(ORDER).map(|l| format!("{l}\n")).collect();
    assert!(BallastCal::parse(&short).is_none());
    assert!(BallastCal::parse(&text.replace("cal 9e-12", "cal NaN")).is_none());
    assert!(BallastCal::parse(&text.replace("cal 9e-12", "cal -9e-12")).is_none());
    assert!(BallastCal::parse(&format!("{text}x 1\n")).is_none());
    assert!(BallastCal::parse("").is_none());
}

#[test]
fn the_extraction_reads_a_capacitors_draw() {
    let d = design();
    let t = timing(&px::PICKS[0]);
    let tc = t.cycle();
    let n = 6000;
    let c = 4e-12;
    let time: Vec<f64> = (0..=n).map(|i| 3.0 * tc * i as f64 / n as f64).collect();
    let wave = |x: f64, f: &dyn Fn(usize) -> Cx| -> f64 {
        let th = theta(&t, 0, x);
        d.bank
            .harmonics()
            .map(|k| (f(k) * Cx::polar(1.0, k as f64 * th)).re)
            .sum()
    };
    let mut tab = Table::new();
    tab.insert(
        "v(bk0)".into(),
        time.iter()
            .map(|x| 0.35 + wave(*x, &|k| d.target(k)))
            .collect(),
    );
    tab.insert(
        "i(vbal0)".into(),
        time.iter()
            .map(|x| wave(*x, &|k| Cx::new(0.0, d.w(k) * c) * d.target(k)))
            .collect(),
    );
    tab.insert("time".into(), time);
    let got = cal::extract(&tab, &d, &t, 2.5).unwrap();
    assert!((got.c_eff / c - 1.0).abs() < 1e-3, "{}", got.c_eff);
    assert!(got.drift_12 < 1e-9 && got.wall == 2.5);
    assert!(got.i[0].abs() < 1e-3 * got.i[1].abs());
    // a capacitor gives back what it took
    assert!((got.delivered - got.recovered).abs() < 1e-3 * got.delivered);
    // normalizing by measured rail voltage removes source-attenuation bias (e.g. PWL sinc^2)
    let scale = |k: usize| if k == 9 { 0.995 } else { 1.0 };
    let mut tab_att = Table::new();
    let time2 = tab["time"].clone();
    tab_att.insert(
        "v(bk0)".into(),
        time2
            .iter()
            .map(|x| 0.35 + wave(*x, &|k| d.target(k).scale(scale(k))))
            .collect(),
    );
    tab_att.insert(
        "i(vbal0)".into(),
        time2
            .iter()
            .map(|x| {
                wave(*x, &|k| {
                    Cx::new(0.0, d.w(k) * c) * d.target(k).scale(scale(k))
                })
            })
            .collect(),
    );
    tab_att.insert("time".into(), time2);
    let got_att = cal::extract(&tab_att, &d, &t, 2.5).unwrap();
    assert!(
        (got_att.i[9] - got.i[9]).abs() < 1e-12 * got.i[9].abs(),
        "normalized k=9 should remove source attenuation"
    );
    // a negative capacitance is no calibration
    let neg: Vec<f64> = tab["i(vbal0)"].iter().map(|x| -x).collect();
    tab.insert("i(vbal0)".into(), neg);
    assert!(cal::extract(&tab, &d, &t, 1.0).is_err());
}

#[test]
fn a_calibrated_runs_first_segments_are_the_same_at_32_and_2048_cycles() {
    let (d, s, _, r) = setup();
    let t = timing(&px::PICKS[0]);
    let c = rc_cal(&d, (8.6e-12, 2.0 * s.tau), 2e-8, [Cx::new(1e-8, 0.0); 3]);
    let plan = |cycles: usize| {
        FinBallast::new(&bb::trace(), cycles, &s, (&nmos(), 0.7))
            .unwrap()
            .with_cal(c.clone())
    };
    // the segment deck less the block body, which is a function of the
    // chain (compared beside it)
    let deck = |cycles: usize, first: usize| {
        let fb = plan(cycles);
        let red = fb.rails(&d, &r).unwrap();
        let chain = seg::chain(Pattern::Random, false, (first, SEGMENT, cycles)).unwrap();
        let own = coupled_deck(&body(), &d, &t, &red).unwrap();
        (
            chain,
            bbd::patch(&own, (&d, &t), &red, &fb, (first, SEGMENT)),
        )
    };
    for first in [0, SEGMENT] {
        let a = deck(CYCLES, first);
        for cycles in [512, 1024, 2048] {
            let b = deck(cycles, first);
            assert!(a.0 == b.0, "chain of segment {first}, {cycles} cycles");
            assert!(a.1 == b.1, "deck of segment {first}, {cycles} cycles");
        }
    }
    // the plan itself: the same codes over the first run's cycles
    let (p32, p2048) = (plan(CYCLES), plan(2048));
    assert_eq!((p32.bits, p32.lsb), (p2048.bits, p2048.lsb));
    assert_eq!(p32.codes[..=32], p2048.codes[..=32]);
}
