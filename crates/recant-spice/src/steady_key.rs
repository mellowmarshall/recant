//! The store key of a steady cell-bench run (issue #517,
//! [`crate::cell_steady`]): the window, the step and method, the cell, the
//! metering, the bench (flavor, temperature, a fingerprint of its devices,
//! load, family and threshold shifts), both waves (supply, ramp, shape and
//! a flat time off the default) and the card. A deck input that is not in
//! the key would let a row replay for another deck: Tier 1 changes one
//! input at a time and checks that the deck text and the key change
//! together.

use crate::bank_step::Step;
use crate::cell_steady::AFTER;
use crate::clocks::Timing;
use crate::s2lal::Cell;
use crate::s2lal_bench as sb;
use crate::s2lal_sweep::Bench;

/// A wave's part of a key: supply, ramp, shape, and the flat time when it
/// is not [`crate::clocks::FLAT_FRACTION`] of the ramp (the default of
/// [`Timing::new`]: so the stored keys, all at the default, stay).
fn wave_key(t: &Timing) -> String {
    format!("{} {:e} {:?}{}", t.vdd, t.ramp, t.shape, sb::flat_suffix(t))
}

/// The bench's part of a key: flavor, temperature, a fingerprint of its
/// setup (devices, load, family) and threshold shifts.
pub fn bench_key(b: &Bench) -> String {
    bench_key_of(b.tg.flavor, &b.setup, b.tg.shift)
}

/// [`bench_key`] from its parts.
pub fn bench_key_of(flavor: crate::asap7::Flavor, s: &sb::Setup, shift: (f64, f64)) -> String {
    let fp = crate::lal2_chain_jobs::fingerprint(&format!("{s:?} {shift:?}"));
    format!("{} {} C bench {fp:016x}", flavor.lib(), s.temp)
}

/// The store key of a run (see the module notes); `card` is the bench's
/// model text.
pub fn key(
    bench: &str,
    (cell, meter): (Cell, bool),
    waves: (&Timing, &Timing),
    step: Step,
    card: &str,
) -> String {
    key_after(bench, (cell, meter), waves, (step, AFTER), card)
}

