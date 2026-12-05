//! The `#44` Stdlib v0 batch 2 kernels (#918) of spec/lang/examples/scoped:
//! `iir_biquad_q14.rc`, `chacha20_block.rc`, `q16_sat.rc` and `bitonic8.rc`,
//! against `recant_workloads` bit for bit. Every input runs forward on the
//! R-MIR interpreter and on the PISA-T emulator (the backend's program on
//! `recant-emu`) to the same result, and backward from that result on both
//! back to the exact start store; a sample also runs through the `recant`
//! binary, and through core.bend's own `exec` in Bend 2 (opt-in, like every
//! Bend test).

use crate::support::{csv, example, recant};
use recant_ast::runs::{Outcome, outcome};
use recant_backend::exec::Outcome as Emu;
use recant_backend::{Compiled, compile_mem};
use recant_cli::exit::Exit;
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::interp::run as interp;
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};
use recant_workloads::{chacha20, iir, q16};

/// One kernel: its lowered module, the backend's program for its data
/// memory, and the fuel and budget its R-MIR runs need.
pub(crate) struct Kernel {
    file: &'static str,
    module: Module,
    emu: Compiled,
    fuel: u32,
    budget: u32,
}

impl Kernel {
    /// `scoped/FILE`, compiled for `msize` data words.
    pub(crate) fn new(file: &'static str, msize: u32, fuel: u32, budget: u32) -> Kernel {
        Kernel::of(
            file,
            &example(&format!("scoped/{file}")),
            msize,
            fuel,
            budget,
        )
    }

    /// The program `src`, named `file`, compiled for `msize` data words.
    pub(crate) fn of(file: &'static str, src: &str, msize: u32, fuel: u32, budget: u32) -> Kernel {
        let prog = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
        let module = lower(&prog).unwrap_or_else(|d| panic!("{file}: {d:?}"));
        let c = wf::check(&module).unwrap_or_else(|e| panic!("{file}: {e:?}"));
        let emu = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{file}: {e}"));
        Kernel {
            file,
            module,
            emu,
            fuel,
            budget,
        }
    }

    /// The store's variables (slots included) before the data memory.
    pub(crate) fn vars(&self) -> usize {
        self.module.vars.len()
    }

    /// R-MIR from `store` in `dir`.
    pub(crate) fn mir(&self, dir: Dir, store: &[u32]) -> Result<Vec<u32>, String> {
        let c = wf::check(&self.module).expect("checked in new");
        interp(&c, dir, self.fuel, self.budget, store).map_err(|s| s.name().to_string())
    }

    /// The emulator from `store` in `dir`.
    pub(crate) fn emu(&self, dir: EmuDir, store: &[u32]) -> Result<Vec<u32>, String> {
        match self.emu.run(self.emu.load(store, dir), DEFAULT_STEPS) {
            Emu::Done(ws) => Ok(ws),
            Emu::Assert(_) => Err("SAssert".into()),
            _ => Err("another emulator stop".into()),
        }
    }

    /// Forward from `start` on both engines to one result; backward from
    /// it on both to `start` again. The result.
    pub(crate) fn both_ways(&self, start: &[u32]) -> Vec<u32> {
        let name = format!("{} {start:x?}", self.file);
        let end = self
            .mir(Dir::Forward, start)
            .unwrap_or_else(|s| panic!("{name}: mir {s}"));
        let emu = self.emu(EmuDir::Forward, start);
        assert_eq!(emu.as_ref(), Ok(&end), "{name}: emu forward");
        let back = self.mir(Dir::Backward, &end);
        assert_eq!(back.as_deref(), Ok(start), "{name}: mir backward");
        let back = self.emu(EmuDir::Backward, &end);
        assert_eq!(back.as_deref(), Ok(start), "{name}: emu backward");
        end
    }
}

/// A small deterministic generator (64-bit LCG, high word out) for
/// reproducible operands beyond the hand-picked corners.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
}

