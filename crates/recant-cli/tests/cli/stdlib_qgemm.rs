//! `std/qgemm.rc` (#2199): the INT8 GEMM `qgemm` (per channel),
//! `qgemm_per_tensor` and `qgemm_accumulate` against
//! `recant_workloads::qgemm` bit for bit, on R-MIR and PISA-T, forward and
//! backward, without and with `--opt`. The cases are `GemmInput::tile()`,
//! seeded `GemmInput::random` inputs with and without ReLU and with nonzero
//! zero points, multipliers that saturate both ways, positive, zero and
//! negative shifts, a zero and a negative multiplier, biases near the `i32`
//! limits and smaller shapes. Every contract stop of the reference is an
//! SAssert stop in both directions on both engines, and the reference
//! panics on each one it can express; a domain stop comes before a word
//! changes. The const references, docs, lint, format and zero erasure are
//! checked too. Tier 1 runs the tile, one saturating instance and three
//! contract stops; Tier 2 runs every instance, every lane of the
//! fixed-point helpers (`stdlib_qgemm_fixed`), the edges of the overflow
//! test and every stop, then seeded instances with `K = 64` through
//! `recant run`.

use crate::stdlib_fips::{Case, LIMITS, Program, erased, module};
use crate::stdlib_qgemm_fixed::{
    Lane, lane_cases, mbqm_edge_lanes, mbqm_lanes, mbqm_program, rdbp_lanes, rdbp_program,
    requantize_edge_lanes, requantize_lane, requantize_lanes, requantize_program, srdhm_lanes,
};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
use recant_workloads::qgemm::{self, GemmInput, Lcg, OutputQuant, QMatrix};
use recant_workloads::quant::{self, Activation, Requant};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// One GEMM instance of any shape, row-major as `qgemm::qgemm` takes it.
#[derive(Clone, Debug)]
struct Gemm {
    m: usize,
    k: usize,
    n: usize,
    a: Vec<i8>,
    w: Vec<i8>,
    za: i8,
    zw: i8,
    bias: Vec<i32>,
    requant: Vec<Requant>,
    zout: i8,
    act: Activation,
}

/// `(M, K, N)`.
type Shape = (usize, usize, usize);

impl Gemm {
    fn from_input(g: &GemmInput) -> Gemm {
        Gemm {
            m: 4,
            k: g.k,
            n: 4,
            a: g.a.clone(),
            w: g.w.clone(),
            za: g.za,
            zw: g.zw,
            bias: g.bias.clone(),
            requant: g.requant.clone(),
            zout: g.zout,
            act: g.act,
        }
    }

    /// A seeded instance of shape `(m, k, n)` with the multipliers
    /// `requant` and, with `relu`, the ReLU clamp.
    fn draw(seed: u32, (m, k, n): Shape, requant: Vec<Requant>, relu: bool) -> Gemm {
        let mut g = Lcg(seed);
        let a = (0..m * k).map(|_| g.next_i8()).collect();
        let w = (0..n * k).map(|_| g.next_i8()).collect();
        let bias = (0..n)
            .map(|_| (g.next_u32() % 4001) as i32 - 2000)
            .collect();
        let (za, zw, zout) = (g.next_i8() / 2, g.next_i8() / 3, g.next_i8() / 4);
        let act = if relu {
            Activation::relu(zout)
        } else {
            Activation::NONE
        };
        Gemm {
            m,
            k,
            n,
            a,
            w,
            za,
            zw,
            bias,
            requant,
            zout,
            act,
        }
    }

    fn run<T>(&self, f: impl FnOnce(&QMatrix, &QMatrix, &OutputQuant) -> T) -> T {
        let a = QMatrix {
            data: &self.a,
            rows: self.m,
            cols: self.k,
            zero_point: self.za,
        };
        let w = QMatrix {
            data: &self.w,
            rows: self.n,
            cols: self.k,
            zero_point: self.zw,
        };
        let out = OutputQuant {
            requant: &self.requant,
            zero_point: self.zout,
            act: self.act,
        };
        f(&a, &w, &out)
    }

