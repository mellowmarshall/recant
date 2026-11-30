//! The automatic mapper (slice 10, issue #908) on the native Stdlib v0 Q15
//! FFT kernels `spec/lang/examples/scoped/{fft_bfly_q15,fft8_q15}.rc`.
//! Every expected word comes from `recant_workloads::fft::fft_q15` and
//! every twiddle from `twiddle_q15`: a butterfly record is the last-stage
//! butterfly k of a length-n transform (a and b are the k-th outputs of
//! the length-n/2 transforms of the even and odd inputs, the outputs are
//! X[k] / n and X[k + n/2] / n), and the stage words of the length-8
//! transform are the length-2 and length-4 transforms of its bit-reversed
//! input slices. The records include both saturation corners (-32768 and
//! 32767). Each mapping runs on 2 lanes of 3 records, bit-exact against
//! these words and the R-MIR interpreter; every register is back at its
//! configured value (constants, else 0) with empty latches after each
//! record, and a full backward run gives back the initial state.

use crate::map::example;
use crate::map_loop::{check_one_and_two, parse_rc, verify_loop};
use recant_engine::kernels::word16;
use recant_engine::map::{MapError, Mapped, map, map_on};
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_syntax::runs::{Outcome, runs};
use recant_workloads::fft::{Cq15, MAX_LEN, fft_q15, twiddle_q15};
use recant_workloads::qgemm::Lcg;
use std::collections::BTreeMap;

const M: i16 = i16::MAX;
const N_: i16 = i16::MIN;
/// Butterfly store: 10 variables (6 received) and 5 local slots.
const BFLY_VARS: usize = 15;
/// Length-8 store: 64 variables (16 received) and 7 local slots.
const FFT8_VARS: usize = 71;

fn c(re: i16, im: i16) -> Cq15 {
    Cq15 { re, im }
}

fn words(z: &[Cq15]) -> Vec<u32> {
    z.iter()
        .flat_map(|p| [word16(p.re), word16(p.im)])
        .collect()
}

/// The forward twiddle W_n^k = (cos, -sin)(2πk/n) of `fft_q15`.
fn forward_twiddle(k: usize, n: usize) -> Cq15 {
    let (cos, sin) = twiddle_q15(k * (MAX_LEN / n));
    c(cos, -sin)
}

fn noise(g: &mut Lcg, n: usize) -> Vec<Cq15> {
    (0..n).map(|_| c(g.next_i16(), g.next_i16())).collect()
}

/// The two length-8 clamp vectors of `tests/engine/fft.rs`: the first
/// saturates X[7].im / 8 to -32768, the second X[7].re / 8 to 32767.
fn clamp_low() -> Vec<Cq15> {
    let mut x = vec![c(M, N_), c(N_, N_), c(N_, M), c(N_, M)];
    x.extend([c(M, M); 4]);
    x
}

fn clamp_high() -> Vec<Cq15> {
    let mut x = vec![c(M, M), c(M, N_), c(N_, N_), c(N_, N_), c(N_, M)];
    x.extend([c(M, M); 3]);
    x
}

/// The butterfly record of the last-stage butterfly `k` of `x`: the
/// received words (a, b, w) and the full final store.
fn bfly_record(x: &[Cq15], k: usize) -> (Vec<u32>, Vec<u32>) {
    let n = x.len();
    let even: Vec<Cq15> = x.iter().step_by(2).copied().collect();
    let odd: Vec<Cq15> = x.iter().skip(1).step_by(2).copied().collect();
    let (a, b) = (fft_q15(&even)[k], fft_q15(&odd)[k]);
    let y = fft_q15(x);
    let recv = words(&[a, b, forward_twiddle(k, n)]);
    let mut end = recv.clone();
    end.extend(words(&[y[k], y[k + n / 2]]));
    end.resize(BFLY_VARS, 0);
    (recv, end)
}

/// The cases of the butterfly's `// run:` lines, in order.
fn bfly_run_cases() -> Vec<(Vec<Cq15>, usize)> {
    vec![
        (vec![c(1000, -1000), c(500, 250)], 0),
        (clamp_low(), 3),
        (clamp_high(), 3),
        (vec![c(M, N_), c(M, N_), c(N_, M), c(N_, M)], 1),
    ]
}