// ---------------------------------------------------------------- Q16.16

/// `q16_sat.rc`'s outputs for `q16`'s result `r` of the exact value
/// `exact`: `(v, 0)` for `Ok(v)`, and on `Err(Overflow)` the saturated
/// word toward the exact result's sign with flag 1.
fn sat(r: Result<i32, q16::Q16Error>, exact: i128) -> [u32; 2] {
    match r {
        Ok(v) => [v as u32, 0],
        Err(q16::Q16Error::Overflow) if exact < 0 => [i32::MIN as u32, 1],
        Err(q16::Q16Error::Overflow) => [i32::MAX as u32, 1],
        Err(e) => panic!("q16 add/sub/mul gave {e}"),
    }
}

/// The corner operands: zero, ±1 LSB, ±1.0, ±0.5, the i32 extremes and
/// their neighbours, and the products that sit on each rounding boundary
/// (0x7FFF8000 · 0x10001 rounds past i32::MAX; -21004288 · 6700417 is
/// -2^47 - 2^15, which rounds up to exactly i32::MIN).
const Q16_CORNERS: [i32; 18] = [
    0,
    1,
    -1,
    0x1_0000,
    -0x1_0000,
    0x8000,
    -0x8000,
    i32::MAX,
    i32::MIN,
    i32::MAX - 1,
    i32::MIN + 1,
    0x7FFF_8000,
    0x1_0001,
    -21_004_288,
    6_700_417,
    0x00B5_04F3,
    -0x00B5_04F3,
    0x0100_0000,
];

#[test]
fn q16_sat_matches_q16_add_sub_mul_with_saturation_corners() {
    let k = Kernel::new("q16_sat.rc", 0, 4, 0);
    assert_eq!(k.vars(), 11, "x, y, three Sat pairs, three slots");
    let mut pairs: Vec<(i32, i32)> = Q16_CORNERS
        .iter()
        .flat_map(|&a| Q16_CORNERS.iter().map(move |&b| (a, b)))
        .collect();
    let mut g = Lcg(918);
    pairs.extend((0..256).map(|i| {
        // half full-range, half within ±8.0 so most products stay in range
        let (a, b) = (g.next() as i32, g.next() as i32);
        match i % 2 {
            0 => (a, b),
            _ => (a >> 12, b >> 12),
        }
    }));
    // products a·b within a few LSB of ±(2^47 ± 2^15), where the rounded
    // result leaves the i32 range, on all four sign combinations
    for _ in 0..64 {
        let a = (g.next() >> 1 | 0x1_0000) as i64;
        for edge in [(1i64 << 47) - (1 << 15), (1 << 47) + (1 << 15)] {
            for d in -2..=2 {
                let b = edge / a + d;
                for (sa, sb) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                    if let (Ok(x), Ok(y)) = (i32::try_from(sa * a), i32::try_from(sb * b)) {
                        pairs.push((x, y));
                    }
                }
            }
        }
    }
    let (mut ovf, mut fits) = (0, 0);
    for (a, b) in pairs {
        let (wa, wb) = (i128::from(a), i128::from(b));
        let want = [
            sat(q16::add(a, b), wa + wb),
            sat(q16::sub(a, b), wa - wb),
            sat(q16::mul(a, b), wa * wb),
        ];
        let mut start = vec![0; 11];
        (start[0], start[1]) = (a as u32, b as u32);
        let end = k.both_ways(&start);
        let got = [[end[2], end[3]], [end[4], end[5]], [end[6], end[7]]];
        assert_eq!(got, want, "q16 add/sub/mul of {a:#x}, {b:#x}");
        assert_eq!(&end[..2], &start[..2], "inputs kept");
        assert_eq!(&end[8..], &[0, 0, 0], "slots clean");
        for [_, f] in want {
            ovf += f;
            fits += 1 - f;
        }
    }
    assert!(ovf > 100 && fits > 100, "{ovf} saturated, {fits} exact");
}