    fn expect(&self) -> Vec<i8> {
        self.run(|a, w, out| qgemm::qgemm(a, w, &self.bias, out))
    }

    fn accumulate(&self) -> Vec<i32> {
        self.run(|a, w, _| qgemm::accumulate(a, w, &self.bias))
    }

    /// The reference panics (a contract stop).
    fn panics(&self) -> bool {
        catch_unwind(AssertUnwindSafe(|| self.expect())).is_err()
    }

    /// `[Z_a, Z_w, Z_out, act_min, act_max]`.
    fn params(&self) -> Vec<i32> {
        [self.za, self.zw, self.zout, self.act.min, self.act.max]
            .map(i32::from)
            .to_vec()
    }

    fn mults(&self) -> (Vec<i32>, Vec<i32>) {
        self.requant.iter().map(|r| (r.multiplier, r.shift)).unzip()
    }

    /// The arrays `a`, `w`, `bias`, `mu`, `sh`, `q` and `c` before and
    /// after `main`, with `out` the expected output.
    fn case_with(&self, out: &[i32]) -> Case {
        let (mu, sh) = self.mults();
        let mut before = vec![
            bytes(&self.a),
            bytes(&self.w),
            words(&self.bias),
            words(&mu),
            words(&sh),
            words(&self.params()),
        ];
        let mut after = before.clone();
        before.push(vec![0; out.len()]);
        after.push(words(out));
        (before, after)
    }

    fn case(&self) -> Case {
        let out: Vec<i32> = self.expect().iter().map(|&b| b.into()).collect();
        self.case_with(&out)
    }
}

fn bytes(v: &[i8]) -> Vec<u32> {
    v.iter().map(|&b| i32::from(b) as u32).collect()
}

fn words(v: &[i32]) -> Vec<u32> {
    v.iter().map(|&w| w as u32).collect()
}

/// The procedure a GEMM program calls.
#[derive(Clone, Copy, Debug)]
enum Entry {
    PerChannel,
    PerTensor,
    Accumulate,
}

/// `main` on one instance of shape `(m, k, n)`: the params record is
/// built from `q` in a `with` setup, and `entry` writes into `c`.
fn program((m, k, n): Shape, entry: Entry) -> Program {
    let (r, call) = match entry {
        Entry::PerChannel => (n, format!("qgemm::<{m}, {k}, {n}>(&a, &w, &bias, &mu, &sh")),
        Entry::PerTensor => (
            1,
            format!("qgemm_per_tensor::<{m}, {k}, {n}>(&a, &w, &bias, &mu[0], &sh[0]"),
        ),
        Entry::Accumulate => (
            n,
            format!("qgemm_accumulate::<{m}, {k}, {n}>(&a, &w, &bias"),
        ),
    };
    gemm_main((m, k, n), r, &format!("cant lib::{call}, &p, &mut c)"))
}

/// `main` on a `(1, 1, 1)` instance that calls each entry point,
/// `qgemm_requantize` and `qgemm_mbqm`.
fn every_entry_program() -> Program {
    let calls = [
        "qgemm::<1, 1, 1>(&a, &w, &bias, &mu, &sh, &p, &mut c)",
        "qgemm_per_tensor::<1, 1, 1>(&a, &w, &bias, &mu[0], &sh[0], &p, &mut c)",
        "qgemm_accumulate::<1, 1, 1>(&a, &w, &bias, &p, &mut c)",
        "qgemm_requantize(&a[0], &mu[0], &sh[0], &p, &mut c[0])",
        "qgemm_mbqm(&a[0], &mu[0], &sh[0], &mut c[0])",
    ];
    let calls: Vec<String> = calls.iter().map(|c| format!("cant lib::{c}")).collect();
    gemm_main((1, 1, 1), 1, &calls.join("\n    "))
}