/// The full final store of the length-8 transform of `x`: the input, the
/// stage-1 words (length-2 transforms of (x0, x4), (x2, x6), (x1, x5),
/// (x3, x7)), the stage-2 words (length-4 transforms of the even and the
/// odd inputs), X / 8, and the clean slots.
fn fft8_store(x: &[Cq15]) -> Vec<u32> {
    let pick = |idx: &[usize]| idx.iter().map(|&i| x[i]).collect::<Vec<_>>();
    let mut end = words(x);
    for pair in [[0, 4], [2, 6], [1, 5], [3, 7]] {
        end.extend(words(&fft_q15(&pick(&pair))));
    }
    end.extend(words(&fft_q15(&pick(&[0, 2, 4, 6]))));
    end.extend(words(&fft_q15(&pick(&[1, 3, 5, 7]))));
    end.extend(words(&fft_q15(x)));
    end.resize(FFT8_VARS, 0);
    end
}

/// The cases of the length-8 transform's `// run:` lines, in order.
fn fft8_run_cases() -> Vec<Vec<Cq15>> {
    let ramp = (0..8i16)
        .map(|i| c(1000 * i - 3000, if i % 2 == 0 { 500 * i } else { -500 * i }))
        .collect();
    vec![clamp_low(), clamp_high(), ramp]
}

/// `const NAME = VALUE` declarations of a `.rc` source.
fn consts(src: &str) -> BTreeMap<String, u32> {
    src.lines()
        .filter_map(|l| l.strip_prefix("const "))
        .map(|l| {
            let (name, v) = l.split_once(" = ").expect("const NAME = VALUE");
            let v = match v.strip_prefix("0x") {
                Some(h) => u32::from_str_radix(h, 16),
                None => v.parse(),
            };
            (name.to_string(), v.expect("a word"))
        })
        .collect()
}

/// Every `// run:` line of `src`, as (start, end) stores.
fn run_lines(src: &str) -> Vec<(Vec<u32>, Vec<u32>)> {
    runs(src)
        .expect("run lines")
        .into_iter()
        .map(|r| match r.want {
            Outcome::Ok(end) => (r.start, end),
            Outcome::Stop(why) => panic!("run line stops: {why}"),
        })
        .collect()
}

/// After every record every register is back at its configured value
/// (the constants, 0 elsewhere) and every latch is empty; a backward run
/// of the whole configuration gives back the initial state.
pub(crate) fn check_each_record(name: &str, m: &Mapped) {
    let mut e = m.plan.engine().unwrap_or_else(|f| panic!("{name}: {f:?}"));
    let initial = e.state().clone();
    let cfg = &m.plan.config;
    for (pe, regs) in initial.regs.iter().enumerate() {
        for (r, &v) in regs.iter().enumerate() {
            let held = (cfg.consts.iter().chain(&cfg.live))
                .any(|&(p, reg, _)| p == pe && reg.index() == r);
            assert!(held || v == 0, "{name}: PE {pe} r{r} starts at {v}");
        }
    }
    let per = cfg.cycles() / m.records as u64;
    for rec in 0..m.records {
        let ran = e
            .run(per, false)
            .unwrap_or_else(|f| panic!("{name}: {f:?}"));
        assert_eq!(ran, per, "{name}: record {rec} cycles");
        let s = e.state();
        assert_eq!(s.regs, initial.regs, "{name}: record {rec} registers");
        assert!(
            s.latches.iter().flatten().all(Option::is_none),
            "{name}: record {rec} latches"
        );
    }
    let total = cfg.cycles();
    assert_eq!(e.run(total, true).expect("backward"), total, "{name}");
    assert_eq!(e.state(), &initial, "{name}: backward state");
}