// ---------------------------------------------------------------- ChaCha20

/// RFC 8439 section 2.3.2: the key 00:01:..:1f, counter 1, nonce
/// 00:00:00:09:00:00:00:4a:00:00:00:00, and the block it states.
const RFC_KEY_COUNTER_NONCE: ([u8; 32], u32, [u8; 12]) = (
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31,
    ],
    1,
    [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0],
);
const RFC_BLOCK: [u32; 16] = [
    0xe4e7f110, 0x15593bd1, 0x1fdd0f50, 0xc47120a3, 0xc7f4d1c7, 0x0368c033, 0x9aaa2204, 0x4e6cd4c3,
    0x466482d2, 0x09aa9f07, 0x05d7c214, 0xa2028bd9, 0xd19c12b5, 0xb94e16de, 0xe883d0cb, 0x4e3c50a2,
];

/// `chacha20_block.rc`'s start store: key, counter, nonce, a zero block,
/// a zero slot.
fn chacha_start(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> Vec<u32> {
    let le = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("4 bytes"));
    let mut s: Vec<u32> = key.chunks(4).map(le).collect();
    s.push(counter);
    s.extend(nonce.chunks(4).map(le));
    s.resize(29, 0);
    s
}

#[test]
fn chacha20_block_matches_block_words_and_the_rfc_8439_vector() {
    let k = Kernel::new("chacha20_block.rc", 0, 4, 9);
    assert_eq!(k.vars(), 29, "key, counter, nonce, block, slot");
    let (key, counter, nonce) = RFC_KEY_COUNTER_NONCE;
    assert_eq!(chacha20::block_words(&key, counter, &nonce), RFC_BLOCK);
    let mut cases = vec![(key, counter, nonce), ([0; 32], 0, [0; 12])];
    let mut g = Lcg(8439);
    for counter in [0, 1, 0x7FFF_FFFF, 0xFFFF_FFFF, g.next(), g.next()] {
        let mut key = [0u8; 32];
        let mut nonce = [0u8; 12];
        key.iter_mut()
            .chain(&mut nonce)
            .for_each(|b| *b = g.next() as u8);
        cases.push((key, counter, nonce));
    }
    cases.push(([0xFF; 32], 0xFFFF_FFFF, [0xFF; 12]));
    for (key, counter, nonce) in cases {
        let start = chacha_start(&key, counter, &nonce);
        let end = k.both_ways(&start);
        let want = chacha20::block_words(&key, counter, &nonce);
        assert_eq!(
            &end[12..28],
            &want,
            "block of {key:x?} {counter:#x} {nonce:x?}"
        );
        assert_eq!((&end[..12], end[28]), (&start[..12], 0), "inputs and slot");
    }
}

// ---------------------------------------------------------------- Q14 IIR

/// `iir_biquad_q14.rc`: 5 coefficients and 9 slots, then xs[6] and ys[6].
const IIR_VARS: usize = 14;

/// Four samples through the kernel from the section state `x_prev`,
/// `y_prev` (x[-2], x[-1] and y[-2], y[-1]); the four outputs.
fn iir_block(
    k: &Kernel,
    s: &iir::BiquadQ14,
    x_prev: [i16; 2],
    y_prev: [i16; 2],
    x: [i16; 4],
) -> [i16; 4] {
    let w = |v: i16| i32::from(v) as u32;
    let mut start: Vec<u32> = [s.b[0], s.b[1], s.b[2], s.a1, s.a2].map(w).to_vec();
    start.resize(IIR_VARS, 0);
    start.extend(x_prev.iter().chain(&x).map(|&v| w(v)));
    start.extend(y_prev.map(w));
    start.extend([0; 4]);
    let end = k.both_ways(&start);
    assert_eq!(
        &end[..IIR_VARS + 8],
        &start[..IIR_VARS + 8],
        "coefficients, slots, xs, state kept"
    );
    std::array::from_fn(|i| {
        let y = end[IIR_VARS + 8 + i];
        assert_eq!(y, w(y as i16), "output {i} is a sign-extended i16: {y:#x}");
        y as i16
    })
}

