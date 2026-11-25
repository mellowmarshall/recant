//! The slow loop's segments on a trapped 8-phase block without ngspice
//! (issue #720; src/bank_slow_block_seg.rs, src/bank_phases.rs,
//! src/bank_even.rs): on `with_traps` every rail starts at its even steady
//! state, the state nodes hold each trap, a restart sets every trap's
//! node from the captured state, the store key tells a trapped deck from
//! a plain one, and the memory estimate charges the traps.

use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_card_key::sample_card;
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern, timing};
use recant_spice::bank_cosim_coupled::{Banked, TRAP_CYCLE, coupled_deck, trapped_peak};
use recant_spice::bank_cosim_jobs::Block;
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_phases as phases;
use recant_spice::bank_slow_block_seg::{self as seg, KeySpec};
use recant_spice::clocks::TICKS;
use recant_spice::energy::Flow;
use recant_spice::lal2_chain_run::Outcome;
use recant_spice::lal2_prefix as px;
use recant_spice::vdd_flavor::Cond;

/// The traps' motional capacitance, F (#383's pick).
const CM: f64 = 100e-15;

fn plain() -> Design {
    let data = Load {
        c: C_REF,
        tau: 1e-11,
    };
    let none = Load { c: 0.0, tau: 1e-11 };
    Design::new(PICKS[0], (data, none), QModel::Equal)
}

/// A random-pattern block on `d`: an R–C of 7 fF on every phase at the odd
/// harmonics plus a static even current on each.
fn block(d: &Design) -> Block {
    let blk = Load {
        c: 7e-15,
        tau: 1e-11,
    };
    let cycles = |ph: usize| {
        let mut i = vec![Cx::default(); ORDER + 1];
        for k in d.bank.harmonics() {
            i[k] = blk.y(d.w(k)) * d.target(k);
        }
        for k in EVENS {
            i[k] = Cx::new(1e-8 * (ph + 1) as f64, -2e-9 * k as f64);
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

/// The eight rails of `d` on [`block`] (as the slow loop's plant takes
/// them).
fn rails(d: &Design) -> Vec<Banked> {
    phases::rails(d, &[block(d)], Pattern::Random, 1e-11).unwrap()
}

fn body() -> String {
    let mut b: String = (0..TICKS)
        .map(|p| format!("Vph{p} ph{p} 0 PWL(0 0 1 1)\n"))
        .collect();
    b.push_str("R0 ph1 n1 10\nC0 n1 0 1e-16\n.nodeset v(n1)=0.1\n");
    b
}

#[test]
fn a_trapped_plant_starts_every_rail_at_its_even_steady_state() {
    let (p, t) = (plain(), be::with_traps(&plain(), CM));
    assert!(rails(&p).iter().all(|r| r.even.is_none()));
    let tr = rails(&t);
    assert_eq!(tr.len(), TICKS);
    for r in &tr {
        let e = r.even.expect("a trapped rail's even start");
        // matches the rail model's even steady state (−R I_k / Y(kω) without
        // the traps; the deck's traps start at that node voltage)
        let mean = bc::mean_current(&block(&t).rails[r.ph]);
        for (n, &k) in EVENS.iter().enumerate() {
            let y = be::rail_y(&t, &r.split, 1e-11, &[], k);
            let want = be::voltage(y, r.split.replicas, mean[k]);
            assert!((e[n] - want).abs() <= 1e-12 * want.abs(), "φ{} k={k}", r.ph);
            assert!(e[n].abs() > 0.0);
        }
    }
    // the drives are the same law's on either bank: the odd harmonics only
    for (a, b) in rails(&p).iter().zip(&tr) {
        assert_eq!(a.drive.j.len(), b.drive.j.len());
        assert_eq!(a.split.replicas, b.split.replicas);
    }
}

#[test]
fn every_trap_is_a_bank_state() {
    let (p, t) = (plain(), be::with_traps(&plain(), CM));
    let (rp, rt) = (rails(&p), rails(&t));
    let (sp, st) = (seg::bank_states(&p, &rp), seg::bank_states(&t, &rt));
    let odd = p.bank.harmonics().count();
    assert_eq!(p.res.len(), odd);
    assert_eq!(t.res.len(), odd + EVENS.len());
    // per rail: the node, two per resonator (odd and traps), the rest
    assert_eq!(st.len(), TICKS * (2 + 2 * (odd + EVENS.len())));
    assert_eq!(st.len() - sp.len(), TICKS * 2 * EVENS.len());
    for ph in 0..TICKS {
        for (m, r) in t.res.iter().enumerate() {
            for n in [format!("x{ph}_{m}"), format!("b{ph}_{m}")] {
                assert!(st.contains(&n), "{n}");
                assert_eq!(sp.contains(&n), m < odd, "{n} k={}", r.k);
            }
        }
    }
    // and each trap is in the deck, on the rail's node
    let deck = coupled_deck(&body(), &t, &timing(&px::PICKS[0]), &rt).unwrap();
    for ph in 0..TICKS {
        for m in odd..t.res.len() {
            assert!(
                deck.contains(&format!("R{ph}_{m} bk{ph} a{ph}_{m} ")),
                "φ{ph} {m}"
            );
            assert!(deck.contains(&format!("v(x{ph}_{m})=")), "φ{ph} {m}");
        }
    }
}

#[test]
fn a_restart_sets_every_trap_from_the_captured_state() {
    let t = be::with_traps(&plain(), CM);
    let r = rails(&t);
    let own = coupled_deck(&body(), &t, &timing(&px::PICKS[0]), &r).unwrap();
    let mut names = seg::bank_states(&t, &r);
    names.extend(seg::block_states(&body()));
    let st: seg::State = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), 1e-3 * i as f64 - 0.2))
        .collect();
    let next = seg::restart(&own, &st);
    assert!(!next.contains(".nodeset "));
    assert_eq!(next.matches(".ic ").count(), names.len().div_ceil(8));
    // each node, traps included, once and at the captured value (the even
    // start of the first segment is gone with the deck's own `.ic`)
    for (n, x) in &st {
        let at = format!("v({n})=");
        assert_eq!(next.matches(&at).count(), 1, "{n}");
        assert!(next.contains(&format!("{at}{x:e}")), "{n}");
    }
    let odd = t.bank.harmonics().count();
    let traps = (0..TICKS)
        .flat_map(|ph| (odd..t.res.len()).map(move |m| format!("v(b{ph}_{m})=")))
        .filter(|n| next.contains(n.as_str()))
        .count();
    assert_eq!(traps, TICKS * EVENS.len());
    let elements = |s: &str| s.lines().filter(|l| !l.starts_with('.')).count();
    assert_eq!(elements(&own), elements(&next));
}