/// Golden lookup: the full final store of the record whose received words
/// start `s`.
fn golden_of(table: &[(Vec<u32>, Vec<u32>)]) -> impl Fn(&[u32]) -> Option<Vec<u32>> + '_ {
    move |s: &[u32]| {
        let (recv, end) = table
            .iter()
            .find(|(recv, _)| s.starts_with(recv))
            .expect("a known record");
        assert!(s[recv.len()..].iter().all(|&w| w == 0), "clean start");
        Some(end.clone())
    }
}

fn lanes_of(table: &[(Vec<u32>, Vec<u32>)]) -> Vec<Vec<Vec<u32>>> {
    table
        .chunks(3)
        .map(|l| l.iter().map(|r| r.0.clone()).collect())
        .collect()
}

/// Both saturation corners appear among the expected outputs.
fn assert_corners(table: &[(Vec<u32>, Vec<u32>)], outs: std::ops::Range<usize>) {
    for corner in [word16(N_), word16(M)] {
        assert!(
            table
                .iter()
                .any(|(_, end)| end[outs.clone()].contains(&corner)),
            "corner {corner:#x} in the outputs"
        );
    }
}

#[test]
fn fft_twiddle_constants_are_twiddle_q15() {
    let (src, _) = example("scoped/fft8_q15");
    let k = consts(&src);
    for j in 0..4 {
        let w = forward_twiddle(j, 8);
        assert_eq!(k[&format!("W{j}_RE")], word16(w.re), "W_8^{j} re");
        assert_eq!(k[&format!("W{j}_IM")], word16(w.im), "W_8^{j} im");
    }
    // The bias, rounding and clamp constants are the same in both kernels.
    let (bsrc, _) = example("scoped/fft_bfly_q15");
    let b = consts(&bsrc);
    for name in ["BK", "K16", "LO", "HI"] {
        assert_eq!(b[name], k[name], "{name}");
    }
    assert_eq!(
        (b["BK"], b["K16"], b["LO"]),
        (0x8000_8000, 1 << 16, 1 << 15)
    );
    assert_eq!(b["HI"], (1 << 16) + (1 << 15) - 1);
}

#[test]
fn fft_run_lines_are_fft_q15() {
    let (src, _) = example("scoped/fft_bfly_q15");
    let lines = run_lines(&src);
    let cases = bfly_run_cases();
    assert_eq!(lines.len(), cases.len());
    for ((start, end), (x, k)) in lines.iter().zip(&cases) {
        let (recv, want) = bfly_record(x, *k);
        let mut s = recv.clone();
        s.resize(BFLY_VARS, 0);
        assert_eq!((start, end), (&s, &want), "butterfly n {} k {k}", x.len());
    }
    let (src, _) = example("scoped/fft8_q15");
    let lines = run_lines(&src);
    let cases = fft8_run_cases();
    assert_eq!(lines.len(), cases.len());
    for ((start, end), x) in lines.iter().zip(&cases) {
        let mut s = words(x);
        s.resize(FFT8_VARS, 0);
        assert_eq!((start, end), (&s, &fft8_store(x)), "length 8 {x:?}");
    }
    assert_eq!(fft_q15(&clamp_low())[7].im, N_);
    assert_eq!(fft_q15(&clamp_high())[7].re, M);
}

#[test]
fn fft_butterfly_maps_on_one_pe_and_cluster() {
    let name = "scoped/fft_bfly_q15";
    let (_, module) = example(name);
    let ck = wf::check(&module).expect("well formed");
    let mut g = Lcg(908);
    let mut cases = bfly_run_cases();
    cases.push((noise(&mut g, 16), 5));
    cases.push((noise(&mut g, 64), 13));
    let table: Vec<_> = cases.iter().map(|(x, k)| bfly_record(x, *k)).collect();
    assert_corners(&table, 6..10);
    let lanes = lanes_of(&table);
    let recv: Vec<usize> = (0..6).collect();
    let golden = golden_of(&table);
    let ((m1, a1), (m2, a2)) = check_one_and_two(name, &ck, &recv, &lanes, &golden);
    assert_eq!(m1.sent, (0..10).collect::<Vec<_>>(), "slots stay in the PE");
    assert_eq!(m1.regs, vec![(15, 4, 2)]);
    assert_eq!(m1.iteration.len(), 152);
    assert_eq!(m1.plan.config.cycles(), 3 * 152);
    assert_eq!(a1.link_words, 0);
    assert_eq!(m2.regs, vec![(8, 3, 3), (7, 4, 4)]);
    assert_eq!(m2.iteration.len(), 229);
    assert_eq!(m2.plan.config.cycles(), 3 * 229);
    assert_eq!(a2.link_words, 312, "K=2 moves words between sites");
    check_each_record(name, &m1);
    check_each_record(name, &m2);
}

