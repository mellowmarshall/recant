use crate::fir_filter::{lift, run_case};
use crate::fir_filter_ir::{standalone, whole};
use recant_lift::Lifted;

const BASELINE: [(&str, u32); 3] = [("taps.0", 16), ("x.0", 64), ("y.0", 64)];

struct Lcg(u64);

impl Lcg {
    fn word(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: usize) -> usize {
        self.word() as usize % n
    }

    fn sample(&mut self) -> i16 {
        match self.word() % 8 {
            0 => i16::MIN,
            1 => i16::MAX,
            _ => self.word() as i16,
        }
    }

    fn samples(&mut self, n: usize) -> Vec<i16> {
        (0..n).map(|_| self.sample()).collect()
    }
}

fn looped(ir: &str) -> Lifted {
    let l = lift(ir, &BASELINE);
    assert_eq!(l.unrolled.len(), 1, "only the inner loop is unrolled");
    assert_eq!(l.unrolled[0].times, 16);
    assert_eq!(
        l.headers.iter().filter(|h| h.iteration.is_none()).count(),
        1
    );
    assert_eq!(l.fuel(), 3);
    assert!(l.stats.rmir_instructions < 3_000, "{:?}", l.stats);
    let w = l.memory.as_ref().expect("wrapped FIR memory");
    let y = &w.memory.arrays[2];
    assert_eq!(y.history, Some(y.shadow.expect("a shadow") + y.len()));
    l
}

#[test]
fn fir_filter_into_lifts_as_a_loop_at_the_baseline_profile_and_runs_in_both_directions() {
    let l = looped(whole());
    let mut rng = Lcg(2039);
    let mut cases = vec![
        (16, 64, 64),
        (16, 64, 40),
        (16, 40, 64),
        (1, 64, 64),
        (0, 64, 64),
        (16, 0, 0),
        (16, 64, 0),
    ];
    cases.extend((0..12).map(|_| (rng.below(17), rng.below(65), rng.below(65))));
    for (t, n, y) in cases {
        let (taps, x) = (rng.samples(t), rng.samples(n));
        run_case(&l, &taps, &x, y);
    }
    run_case(&l, &[i16::MIN; 16], &[i16::MIN; 64], 64);
}

#[test]
fn fir_filter_into_standalone_crate_lifts_as_a_loop() {
    let l = looped(standalone());
    let mut rng = Lcg(507);
    let (taps, x) = (rng.samples(16), rng.samples(64));
    run_case(&l, &taps, &x, 64);
    run_case(&l, &[i16::MAX; 16], &[i16::MIN; 64], 64);
}