#[test]
fn the_store_key_tells_a_trapped_deck_from_a_plain_one() {
    let tm = timing(&px::PICKS[0]);
    let card = sample_card(1.80);
    let (p, t) = (plain(), be::with_traps(&plain(), CM));
    let dp = coupled_deck(&body(), &p, &tm, &rails(&p)).unwrap();
    let dt = coupled_deck(&body(), &t, &tm, &rails(&t)).unwrap();
    // the trapped deck at the plain rails' start (no even state) too
    let bare: Vec<Banked> = rails(&t)
        .into_iter()
        .map(|r| Banked { even: None, ..r })
        .collect();
    let db = coupled_deck(&body(), &t, &tm, &bare).unwrap();
    let key = |deck: &str| {
        seg::key(&KeySpec {
            pattern: Pattern::Random,
            deck,
            steps: 8192,
            tmax: tm.cycle() / 8192.0,
            timing: &tm,
            first: 0,
            cond: Cond::TYPICAL,
            bench: 0x720,
            model: &card,
            uic: false,
        })
        .unwrap()
    };
    let (kp, kt, kb) = (key(&dp), key(&dt), key(&db));
    assert!(kp != kt && kt != kb && kp != kb, "{kp} {kt} {kb}");
    assert_eq!(key(&dt), kt);
}

#[test]
fn the_estimate_charges_each_trap() {
    let t = be::with_traps(&plain(), CM);
    // the segment's count: the resonators past the bank's own harmonics
    let traps = t.res.len() - t.bank.harmonics().count();
    assert_eq!(traps, EVENS.len());
    assert!(t.res[t.res.len() - traps..].iter().all(|r| r.k % 2 == 0));
    let r = rails(&t);
    let mut names = seg::bank_states(&t, &r);
    names.extend(seg::block_states(&body()));
    let (rails_n, n) = (r.len(), seg::SEGMENT);
    let with = seg::bytes((rails_n, n, traps), (names.len(), 8192));
    let without = seg::bytes((rails_n, n, 0), (names.len(), 8192));
    assert_eq!(with - without, (n * rails_n * traps) as u64 * TRAP_CYCLE);
    assert_eq!(
        with,
        trapped_peak(rails_n, n, traps) + (names.len() * 8192 * n) as u64 * seg::NODE_POINT
    );
    // the trap nodes' own share of the kept vectors
    let plain_names = seg::bank_states(&plain(), &rails(&plain())).len();
    assert_eq!(names.len() - plain_names - 1, TICKS * 2 * traps);
}
