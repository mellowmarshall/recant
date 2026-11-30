//! The Q15 FFT on the array against `recant_workloads::fft::fft_q15`: every
//! mapped length on noise, Baseline A's input, extremes, the two N = 8
//! clamp vectors, the refused lengths, zero garbage and the backward run
//! for small lengths; and the butterfly alone on one PE against the exact
//! `i64` formula (edges, twiddles 0°, 45° and 90°, −32768 · −32768
//! products, rounding ties, values that saturate on both sides).

use recant_engine::array::Array;
use recant_engine::cases::baseline_fft_input;
use recant_engine::config::{Config, SegmentBuilder, Topology};
use recant_engine::kernels::{KernelError, fft, word16};
use recant_workloads::fft::{Cq15, fft_q15, twiddle_q15};
use recant_workloads::qgemm::Lcg;

const M: i16 = i16::MAX;
const N_: i16 = i16::MIN;

fn c(re: i16, im: i16) -> Cq15 {
    Cq15 { re, im }
}

fn check(x: &[Cq15]) -> Vec<Cq15> {
    let (y, run) = fft::run(x).unwrap_or_else(|e| panic!("N {}: {e:?}", x.len()));
    assert_eq!(y, fft_q15(x), "N {}", x.len());
    let (end, start) = (run.engine.state(), &run.initial);
    assert_eq!(end.regs, start.regs, "N {}: registers back", x.len());
    assert_eq!(end.latches, start.latches, "N {}: latches back", x.len());
    y
}

#[test]
fn every_length_matches_golden() {
    let mut g = Lcg(808);
    for n in [2, 4, 8, 16, 32, 64] {
        let noise: Vec<Cq15> = (0..n).map(|_| c(g.next_i16(), g.next_i16())).collect();
        check(&noise);
        check(&vec![c(N_, N_); n]);
        check(&vec![c(M, M); n]);
        let alt: Vec<Cq15> = (0..n)
            .map(|i| if i % 2 == 0 { c(M, M) } else { c(N_, N_) })
            .collect();
        check(&alt);
    }
    check(&baseline_fft_input());
}

#[test]
fn baseline_input_is_baseline_a_signal() {
    use recant_baseline::suite::dsp::{LEN, SIGNAL};
    let x = baseline_fft_input();
    assert_eq!(x.len(), LEN);
    for (n, z) in x.iter().enumerate() {
        assert_eq!(*z, c(SIGNAL[n], SIGNAL[LEN - 1 - n]), "x[{n}]");
    }
}

#[test]
fn clamp_vectors_saturate_low_and_high() {
    let low = [
        c(M, N_),
        c(N_, N_),
        c(N_, M),
        c(N_, M),
        c(M, M),
        c(M, M),
        c(M, M),
        c(M, M),
    ];
    assert_eq!(check(&low)[7].im, i16::MIN);
    let high = [
        c(M, M),
        c(M, N_),
        c(N_, N_),
        c(N_, N_),
        c(N_, M),
        c(M, M),
        c(M, M),
        c(M, M),
    ];
    assert_eq!(check(&high)[7].re, i16::MAX);
}

#[test]
fn unmapped_lengths_are_refused() {
    for n in [0, 1, 3, 128] {
        assert!(
            matches!(fft::plan(&vec![c(0, 0); n]), Err(KernelError::Map(_))),
            "N {n}"
        );
    }
}

#[test]
fn small_lengths_run_back_to_the_initial_state() {
    for n in [2, 16] {
        let mut g = Lcg(n as u32);
        let x: Vec<Cq15> = (0..n).map(|_| c(g.next_i16(), g.next_i16())).collect();
        let (_, mut run) = fft::run(&x).expect("runs");
        let cycles = run.engine.counters().cycles;
        assert_eq!(run.engine.run(cycles, true), Ok(cycles), "N {n}");
        assert_eq!(run.engine.state(), &run.initial, "N {n}");
    }
}

/// The pre-saturation value floor((a·2^15 ± t + 2^15) / 2^16).
fn exact(a: i16, t: i64, plus: bool) -> i64 {
    let t = if plus { t } else { -t };
    ((i64::from(a) << 15) + t + (1 << 15)) >> 16
}

/// (top, bottom) on one PE, and the four pre-saturation values.
fn one_pe(a: Cq15, b: Cq15, w: (i16, i16)) -> ([i16; 4], [i64; 4]) {
    let (ar, ai) = (fft::slot(0), fft::slot(1));
    let mut cfg = Config::new(Topology { rows: 1, cols: 1 });
    let mut seg = SegmentBuilder::new(1);
    seg.place_all(0, 0, &fft::butterfly(ar, ai));
    cfg.segments.push(seg.finish(1));
    let vals = [
        (ar[0], a.re),
        (ar[1], a.im),
        (ai[0], b.re),
        (ai[1], b.im),
        (fft::W[0], w.0),
        (fft::W[1], w.1),
    ];
    for (r, v) in vals {
        cfg.live.push((0, r, word16(v)));
    }
    for (r, v, parked) in fft::registers() {
        let list = if parked {
            &mut cfg.consts
        } else {
            &mut cfg.live
        };
        list.push((0, r, v));
    }
    let mut arr = Array::new(cfg).expect("valid");
    while arr.step().expect("no fault") {}
    let got = fft::OUT.map(|r| arr.state().regs[0][r.index()] as i32 as i16);
    let (br, bi) = (i64::from(b.re), i64::from(b.im));
    let (wr, wi) = (i64::from(w.0), i64::from(w.1));
    let (tr, ti) = (br * wr - bi * wi, br * wi + bi * wr);
    let pre = [
        exact(a.re, tr, true),
        exact(a.im, ti, true),
        exact(a.re, tr, false),
        exact(a.im, ti, false),
    ];
    (got, pre)
}

#[test]
fn butterfly_matches_the_exact_formula() {
    let (c45, s45) = twiddle_q15(512);
    let twiddles = [(M, 0), (c45, -s45), (0, -M), (N_, 0), (0, N_), (16384, 0)];
    let edges = [0, 1, -1, M, N_, 2, 4];
    let mut values: Vec<(Cq15, Cq15)> = Vec::new();
    for &x in &edges {
        for &y in &edges {
            values.push((c(x, y), c(y, x)));
            values.push((c(x, x), c(N_, y)));
        }
    }
    let mut g = Lcg(32);
    values.extend((0..40).map(|_| (c(g.next_i16(), g.next_i16()), c(g.next_i16(), g.next_i16()))));
    let (mut low, mut high, mut ties) = (false, false, 0);
    for &w in &twiddles {
        for &(a, b) in &values {
            let (got, pre) = one_pe(a, b, w);
            let want = pre.map(|v| v.clamp(i16::MIN.into(), i16::MAX.into()) as i16);
            assert_eq!(got, want, "a {a:?} b {b:?} w {w:?}");
            low |= pre.iter().any(|&v| v < i16::MIN.into());
            high |= pre.iter().any(|&v| v > i16::MAX.into());
            let (br, bi) = (i64::from(b.re), i64::from(b.im));
            let tr = br * i64::from(w.0) - bi * i64::from(w.1);
            let v = (i64::from(a.re) << 15) + tr;
            ties += usize::from((v + (1 << 15)) % (1 << 16) == 0 && tr % (1 << 16) != 0);
        }
    }
    assert!(
        low && high,
        "pre-saturation values out of range on both sides"
    );
    assert!(ties > 0, "rounding ties covered");
}
