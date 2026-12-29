use super::*;
use crate::{metrology::state, reversal::measured};

fn check(steps: &[isize], turn: usize, spoil: impl FnOnce(&mut Data)) -> crate::reversal::Return {
    let peaks: Vec<_> = (0..steps.len()).map(|i| (i as f64 + 0.25) * 1e-6).collect();
    let mut data = HashMap::from([("time".into(), peaks.clone())]);
    rails(
        &mut data,
        &steps.iter().copied().map(state).collect::<Vec<_>>(),
    );
    spoil(&mut data);
    let when = peaks[turn];
    let samples = peaks.into_iter().map(Some).collect::<Vec<_>>();
    measured(&Trace::new(data).unwrap(), &samples, when, 1e-6, 1.8)
        .unwrap()
        .0
}

const RETURN: [isize; 11] = [0, 1, 2, 3, 4, 5, 4, 3, 2, 1, 0];

#[test]
fn measured_return_passes() {
    let r = check(&RETURN, 5, |_| {});
    assert!(r.returned_home);
    assert_eq!((r.forward_steps, r.reverse_steps), (5, 5));
    assert_eq!(r.home_words, r.return_words);
}

#[test]
fn truncated_return_cannot_infer_the_last_sample() {
    for (path, turn) in [
        (&RETURN[..6], 5),
        (&RETURN[..10], 5),
        (&[0, 1, 2, 3, 4, 5, 6], 6),
        (&[0, 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1], 7),
    ] {
        let r = check(path, turn, |_| {});
        assert!(!r.returned_home);
        assert_eq!(r.return_words, None);
    }
}

#[test]
fn advancing_instead_of_reversing_fails() {
    let r = check(&(0..11).collect::<Vec<_>>(), 5, |_| {});
    assert!(!r.returned_home);
    assert_ne!(r.home_words, r.return_words);
}

#[test]
fn wrong_accumulator_return_fails() {
    let mut steps = RETURN;
    steps[10] = 3;
    let r = check(&steps, 5, |_| {});
    assert_eq!(r.return_words, Some([(3, 4), (1, 4), (2, 4)]));
    assert!(!r.returned_home);
}

#[test]
fn both_home_and_return_require_valid_rails() {
    for index in [0, 10] {
        let r = check(&RETURN, 5, |d| {
            d.get_mut("x0b03c0z1h").unwrap()[index] = 0.9
        });
        assert!(!r.returned_home);
    }
}