/// `main` on the arrays of an instance of shape `(m, k, n)` with `r`
/// multipliers and shifts: the params record is built from `q` in a `with`
/// setup, and `calls` run in its body.
fn gemm_main((m, k, n): Shape, r: usize, calls: &str) -> Program {
    let body = format!(
        "  with {{\n    let p: lib::QgemmParams\n    p.za ^= q[0]\n    p.zw ^= q[1]\n    p.zout ^= q[2]\n    p.act_min ^= q[3]\n    p.act_max ^= q[4]\n  }} do {{\n    {calls}\n  }}"
    );
    Program::new(
        "qgemm.rc",
        &[
            ("a", "i32", m * k),
            ("w", "i32", n * k),
            ("bias", "i32", n),
            ("mu", "i32", r),
            ("sh", "i32", r),
            ("q", "i32", 5),
            ("c", "i32", m * n),
        ],
        &body,
    )
}

const TILE_SHAPE: Shape = (4, 16, 4);

/// The instances of the tile's shape: the tile, seeded random ones with and
/// without ReLU and with nonzero zero points, multipliers that saturate
/// (positive shifts among them), a zero and a negative multiplier, and
/// biases near the `i32` limits with a multiplier near 1.
fn tile_cases() -> Vec<Gemm> {
    let reals = |r: [f64; 4]| r.map(Requant::from_real).to_vec();
    let mut big = Gemm::draw(2204, TILE_SHAPE, reals([0.999, 0.999, 0.5, 1e-6]), false);
    let (hi, lo) = (i32::MAX - 2_000_000, i32::MIN + 2_000_000);
    big.bias = vec![hi, lo, hi, lo];
    vec![
        Gemm::from_input(&GemmInput::tile()),
        Gemm::from_input(&GemmInput::random(2199, 16, 0, false)),
        Gemm::from_input(&GemmInput::random(2200, 16, 5, true)),
        Gemm::from_input(&GemmInput::random(2201, 16, -7, false)),
        Gemm::draw(2202, TILE_SHAPE, reals([0.05, 0.4, 1.0, 3.5]), false),
        Gemm::draw(2203, TILE_SHAPE, reals([0.0, -0.3, 2.0, 0.75]), true),
        big,
    ]
}

/// `n` multipliers `x`, `2 x`, ... .
fn steps(n: usize, x: f64) -> Vec<Requant> {
    (1..=n).map(|j| Requant::from_real(x * j as f64)).collect()
}

/// Smaller shapes, per channel.
fn shape_cases() -> Vec<Gemm> {
    vec![
        Gemm::draw(2205, (3, 7, 2), steps(2, 0.004), false),
        Gemm::draw(2206, (3, 7, 2), steps(2, 0.03), true),
        Gemm::draw(2207, (1, 1, 1), steps(1, 0.6), false),
        Gemm::draw(2208, (1, 1, 1), steps(1, 0.6), true),
    ]
}

/// Per-tensor instances of the tile's shape: one multiplier for all.
fn tensor_cases() -> Vec<Gemm> {
    vec![
        Gemm::draw(2209, TILE_SHAPE, steps(1, 0.004), true),
        Gemm::draw(2210, TILE_SHAPE, steps(1, 0.02), false),
    ]
}

/// `recant test` runs every case of `program` as a run line, forward and
/// backward on both engines, without and with `--opt`.
pub fn verify(mut program: Program, cases: &[Case]) {
    program.expect(cases);
    program.verify();
}