/// Eight samples as two blocks of four (the second block starts from the
/// first block's last two inputs and outputs) against `filter_q14`, which
/// is `CascadeQ14::push` from rest, sample by sample.
fn iir_stream(k: &Kernel, s: iir::BiquadQ14, x: [i16; 8]) {
    let want = iir::filter_q14(&[s], &x);
    let first = iir_block(k, &s, [0, 0], [0, 0], [x[0], x[1], x[2], x[3]]);
    let second = iir_block(
        k,
        &s,
        [x[2], x[3]],
        [first[2], first[3]],
        [x[4], x[5], x[6], x[7]],
    );
    let got: Vec<i16> = first.into_iter().chain(second).collect();
    assert_eq!(got, want, "{s:?} on {x:?}");
}

#[test]
fn iir_biquad_q14_matches_cascade_push_with_saturation_corners() {
    let k = Kernel::new("iir_biquad_q14.rc", 12, 5, 3);
    assert_eq!(k.vars(), IIR_VARS);
    let q = |b0, b1, b2, a1, a2| iir::BiquadQ14 {
        b: [b0, b1, b2],
        a1,
        a2,
    };
    // a resonant low-pass (b = 0.5, 1, 0.5; a1 = -1.8, a2 = 0.4) and its
    // impulse, step and alternating responses
    let lp = q(0x2000, 0x4000, 0x2000, -29_491, 0x199A);
    let (hi, lo) = (i16::MAX, i16::MIN);
    for x in [
        [1000, 0, 0, 0, 0, 0, 0, 0],
        [8000; 8],
        [hi, lo, hi, lo, hi, lo, hi, lo],
        [-1, 1, -1, 1, 0, 0, 0, 0],
    ] {
        iir_stream(&k, lp, x);
    }
    // the identity (b0 = 1.0) passes every extreme sample through
    iir_stream(&k, q(0x4000, 0, 0, 0, 0), [hi, lo, 0, -1, 1, hi, lo, 0]);
    // every coefficient at an i16 extreme (32 sections), on extreme inputs:
    // the accumulator passes ±2^32, both saturation sides, and rounding ties
    let mut ys = 0usize;
    for m in 0..32u32 {
        let c = |i: u32| if m >> i & 1 == 1 { hi } else { lo };
        let s = q(c(0), c(1), c(2), c(3), c(4));
        for x in [
            [hi; 8],
            [lo; 8],
            [hi, hi, lo, lo, hi, hi, lo, lo],
            [0, hi, 0, lo, 1, -1, 0x2000, -0x2000],
        ] {
            iir_stream(&k, s, x);
            ys += iir::filter_q14(&[s], &x)
                .iter()
                .filter(|&&y| y == hi || y == lo)
                .count();
        }
    }
    assert!(ys > 500, "saturated outputs exercised: {ys}");
    let mut g = Lcg(14);
    for _ in 0..16 {
        let s = q(
            g.next() as i16,
            g.next() as i16,
            g.next() as i16,
            g.next() as i16,
            g.next() as i16,
        );
        iir_stream(&k, s, std::array::from_fn(|_| g.next() as i16));
    }
}

// ---------------------------------------------------------------- bitonic