/// [`key`] of a run `after` cycles past its window: `steady after 1 …`, or
/// `old after 0 …` for the end-effect record.
pub fn key_after(
    bench: &str,
    (cell, meter): (Cell, bool),
    (rail, gates): (&Timing, &Timing),
    (step, after): (Step, usize),
    card: &str,
) -> String {
    let kind = if after == AFTER { "steady" } else { "old" };
    format!(
        "{kind} after {after} {} {} {} {bench} rail {} gates {}{}",
        step.key(),
        cell.name(),
        if meter { "metered" } else { "logic" },
        wave_key(rail),
        wave_key(gates),
        match bench.split_whitespace().next() {
            Some("SRAM") => crate::bank_card_key::suffix_for(crate::asap7::Flavor::Sram, card),
            Some("LVT") => crate::bank_card_key::suffix_for(crate::asap7::Flavor::Lvt, card),
            _ => format!(" card {:016x}", crate::lal2_chain_jobs::fingerprint(card)),
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Shape;
    use crate::harmonic::Bank;

    #[test]
    fn the_key_holds_the_window_the_step_the_cell_the_meter_and_the_bench() {
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let tr = Timing::new(0.7, 1e-8);
        let card = crate::bank_card_key::sample_card(1.80);
        let base = key(
            "SRAM 25 C bench 1",
            (Cell::Buffer, true),
            (&h, &h),
            Step::trap(3200),
            &card,
        );
        assert!(base.starts_with("steady after 1 step tick/3200 trap buffer metered SRAM 25 C bench 1 rail 0.7 1e-8 Harmonic"), "{base}");
        let others = [
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, true),
                (&h, &h),
                Step::trap(400),
                &card,
            ),
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, true),
                (&h, &h),
                Step::gear(3200),
                &card,
            ),
            key(
                "SRAM 25 C bench 1",
                (Cell::And, true),
                (&h, &h),
                Step::trap(3200),
                &card,
            ),
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, false),
                (&h, &h),
                Step::trap(3200),
                &card,
            ),
            key(
                "SRAM 25 C bench 2",
                (Cell::Buffer, true),
                (&h, &h),
                Step::trap(3200),
                &card,
            ),
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, true),
                (&tr, &h),
                Step::trap(3200),
                &card,
            ),
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, true),
                (&h, &h),
                Step::trap(3200),
                &crate::bank_card_key::sample_card(1.81),
            ),
        ];
        for o in &others {
            assert_ne!(o, &base);
        }
        // no old-window store key starts like it (margin.tsv, split.tsv,
        // #514's cycles rows, #274's vf rows)
        for old in ["margin ", "split ", "cycles after ", "vf "] {
            assert!(!base.starts_with(old));
        }
        assert_eq!(AFTER, 1);
        // the end-effect record has its own key
        let old = key_after(
            "SRAM 25 C bench 1",
            (Cell::Buffer, true),
            (&h, &h),
            (Step::trap(3200), 0),
            &card,
        );
        assert!(
            old.starts_with("old after 0 step tick/3200") && old != base,
            "{old}"
        );
    }

    fn setup() -> sb::Setup {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        sb::Setup {
            pair: crate::devices::Pair {
                nmos: d("nmos_sram"),
                pmos: d("pmos_sram"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: crate::s2lal_load::Fanout::Buffer,
            family: crate::lal2::Family::Lal2,
        }
    }

    /// One run's inputs: the bench setup, the cell, the metering, the waves
    /// and the step.
    type Inputs = (sb::Setup, Cell, bool, Timing, Timing, Step);

    #[test]
    fn a_flat_time_off_the_default_moves_the_key_and_the_default_keeps_it() {
        let card = crate::bank_card_key::sample_card(1.80);
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let wide = Timing { flat: 0.5e-8, ..h };
        let k = |t: &Timing| {
            key(
                "SRAM 25 C bench 1",
                (Cell::Buffer, true),
                (t, t),
                Step::trap(3200),
                &card,
            )
        };
        assert_ne!(k(&wide), k(&h));
        assert!(k(&wide).contains(" flat 5e-9"), "{}", k(&wide));
        // the default flat writes the key the stored rows hold
        assert!(!k(&h).contains("flat"));
        let w = "0.7 1e-8 Harmonic(Bank { n: 9, phase_deg: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0], amp_pct: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0] })";
        let stored = format!(
            "steady after 1 step tick/3200 trap buffer metered SRAM 25 C bench 1 rail {w} gates {w}"
        );
        assert_eq!(k(&h), stored + &crate::bank_card_key::suffix(&card));
    }

    #[test]
    fn every_input_that_changes_the_deck_changes_the_key() {
        // one input at a time: the deck text and the key change together
        // (an input that changes the key only, such as the temperature or
        // the step's largest step, reaches the run outside the deck text)
        let card = crate::bank_card_key::sample_card(1.80);
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let base: Inputs = (setup(), Cell::Buffer, true, h, h, Step::trap(3200));
        let dev = |m: &str, l: f64, nfin: u32| crate::devices::Device {
            model: m.into(),
            l,
            nfin,
        };
        let mut v: Vec<Inputs> = Vec::new();
        let with = |f: &dyn Fn(&mut Inputs)| {
            let mut x = base.clone();
            f(&mut x);
            x
        };
        v.push(with(&|x| x.0.pair.nmos = dev("nmos_lvt", 2.1e-8, 1)));
        v.push(with(&|x| x.0.pair.pmos = dev("pmos_sram", 2.2e-8, 1)));
        v.push(with(&|x| x.0.pair.nmos = dev("nmos_sram", 2.1e-8, 2)));
        v.push(with(&|x| x.0.gate_cap = 2e-16));
        v.push(with(&|x| x.0.temp = 100.0));
        v.push(with(&|x| x.0.family = crate::lal2::Family::S2lal));
        v.push(with(&|x| x.1 = Cell::Cswap));
        v.push(with(&|x| x.2 = false));
        v.push(with(&|x| x.3 = Timing { vdd: 0.6, ..h }));
        v.push(with(&|x| x.4 = Timing { vdd: 0.6, ..h }));
        v.push(with(&|x| {
            (x.3, x.4) = (Timing { ramp: 2e-8, ..h }, Timing { ramp: 2e-8, ..h })
        }));
        v.push(with(&|x| {
            (x.3, x.4) = (Timing { flat: 0.5e-8, ..h }, Timing { flat: 0.5e-8, ..h })
        }));
        v.push(with(&|x| x.3 = Timing::new(0.7, 1e-8)));
        v.push(with(&|x| x.4 = Timing::new(0.7, 1e-8)));
        v.push(with(&|x| {
            x.4 = h.with_shape(Shape::Harmonic(Bank::ideal(9).with_phase(9, 45.0)))
        }));
        v.push(with(&|x| x.5 = Step::gear(3200)));
        v.push(with(&|x| x.5 = Step::trap(400)));
        let run = |x: &Inputs| {
            let bench = bench_key_of(crate::asap7::Flavor::Sram, &x.0, (0.0, 0.0));
            let d = crate::cell_steady::deck(&x.0, (x.1, x.2), (&x.3, &x.4), x.5);
            (d.text, key(&bench, (x.1, x.2), (&x.3, &x.4), x.5, &card))
        };
        let (d0, k0) = run(&base);
        let mut deck_moves = 0;
        for (n, x) in v.iter().enumerate() {
            let (d, k) = run(x);
            deck_moves += usize::from(d != d0);
            assert!(
                d == d0 || k != k0,
                "input {n} changes the deck but not the key"
            );
            assert_ne!(k, k0, "input {n} does not move the key");
        }
        // the inputs that reach the deck text: all but the temperature and
        // the step size (the S2LAL family builds another netlist)
        assert_eq!(deck_moves, v.len() - 2);
        // the threshold shifts are in the bench's part
        let s = setup();
        let sk = |sh| bench_key_of(crate::asap7::Flavor::Sram, &s, sh);
        assert_ne!(sk((0.0, 0.0)), sk((0.01, 0.0)));
        assert_ne!(
            sk((0.0, 0.0)),
            bench_key_of(crate::asap7::Flavor::Lvt, &s, (0.0, 0.0))
        );
    }
}