#[test]
fn stdlib_qgemm_cases_reach_every_edge() {
    let mut all: Vec<Gemm> = tile_cases();
    all.extend(shape_cases());
    all.extend(tensor_cases());
    let outs: Vec<i8> = all.iter().flat_map(Gemm::expect).collect();
    assert!(outs.contains(&i8::MAX) && outs.contains(&i8::MIN));
    let relu = |g: &Gemm| g.act.min > i8::MIN && g.expect().contains(&g.act.min);
    assert!(all.iter().any(relu));
    assert!(all.iter().any(|g| g.zw != 0 && g.za != 0));
    let rqs: Vec<Requant> = all.iter().flat_map(|g| g.requant.clone()).collect();
    assert!(rqs.iter().any(|r| r.shift > 0) && rqs.iter().any(|r| r.shift < 0));
    assert!(rqs.iter().any(|r| r.shift == 0 && r.multiplier != 0));
    assert!(rqs.iter().any(|r| r.multiplier == 0));
    assert!(rqs.iter().any(|r| r.multiplier < 0));
    let accs: Vec<i32> = all.iter().flat_map(Gemm::accumulate).collect();
    assert!(accs.iter().any(|&a| a > i32::MAX - 3_000_000));
    assert!(accs.iter().any(|&a| a < i32::MIN + 3_000_000));
}

/// The tile and the saturating instance with positive shifts; Tier 2 runs
/// every instance.
#[test]
fn stdlib_qgemm_matches_recant_workloads_on_the_tile() {
    let cases: Vec<Case> = [0, 4].iter().map(|&i| tile_cases()[i].case()).collect();
    verify(program(TILE_SHAPE, Entry::PerChannel), &cases);
}

/// Every instance of each entry point as run lines.
fn every_gemm_run_line() {
    let cases: Vec<Case> = tile_cases().iter().map(Gemm::case).collect();
    verify(program(TILE_SHAPE, Entry::PerChannel), &cases);
    let cases: Vec<Case> = tensor_cases().iter().map(Gemm::case).collect();
    verify(program(TILE_SHAPE, Entry::PerTensor), &cases);
    let tile = Gemm::from_input(&GemmInput::tile());
    let big = tile_cases().pop().unwrap();
    let cases: Vec<Case> = [tile, big]
        .iter()
        .map(|g| g.case_with(&g.accumulate()))
        .collect();
    verify(program(TILE_SHAPE, Entry::Accumulate), &cases);
    for shape in [(3, 7, 2), (1, 1, 1)] {
        let cases: Vec<Case> = shape_cases()
            .iter()
            .filter(|g| (g.m, g.k, g.n) == shape)
            .map(Gemm::case)
            .collect();
        verify(program(shape, Entry::PerChannel), &cases);
    }
}

/// `recant run` of `program` from the case's start with round trips and
/// `extra` flags ends on both engines with the case's end store.
fn check_run(program: &Program, (before, after): &Case, extra: &[&str], at: &str) {
    let after = format!("{:?}", program.store(after));
    let mut flags = vec!["--round-trip"];
    flags.extend(extra);
    let result = program.run(before, &flags);
    assert_eq!(result.code, Exit::Ok, "{at}: {}", result.err);
    for engine in ["mir", "emu"] {
        let line = format!("{engine}: {after}");
        assert!(result.out.lines().any(|l| l == line), "{at}, {engine}");
    }
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{at}");
    assert!(result.out.contains("engines: match"), "{at}");
}

/// Every instance of each entry point and every lane of the rounding
/// shift, the multiplier and `requantize` as run lines, the multiplier and
/// `requantize` also on both edges of the overflow test for each left shift
/// from 0 to 31; then seeded
/// `GemmInput::random` instances with `K = 64` (with and without ReLU, zero
/// and nonzero weight zero points) through `recant run`. All without and
/// with `--opt`.
#[test]
#[ignore = "tier2"]
fn tier2_stdlib_qgemm_matches_recant_workloads_with_and_without_opt() {
    let _budget = recant_meter_budgets::budget!();
    every_gemm_run_line();
    verify(rdbp_program(), &lane_cases(&rdbp_lanes()));
    verify(mbqm_program(), &lane_cases(&mbqm_lanes()));
    verify(requantize_program(), &lane_cases(&requantize_lanes()));
    verify(mbqm_program(), &lane_cases(&mbqm_edge_lanes()));
    verify(requantize_program(), &lane_cases(&requantize_edge_lanes()));
    let program = program((4, 64, 4), Entry::PerChannel);
    let draws = [(0, true), (3, false), (-9, true), (1, false)];
    for (&(zw, relu), seed) in draws.iter().zip(2299..) {
        let g = Gemm::from_input(&GemmInput::random(seed, 64, zw, relu));
        for opt in [None, Some("--opt")] {
            let at = format!("seed {seed} {opt:?}");
            check_run(&program, &g.case(), opt.as_slice(), &at);
        }
    }
}