#[test]
fn bitonic8_sorts_all_256_zero_one_inputs_and_signed_corners() {
    let k = Kernel::new("bitonic8.rc", 0, 4, 0);
    assert_eq!(k.vars(), 9, "eight lanes and hist");
    // the network as the kernel's header states it, each pair (first,
    // second) leaving the smaller word first, and its swap record: hist
    // rotated left once per stage, bit 0 set when the stage swapped
    const NET: [(usize, usize); 24] = [
        (0, 1),
        (3, 2),
        (4, 5),
        (7, 6),
        (0, 2),
        (1, 3),
        (6, 4),
        (7, 5),
        (0, 1),
        (2, 3),
        (5, 4),
        (7, 6),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
    ];
    let model = |lanes: [u32; 8]| {
        let (mut w, mut hist) = (lanes.map(|v| v as i32), 0u32);
        for (a, b) in NET {
            hist <<= 1;
            if w[b] < w[a] {
                w.swap(a, b);
                hist |= 1;
            }
        }
        (w, hist)
    };
    let check = |lanes: [u32; 8]| {
        let mut start = lanes.to_vec();
        start.push(0);
        let end = k.both_ways(&start);
        let mut want = lanes.map(|w| w as i32);
        want.sort_unstable();
        let got: Vec<i32> = end[..8].iter().map(|&w| w as i32).collect();
        assert_eq!(got, want, "sorted as i32: {lanes:x?}");
        let (lanes_model, hist) = model(lanes);
        assert_eq!(lanes_model.to_vec(), want, "the model network sorts");
        assert_eq!(end[8], hist, "swap record of {lanes:x?}");
        end[8]
    };
    // Knuth's zero-one principle: a comparator network that sorts every
    // 0/1 input sorts every input
    let mut histories = std::collections::BTreeSet::new();
    for n in 0..256u32 {
        histories.insert(check(std::array::from_fn(|i| n >> i & 1)));
    }
    assert!(
        histories.len() > 100,
        "distinct swap records: {}",
        histories.len()
    );
    let corners = [
        0,
        1,
        0x7FFF_FFFF,
        0x8000_0000,
        0x8000_0001,
        0xFFFF_FFFF,
        0xFFFF_FFFE,
        0x7FFF_FFFE,
    ];
    check(corners);
    let mut rev = corners;
    rev.reverse();
    check(rev);
    check([0x8000_0000; 8]);
    check([5, 5, 0xFFFF_FFFF, 5, 0xFFFF_FFFF, 0, 0, 5]);
    let mut g = Lcg(8);
    for _ in 0..64 {
        check(std::array::from_fn(|_| g.next()));
    }
}

// ---------------------------------------------------------------- binary

