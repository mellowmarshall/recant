use recant_spice::bank_burst::Bench;
use recant_spice::bank_drift_trace::{Detuning, Jitter};
use recant_spice::bank_load_trace::LoadTrace;
use recant_spice::bank_sustainer::SusBench;

#[test]
fn jitter_is_deterministic_centered_and_scaled() {
    let jitter = Jitter {
        rms_s: 200e-12,
        seed: 1127,
    };
    let offsets = jitter.offsets(55).expect("offsets");
    assert_eq!(offsets, jitter.offsets(55).expect("same offsets"));
    assert_ne!(
        offsets,
        Jitter {
            seed: 1128,
            ..jitter
        }
        .offsets(55)
        .expect("different offsets")
    );
    let n = offsets.len() as f64;
    assert!((offsets.iter().sum::<f64>() / n).abs() < 1e-24);
    assert!(((offsets.iter().map(|x| x * x).sum::<f64>() / n).sqrt() - jitter.rms_s).abs() < 1e-24);
}

#[test]
fn workload_replays_the_same_states_at_each_amplitude() {
    let periodic = LoadTrace::periodic(0.5, 64, 16);
    for (block, states) in periodic.active.as_chunks::<16>().0.iter().enumerate() {
        assert!(
            states
                .iter()
                .all(|&active| active != block.is_multiple_of(2))
        );
    }
    let low = LoadTrace::seeded(0.1, 64, 1127);
    let high = LoadTrace::seeded(0.5, 64, 1127);
    assert_eq!(low.active, high.active);
    assert!(
        low.active
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .count()
            > 4
    );
}

pub(super) fn check_detuning(b: &Bench, bench: &mut SusBench, detuning: Detuning) {
    detuning.apply(b, bench).expect("detune");
    for ((old, new), ppm) in b.d.res.iter().zip(&bench.bank.d.res).zip(detuning.0) {
        let ratio = (old.lm / new.lm).sqrt();
        assert!((ratio - (1.0 + ppm * 1e-6)).abs() <= 2.0 * f64::EPSILON);
        assert_eq!(old.cm, new.cm);
    }
}