#[test]
fn fft8_maps_on_auto_cluster_and_refuses_smaller() {
    let name = "scoped/fft8_q15";
    let (_, module) = example(name);
    let ck = wf::check(&module).expect("well formed");
    let mut g = Lcg(32);
    let mut xs = fft8_run_cases();
    xs.push(vec![c(N_, N_); 8]);
    xs.push(
        (0..8)
            .map(|i| if i % 2 == 0 { c(M, M) } else { c(N_, N_) })
            .collect(),
    );
    xs.push(noise(&mut g, 8));
    let table: Vec<_> = xs.iter().map(|x| (words(x), fft8_store(x))).collect();
    assert_corners(&table, 48..64);
    let lanes = lanes_of(&table);
    let recv: Vec<usize> = (0..16).collect();
    let golden = golden_of(&table);
    // 16 received and 16 result words alone pass 31 registers, and the
    // 64 store words pass 2 × 31: one PE and K = 2, 3 are refused.
    for (k, want) in [
        (
            1,
            MapError::Registers {
                vars: 71,
                consts: 8,
                temps: 2,
            },
        ),
        (
            2,
            MapError::Registers {
                vars: 36,
                consts: 3,
                temps: 3,
            },
        ),
        (
            3,
            MapError::Registers {
                vars: 23,
                consts: 8,
                temps: 2,
            },
        ),
    ] {
        assert_eq!(map_on(&ck, &recv, &lanes, k).unwrap_err(), want, "K={k}");
    }
    let auto = map(&ck, &recv, &lanes).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(auto.lanes.iter().all(|l| l.sites.len() == 4), "auto K = 4");
    let four = map_on(&ck, &recv, &lanes, 4).expect("K=4");
    assert_eq!(four.plan.config, auto.plan.config, "map_on 4 == map");
    let (m4, a4, out4) = verify_loop(name, &ck, &recv, &lanes, &golden, auto);
    assert_eq!(m4.sent, (0..64).collect::<Vec<_>>(), "stage words leave");
    assert_eq!(
        m4.regs,
        vec![(18, 3, 3), (18, 3, 3), (18, 3, 3), (17, 8, 2)]
    );
    assert_eq!(m4.iteration.len(), 2678);
    assert_eq!(m4.plan.config.cycles(), 3 * 2678);
    assert_eq!(a4.link_words, 5616);
    check_each_record(name, &m4);
    let six = map_on(&ck, &recv, &lanes, 6).expect("K=6");
    let (m6, a6, out6) = verify_loop(name, &ck, &recv, &lanes, &golden, six);
    assert_eq!(out6, out4, "K=6 outputs == K=4 outputs");
    assert_eq!(m6.sent, m4.sent);
    let mut regs6 = vec![(12, 0, 0)];
    regs6.extend([(12, 3, 3); 4]);
    regs6.push((11, 8, 2));
    assert_eq!(m6.regs, regs6);
    assert_eq!(m6.iteration.len(), 3310);
    assert_eq!(a6.link_words, 9312);
    check_each_record(name, &m6);
}