/// One input of each kernel through `recant run`, forward and backward, on
/// both engines: the binary gives what the libraries give.
#[test]
fn each_kernel_runs_through_the_binary_both_ways_on_both_engines() {
    let (key, counter, nonce) = RFC_KEY_COUNTER_NONCE;
    let mut iir_start = vec![0x2000, 0x4000, 0x2000, (-29_491i32) as u32, 0x199A];
    iir_start.resize(IIR_VARS, 0);
    iir_start.extend([0, 0, 1000, 2000, (-1000i32) as u32, 0, 0, 0, 0, 0, 0, 0]);
    let cases: [(&str, Vec<u32>, usize, &[&str]); 4] = [
        (
            "q16_sat.rc",
            vec![i32::MIN as u32, 0x7FFF_8000, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            11,
            &[],
        ),
        (
            "chacha20_block.rc",
            chacha_start(&key, counter, &nonce),
            29,
            &["--budget", "9"],
        ),
        (
            "iir_biquad_q14.rc",
            iir_start,
            IIR_VARS,
            &["--fuel", "5", "--budget", "3"],
        ),
        (
            "bitonic8.rc",
            vec![7, 0xFFFF_FFFF, 3, 0x8000_0000, 0, 9, 1, 2, 0],
            9,
            &[],
        ),
    ];
    for (file, start, vars, mir) in cases {
        let path = crate::support::examples_dir().join("scoped").join(file);
        let p = path.to_str().expect("UTF-8 path");
        let store = |ws: &[u32]| match ws.len() > vars {
            true => format!("{} m {}", csv(&ws[..vars]), csv(&ws[vars..])),
            false => csv(ws),
        };
        let go = |ws: &[u32], flags: &[&str]| {
            let s = store(ws);
            let args = [&["run", p, "--store", &s][..], flags].concat();
            let r = recant(&args);
            assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
            match outcome(&r.out) {
                Ok(Outcome::Ok(ws)) => ws,
                other => panic!("{args:?}: {other:?}"),
            }
        };
        let end = go(&start, mir);
        assert_eq!(go(&start, &["--engine", "emu"]), end, "{file}: emu");
        assert_ne!(end, start, "{file}: the kernel does something");
        assert_eq!(
            go(&end, &[mir, &["--backward"]].concat()),
            start,
            "{file}: mir back"
        );
        assert_eq!(
            go(&end, &["--engine", "emu", "--backward"]),
            start,
            "{file}: emu back"
        );
    }
}

// ---------------------------------------------------------------- core.bend

/// The same kernels on core.bend's own `exec` (Bend 2): each start runs
/// forward and then its inverse, which must give the start back; the
/// forward result is the workloads' (checked by the R-MIR engine, which the
/// tests above hold to `recant_workloads`).
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn stdlib_kernels_hold_on_core_bend_forward_and_backward() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    let mut execs = Vec::new();
    let mut add = |k: &Kernel, start: Vec<u32>| {
        let src = example(&format!("scoped/{}", k.file));
        let t =
            recant_ast::lower::lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
        let want = k.both_ways(&start);
        execs.push((
            k.file,
            want,
            Exec {
                procs: t.procs,
                prog: t.prog,
                inverse: false,
                and_back: true,
                fuel: k.fuel,
                budget: k.budget,
                start,
                vars: t.vars,
            },
        ));
    };
    let q16k = Kernel::new("q16_sat.rc", 0, 4, 0);
    for (i, &a) in Q16_CORNERS.iter().enumerate() {
        let b = Q16_CORNERS[(i * 7 + 3) % Q16_CORNERS.len()];
        add(&q16k, vec![a as u32, b as u32, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    let cha = Kernel::new("chacha20_block.rc", 0, 4, 9);
    let (key, counter, nonce) = RFC_KEY_COUNTER_NONCE;
    add(&cha, chacha_start(&key, counter, &nonce));
    let iirk = Kernel::new("iir_biquad_q14.rc", 12, 5, 3);
    for (c, x) in [
        (
            [0x2000, 0x4000, 0x2000, -29_491, 0x199A],
            [1000, 2000, -1000, 0],
        ),
        (
            [i16::MAX, i16::MAX, i16::MAX, i16::MIN, i16::MIN],
            [i16::MAX, i16::MAX, i16::MIN, i16::MIN],
        ),
        ([i16::MIN; 5], [i16::MIN; 4]),
    ] {
        let mut s: Vec<u32> = c.map(|v: i16| i32::from(v) as u32).to_vec();
        s.resize(IIR_VARS + 2, 0);
        s.extend(x.map(|v| i32::from(v) as u32));
        s.resize(IIR_VARS + 12, 0);
        add(&iirk, s);
    }
    let bit = Kernel::new("bitonic8.rc", 0, 4, 0);
    for n in 0..256u32 {
        let mut s: Vec<u32> = (0..8).map(|i| n >> i & 1).collect();
        s.push(0);
        add(&bit, s);
    }
    add(&bit, vec![7, 0xFFFF_FFFF, 3, 0x8000_0000, 0, 9, 1, 2, 0]);
    let root = crate::support::examples_dir().join("../../..");
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    let runs: Vec<Exec> = execs.iter().map(|(_, _, x)| x.clone()).collect();
    let got = exec_all(&core, &runs, "recant-cli-stdlib-bend").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got.len(), execs.len());
    for ((file, want, x), got) in execs.iter().zip(&got) {
        let name = format!("{file} {:x?}", x.start);
        assert_eq!(
            got[0],
            Outcome::Ok(want.clone()),
            "{name}: core.bend forward"
        );
        assert_eq!(
            got[1],
            Outcome::Ok(x.start.clone()),
            "{name}: core.bend inverse"
        );
    }
}