/// `case` with the word `word` at `(array, index)` of both stores.
fn with_word(case: &Case, array: usize, index: usize, word: u32) -> Case {
    let (mut before, mut after) = case.clone();
    before[array][index] = word;
    after[array][index] = word;
    (before, after)
}

/// Both directions stop with SAssert on both engines.
fn stops_both_ways(program: &Program, (before, after): &Case) {
    program.stops(before, &[], "SAssert");
    program.stops(after, &["--backward"], "SAssert");
}

/// Both directions of `qgemm` stop on R-MIR with SAssert in a domain check
/// that `qgemm` calls itself, before its sums, and every array of the store
/// at the stop is the array it started with.
fn stops_before_a_word_changes(program: &Program, (before, after): &Case) {
    for (start, extra) in [(before, None), (after, Some("--backward"))] {
        let store = csv(&program.store(start));
        let mut args = vec!["run", program.path(), "--store", &store, "--engine", "mir"];
        args.extend(&LIMITS[..4]);
        args.extend(["--trace", "--trace-limit", "1"]);
        args.extend(extra);
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("stop SAssert"), "{result:?}");
        let backtrace: Vec<&str> = result
            .out
            .lines()
            .skip_while(|l| *l != "backtrace:")
            .skip(1)
            .take_while(|l| l.starts_with("  "))
            .collect();
        let at = backtrace.last().expect("a backtrace").trim_start();
        assert!(
            at.starts_with("lib::qgemm_check_") && at.contains(" depth=2 "),
            "{backtrace:?}"
        );
        assert!(backtrace[1].trim_start().starts_with("lib::qgemm__"));
        let stop = result
            .out
            .lines()
            .find_map(|l| l.strip_prefix("store_at_stop ["))
            .expect("a store at the stop");
        let store = stop.split(']').next().unwrap_or_default();
        let set: Vec<&str> = store.split(", ").take_while(|w| *w != "None").collect();
        let arrays = program.arrays(&format!("mir: [{}]", set.join(", ")));
        assert_eq!(&arrays, start, "{extra:?}");
    }
}

/// The tile's case with one contract broken: first those the reference
/// can express, on which it panics (a shift of 32 or -32, a left shift
/// that overflows `i32`, `act_min > act_max` and an accumulator past
/// `i32::MAX`), then an int8 word outside `-128..=127` in A, W, a zero
/// point or a limit.
fn tile_stops() -> Vec<Case> {
    let tile = Gemm::from_input(&GemmInput::tile());
    let good = tile.case();
    let mut bad: Vec<Case> = Vec::new();
    for (j, shift) in [(1, 32), (2, -32), (0, 31)] {
        let mut g = tile.clone();
        g.requant[j].shift = shift;
        assert!(g.panics(), "{g:?}");
        bad.push(with_word(&good, 4, j, shift as u32));
    }
    let mut g = tile.clone();
    g.act = Activation { min: 10, max: 9 };
    assert!(g.panics(), "{g:?}");
    bad.push(with_word(&with_word(&good, 5, 3, 10), 5, 4, 9));
    let mut g = tile.clone();
    g.bias[0] = i32::MAX;
    assert!(g.panics(), "{g:?}");
    bad.push(with_word(&good, 2, 0, i32::MAX as u32));
    for (array, index, word) in [
        (0, 0, 128),
        (0, 63, -129),
        (1, 5, 200),
        (1, 63, i32::MIN),
        (5, 0, 128),
        (5, 1, -129),
        (5, 2, 300),
        (5, 3, -129),
        (5, 4, 128),
    ] {
        bad.push(with_word(&good, array, index, word as u32));
    }
    bad
}