/// A near-miss of each kernel stops with `SAssert` on the interpreter
/// and is refused by the mapper (`Assert`), not mapped.
#[test]
fn fft_near_misses_are_refused() {
    let (src, _) = example("scoped/fft_bfly_q15");
    // `top` uncomputes only `a` of `a + K16`: s is not 0 at its delocal.
    let bad = src.replacen("    s -= a + K16\n", "    s -= a\n", 1);
    assert_ne!(bad, src);
    let module = parse_rc(&bad);
    let ck = wf::check(&module).expect("well formed");
    let mut start = vec![0u32; BFLY_VARS];
    start[..6].copy_from_slice(&bfly_record(&bfly_run_cases()[0].0, 0).0);
    assert_eq!(
        recant_mir::interp::run(&ck, Dir::Forward, 8, 0, &start),
        Err(recant_mir::interp::Stop::Assert)
    );
    let recv: Vec<usize> = (0..6).collect();
    assert_eq!(
        map(&ck, &recv, &[vec![start[..6].to_vec()]]).unwrap_err(),
        MapError::Assert {
            proc: "top__ar_ur_xr".into()
        }
    );
    let (src, _) = example("scoped/fft8_q15");
    // The last twiddle step is dropped: wr is W_8^1, not W_8^3, at its
    // delocal.
    let bad = src.replacen("      wr ^= W1_RE ^ W3_RE;\n", "", 1);
    assert_ne!(bad, src);
    let module = parse_rc(&bad);
    let ck = wf::check(&module).expect("well formed");
    let mut start = words(&clamp_low());
    start.resize(FFT8_VARS, 0);
    assert_eq!(
        recant_mir::interp::run(&ck, Dir::Forward, 8, 0, &start),
        Err(recant_mir::interp::Stop::Assert)
    );
    let recv: Vec<usize> = (0..16).collect();
    assert_eq!(
        map(&ck, &recv, &[vec![start[..16].to_vec()]]).unwrap_err(),
        MapError::Assert {
            proc: "main".into()
        }
    );
}

/// The kernels start their locals at a bias (`local ur = BK`). The same
/// butterfly with a zero-started local (`local ur = 0 do ur += BK + ...`)
/// runs the same on the interpreter, and since slice 11 (issue #917) the
/// mapper maps it too: `State::prove_zero` drops the delocal's trailing
/// `ur ^= 0` before the exact-mirror proof (spec/engine/README.md §10,
/// slices 10 and 11). Slice 10 refused it with `Assert`.
#[test]
fn fft_zero_started_local_maps() {
    let name = "scoped/fft_bfly_q15 (local ur = 0)";
    let (src, _) = example("scoped/fft_bfly_q15");
    let zero = src
        .replacen(
            "local ur = BK do\n    ur += ",
            "local ur = 0 do\n    ur += BK + ",
            1,
        )
        .replacen(
            "    ur -= br * wr - bi * wi\n  delocal ur = BK",
            "    ur -= BK + br * wr - bi * wi\n  delocal ur = 0",
            1,
        );
    assert_eq!(zero.matches("ur = 0").count(), 2, "both ends rewritten");
    let module = parse_rc(&zero);
    let ck = wf::check(&module).expect("well formed");
    let (recv0, want0) = bfly_record(&clamp_low(), 3);
    let mut start = recv0.clone();
    start.resize(BFLY_VARS, 0);
    assert_eq!(
        recant_mir::interp::run(&ck, Dir::Forward, 8, 0, &start),
        Ok(want0)
    );
    let mut g = Lcg(917);
    let mut cases = bfly_run_cases();
    cases.push((noise(&mut g, 16), 5));
    cases.push((noise(&mut g, 64), 13));
    let table: Vec<_> = cases.iter().map(|(x, k)| bfly_record(x, *k)).collect();
    assert_corners(&table, 6..10);
    let lanes = lanes_of(&table);
    let recv: Vec<usize> = (0..6).collect();
    let golden = golden_of(&table);
    let ((m1, a1), (m2, a2)) = check_one_and_two(name, &ck, &recv, &lanes, &golden);
    assert_eq!(m1.sent, (0..10).collect::<Vec<_>>(), "ur stays in the PE");
    assert_eq!(m1.regs, vec![(15, 4, 2)]);
    assert_eq!(m1.iteration.len(), 150);
    assert_eq!(a1.link_words, 0);
    assert_eq!(m2.regs, vec![(8, 3, 3), (7, 4, 4)]);
    assert_eq!(m2.iteration.len(), 231);
    assert_eq!(a2.link_words, 312);
    check_each_record(name, &m1);
    check_each_record(name, &m2);
}