/// A shift of 32 and `act_min > act_max` stop `qgemm` with SAssert in
/// both directions; the tile test runs the tile both ways, and Tier 2 runs
/// every contract, the accumulator past `i32::MAX` among them.
#[test]
fn stdlib_qgemm_stops_on_a_contract_in_both_directions() {
    let program = program(TILE_SHAPE, Entry::PerChannel);
    let bad = tile_stops();
    for i in [0, 3] {
        stops_both_ways(&program, &bad[i]);
    }
}

/// The words one past the overflow edge at left shifts 1, 2, 16, 30 and
/// 31, `i32::MIN` and `i32::MAX` at left shifts 1 and 31, and shifts of 32
/// and -32, as `(x, shift)`.
fn shift_stops() -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for l in [1, 2, 16, 30, 31] {
        out.push(((i32::MAX >> l) + 1, l));
        out.push(((i32::MIN >> l) - 1, l));
    }
    for l in [1, 31] {
        out.extend([(i32::MIN, l), (i32::MAX, l)]);
    }
    out.extend([(i32::MIN, 32), (i32::MAX, 32), (0, 32), (i32::MAX, -32)]);
    out
}

/// Each contract stop of the reference stops `qgemm` (the domain checks
/// before a word changes), `qgemm_rdbp` (an exponent of 32 or -1),
/// `qgemm_mbqm` (left shifts that overflow, among them each of
/// `shift_stops`, and shifts of 32 and -32) and `qgemm_requantize` (an
/// overflow at the largest left shift, `i32::MAX` there, `i32::MIN` at a
/// left shift of 1, shifts of 32 and -32) with SAssert in both directions
/// on both engines, and the reference panics on each one it can express.
#[test]
#[ignore = "tier2"]
fn tier2_stdlib_qgemm_stops_on_every_contract_in_both_directions() {
    let _budget = recant_meter_budgets::budget!();
    let program = program(TILE_SHAPE, Entry::PerChannel);
    let stops = tile_stops();
    for case in &stops {
        stops_both_ways(&program, case);
    }
    for i in [0, 1, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13] {
        stops_before_a_word_changes(&program, &stops[i]);
    }
    let rdbp = rdbp_program();
    let base = lane_cases(&rdbp_lanes()).remove(0);
    for e in [32, -1] {
        assert!(catch_unwind(|| quant::rounding_divide_by_pot(1, e)).is_err());
        stops_both_ways(&rdbp, &with_word(&base, 1, 7, e as u32));
    }
    let mbqm = mbqm_program();
    let base = lane_cases(&mbqm_lanes()).remove(0);
    let mut cases = vec![(2, 31), (1 << 20, 12), (1, 32), (1, -32)];
    cases.extend(shift_stops());
    for (x, s) in cases {
        assert!(catch_unwind(|| quant::multiply_by_quantized_multiplier(x, 1 << 30, s)).is_err());
        let b = with_word(&with_word(&base, 0, 9, x as u32), 2, 9, s as u32);
        stops_both_ways(&mbqm, &b);
    }
    let requantize = requantize_program();
    let base = lane_cases(&requantize_lanes()).remove(0);
    for (x, shift) in [
        (1, 31),
        (i32::MAX, 31),
        (i32::MIN, 1),
        (0, 32),
        (i32::MAX, -32),
    ] {
        let rq = Requant {
            multiplier: 1 << 30,
            shift,
        };
        assert!(catch_unwind(|| quant::requantize(x, rq, 0, Activation::NONE)).is_err());
        let b = with_word(&with_word(&base, 0, 9, x as u32), 2, 9, shift as u32);
        stops_both_ways(&requantize, &b);
    }
}

/// An `i32` as a Recant constant (`i32::MIN` has no negative literal).
fn lit(v: i32) -> String {
    if v == i32::MIN {
        "i32::MIN".to_owned()
    } else {
        v.to_string()
    }
}

/// The comma-separated constants of `v`.
fn args(v: &[i32]) -> String {
    v.iter().map(|&x| lit(x)).collect::<Vec<_>>().join(", ")
}

/// `v` as a Recant array constant.
fn list(v: &[i32]) -> String {
    format!("[{}]", args(v))
}

/// The const assert that `lib::qgemm_<name>_ref` of the lane's inputs is
/// its expected word.
fn lane_assert(name: &str, (x, v): &Lane) -> String {
    format!(
        "const assert lib::qgemm_{name}_ref({}) == {}\n",
        args(x),
        lit(*v)
    )
}

/// The const assert that `lib::qgemm_ref` of `g` is its reference output.
fn gemm_assert(g: &Gemm) -> String {
    let ints = |v: &[i8]| list(&v.iter().map(|&b| i32::from(b)).collect::<Vec<_>>());
    let (mu, sh) = g.mults();
    format!(
        "const assert lib::qgemm_ref::<{}, {}, {}>({}, {}, {}, {}, {}, {}) == {}\n",
        g.m,
        g.k,
        g.n,
        ints(&g.a),
        ints(&g.w),
        list(&g.bias),
        list(&mu),
        list(&sh),
        list(&g.params()),
        ints(&g.expect())
    )
}

/// Every lane and instance above as a const assert on the module's const
/// references, with the inputs of the module's own const asserts.
#[test]
fn stdlib_qgemm_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/qgemm.rc\" as lib\n".to_owned();
    let mut rdbp = rdbp_lanes();
    rdbp.extend(
        [(5, 1), (-5, 1), (-4, 1)].map(|(x, e)| (vec![x, e], quant::rounding_divide_by_pot(x, e))),
    );
    let mut requantize = requantize_lanes();
    let rq = Requant {
        multiplier: 1 << 30,
        shift: -3,
    };
    requantize.push(requantize_lane(1000, rq, 10, Activation::relu(10)));
    let rq = Requant { shift: 0, ..rq };
    requantize.push(requantize_lane(-100_000, rq, 0, Activation::NONE));
    for (name, lanes) in [
        ("srdhm", srdhm_lanes()),
        ("rdbp", rdbp),
        ("mbqm", mbqm_lanes()),
        ("requantize", requantize),
    ] {
        for lane in &lanes {
            source += &lane_assert(name, lane);
        }
    }
    let mut gemms = tile_cases();
    gemms.extend(shape_cases());
    gemms.push(Gemm {
        m: 1,
        k: 2,
        n: 1,
        a: vec![3, -4],
        w: vec![2, 5],
        za: 1,
        zw: 0,
        bias: vec![7],
        requant: vec![Requant {
            multiplier: 1 << 30,
            shift: 0,
        }],
        zout: 0,
        act: Activation::NONE,
    });
    for g in &gemms {
        source += &gemm_assert(g);
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-qgemm-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_qgemm_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("qgemm.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let source = std::fs::read_to_string(&path).unwrap();
    assert!(!source.contains("fn main") && !source.contains("// run:"));
    let procedures = erased(every_entry_program().path());
    for name in [
        "qgemm_check_i8",
        "qgemm_check_params",
        "qgemm_check_shift",
        "qgemm_check_shifts",
        "qgemm_srdhm",
        "qgemm_rdbp",
        "qgemm_mbqm",
        "qgemm_requantize",
        "qgemm_accumulate",
        "qgemm_sums",
        "qgemm_per_tensor",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
