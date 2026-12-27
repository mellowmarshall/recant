//! `spec/apps/beamformer.rc` (#2176), the multi-channel acoustic
//! beamformer, on the real `recant` binary. Each frame's packet is compared
//! bit for bit with a Rust reference built from `recant_workloads`
//! (`beamform::beams` on the app's steering table `steering(4, 4)`, `powers`
//! and `peak`, and `aead::seal`, the RFC 8439 AEAD_CHACHA20_POLY1305, with
//! the frame number XORed into nonce word 2) on R-MIR and PISA-T: the frame
//! of `spec/apps/README.md`, a plane wave at each end beam and at broadside,
//! two equal plane waves at the delays -1 and 1 (a tie of beams 3 and 5, so
//! the peak is 3), a full-range random frame, zero input (all powers equal,
//! peak 0), full scale of each sign (at -32768 each beam sum and the
//! broadside power are at their bounds `2^17` and `2^39`), the last one
//! under a random key at the last frame number. Only the random frame also
//! runs with `--opt`. A receiver that calls `std/aead.rc` `aead_open` opens
//! the packets of the first and the last frame on both engines, and refuses
//! each packet with one ciphertext bit or one tag bit changed. One frame
//! takes about 1.7
//! million PISA-T steps, more than the one million of `recant test`, so the
//! frames run in Tier 2 through `recant run --steps`. Tier 1 checks format,
//! lint, docs, the `#[budget]` limits (each refused one below), the erased
//! bits and I/O crossings of every procedure, and the stop on a sample word
//! of the first or the last window that is not a sign-extended Q15 value.

use crate::stdlib_fips::erased;
#[cfg(feature = "opt-in")]
use crate::stdlib_fips::{Program, named};
#[cfg(feature = "opt-in")]
use crate::support::csv;
use crate::support::root;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use recant_workloads::{aead, beamform};

const M: usize = 4;
const N: usize = 32;
#[cfg(feature = "opt-in")]
const B: usize = 9;
#[cfg(feature = "opt-in")]
const REC: usize = 5 + 2 * B;
#[cfg(feature = "opt-in")]
const REC_TAG: u32 = 0x0001_4920;
const LIMITS: [&str; 6] = [
    "--steps", "10000000", "--fuel", "10000000", "--budget", "10000000",
];

#[cfg(feature = "opt-in")]
struct Frame {
    x: Vec<Vec<i16>>,
    key: [u32; 8],
    link: [u32; 3],
    seq: u32,
    peak: Option<usize>,
}

fn app() -> String {
    let path = root().join("spec/apps/beamformer.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

#[cfg(feature = "opt-in")]
fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[cfg(feature = "opt-in")]
fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
        .collect()
}

#[cfg(feature = "opt-in")]
struct Lcg(u64);

#[cfg(feature = "opt-in")]
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
}

/// The windows of a source `src` that reaches sensor `k` `k s` samples
/// after sensor 0, from `src[pad]` at sensor 0, `pad = (M - 1) |s|`.
#[cfg(feature = "opt-in")]
fn wave(src: &[i16], s: isize) -> Vec<Vec<i16>> {
    let pad = (M - 1) as isize * s.abs();
    (0..M as isize)
        .map(|k| {
            (0..N as isize)
                .map(|t| src[(pad - k * s + t) as usize])
                .collect()
        })
        .collect()
}

/// Noise at a quarter of full scale from `seed`, long enough for any delay.
#[cfg(feature = "opt-in")]
fn noise(seed: u64) -> Vec<i16> {
    let mut g = Lcg(seed);
    (0..2 * N).map(|_| (g.next() as i16) >> 2).collect()
}

/// The frame of `spec/apps/README.md`: hashed noise at a quarter of full
/// scale with the delay 2, so the peak is beam 6.
#[cfg(feature = "opt-in")]
fn readme() -> Vec<Vec<i16>> {
    let src: Vec<i16> = (0..48u64)
        .map(|n| ((((n * 2_654_435_761) >> 8) & 0xFFFF) as i32 - 32768) >> 2)
        .map(|v| v as i16)
        .collect();
    wave(&src, 2)
}

/// A wave at the delay 1 plus the same windows in the reverse sensor order
/// (a wave at the delay -1): sensor `k` and sensor `M - 1 - k` see the same
/// window, so beams 3 and 5 are equal, and they are the largest.
#[cfg(feature = "opt-in")]
fn twin() -> Vec<Vec<i16>> {
    let a = wave(&noise(2177), 1);
    (0..M)
        .map(|k| {
            a[k].iter()
                .zip(&a[M - 1 - k])
                .map(|(&p, &q)| p + q)
                .collect()
        })
        .collect()
}

#[cfg(feature = "opt-in")]
fn frames() -> Vec<Frame> {
    let key = std::array::from_fn(|i| {
        let b = 4 * i as u32;
        b | (b + 1) << 8 | (b + 2) << 16 | (b + 3) << 24
    });
    let link = [0, 0x4a00_0000, 0];
    let frame = |x: Vec<Vec<i16>>, seq: u32, peak: Option<usize>| Frame {
        x,
        key,
        link,
        seq,
        peak,
    };
    let mut out = vec![frame(readme(), 1, Some(6))];
    for (seq, s) in [(2, -4), (3, 0), (4, 4)] {
        out.push(frame(
            wave(&noise(seq as u64), s),
            seq,
            Some((s + 4) as usize),
        ));
    }
    out.push(frame(twin(), 5, Some(3)));
    let mut g = Lcg(2176);
    let random = (0..M)
        .map(|_| (0..N).map(|_| g.next() as i16).collect())
        .collect();
    out.push(frame(random, 6, None));
    out.push(frame(vec![vec![0; N]; M], 7, Some(0)));
    out.push(frame(vec![vec![i16::MAX; N]; M], 8, Some(4)));
    out.push(Frame {
        key: std::array::from_fn(|_| g.next()),
        link: std::array::from_fn(|_| g.next()),
        ..frame(vec![vec![i16::MIN; N]; M], u32::MAX, Some(4))
    });
    out
}

/// The powers and the peak beam of the frame.
#[cfg(feature = "opt-in")]
fn beams(f: &Frame) -> (Vec<u64>, usize) {
    let p = beamform::powers(&beamform::beams(&f.x, &beamform::steering(M, 4)));
    let peak = beamform::peak(&p);
    (p, peak)
}

#[cfg(feature = "opt-in")]
fn record(f: &Frame) -> Vec<u32> {
    let (p, peak) = beams(f);
    let mut rec = vec![
        REC_TAG,
        f.seq,
        peak as u32,
        p[peak] as u32,
        (p[peak] >> 32) as u32,
    ];
    rec.extend(p.iter().flat_map(|&v| [v as u32, (v >> 32) as u32]));
    rec
}

/// The AEAD nonce of the frame: `link_nonce` with the frame number XORed
/// into word 2.
#[cfg(feature = "opt-in")]
fn nonce(f: &Frame) -> [u32; 3] {
    [f.link[0], f.link[1], f.link[2] ^ f.seq]
}

/// The packet of the frame: the ciphertext words of its record, then the
/// four tag words.
#[cfg(feature = "opt-in")]
fn packet(f: &Frame) -> Vec<u32> {
    let key: [u8; 32] = bytes(&f.key).try_into().expect("32 bytes");
    let iv: [u8; 12] = bytes(&nonce(f)).try_into().expect("12 bytes");
    let (ct, tag) = aead::seal(&key, &iv, &[], &bytes(&record(f)));
    let mut out = words(&ct);
    out.extend(words(&tag));
    out
}

/// The packets that the receiver opens in one run: as sent, with one
/// ciphertext bit changed, and with one tag bit changed (word, bit).
#[cfg(feature = "opt-in")]
const CHANGES: [Option<(usize, u32)>; 3] = [None, Some((4, 13)), Some((REC + 2, 31))];

/// A receiver: `std/aead.rc` `aead_open` on three packets of the app's
/// shape, under one key and nonce.
#[cfg(feature = "opt-in")]
fn receiver() -> Program {
    let names: Vec<[String; 4]> = (0..CHANGES.len())
        .map(|p| {
            [
                format!("ct{p}"),
                format!("tag{p}"),
                format!("secret back{p}"),
                format!("ok{p}"),
            ]
        })
        .collect();
    let mut arrays = vec![
        ("secret key", "u32", 8),
        ("nonce", "u32", 3),
        ("aad", "u32", 1),
        ("lens", "u32", 2),
    ];
    for [ct, tag, back, ok] in &names {
        arrays.extend([
            (ct.as_str(), "u32", REC),
            (tag.as_str(), "u32", 4),
            (back.as_str(), "u32", REC),
            (ok.as_str(), "u32", 1),
        ]);
    }
    let body: Vec<String> = (0..CHANGES.len())
        .map(|p| format!("  cant lib::aead_open::<1, {REC}>(&key, &nonce, &aad, &lens[0], &ct{p}, &lens[1], &tag{p}, &mut back{p}, &mut ok{p}[0])"))
        .collect();
    Program::new("aead.rc", &arrays, &body.join("\n"))
}

/// The receiver opens the packet of the frame to its record, and refuses
/// it, with `ok = 0` and a zero plaintext, when one ciphertext bit or one
/// tag bit is changed: one run on both engines.
#[cfg(feature = "opt-in")]
fn opens_and_refuses_a_changed_bit(receiver: &Program, f: &Frame) {
    let sent = packet(f);
    let mut start = vec![
        f.key.to_vec(),
        nonce(f).to_vec(),
        vec![0],
        vec![0, 4 * REC as u32],
    ];
    for change in CHANGES {
        let mut p = sent.clone();
        if let Some((word, bit)) = change {
            p[word] ^= 1 << bit;
        }
        start.extend([p[..REC].to_vec(), p[REC..].to_vec(), vec![0; REC], vec![0]]);
    }
    let out = receiver.named_run(&start, &[]);
    for (p, change) in CHANGES.iter().enumerate() {
        let want = match change {
            None => (1, record(f)),
            Some(_) => (0, vec![0; REC]),
        };
        let got = (
            named(&out, &format!("ok{p}"))[0],
            named(&out, &format!("back{p}")),
        );
        assert_eq!(got, want, "seq {}, {change:?}", f.seq);
    }
}

#[cfg(feature = "opt-in")]
fn run(f: &Frame, opt: Option<&str>) -> String {
    let app = app();
    let samples: Vec<u32> = f.x.iter().flatten().map(|&s| i32::from(s) as u32).collect();
    let input = csv(&samples);
    let mut sets: Vec<String> = f
        .key
        .iter()
        .enumerate()
        .map(|(i, w)| format!("device_key[{i}]={w}"))
        .collect();
    sets.extend(
        f.link
            .iter()
            .enumerate()
            .map(|(i, w)| format!("link_nonce[{i}]={w}")),
    );
    sets.push(format!("frame_seq={}", f.seq));
    let mut args = vec![
        "run", &app, "--engine", "both", "--input", &input, "--named",
    ];
    args.extend(LIMITS);
    for s in &sets {
        args.extend(["--set", s]);
    }
    args.extend(opt);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{opt:?}: {}", result.err);
    result.out
}

/// The reference frames reach what they are meant to: the peak of each
/// frame, the tie of beams 3 and 5, and the bounds of each sum.
#[cfg(feature = "opt-in")]
fn frames_reach_their_cases(frames: &[Frame]) {
    for f in frames {
        let (p, peak) = beams(f);
        if let Some(want) = f.peak {
            assert_eq!(
                peak, want,
                "seq {}: the frame is meant to peak there",
                f.seq
            );
        }
        assert!(p.iter().all(|&v| v <= 1 << 39), "seq {}", f.seq);
        if f.seq == 5 {
            assert_eq!(p[3], p[5], "the twin frame ties beams 3 and 5");
        }
        if f.seq == 7 {
            assert!(p.iter().all(|&v| v == 0), "the zero frame ties all beams");
        }
    }
    let last = &frames[frames.len() - 1];
    let y = beamform::beams(&last.x, &beamform::steering(M, 4));
    assert!(y[4].iter().all(|&v| v == -(1 << 17)));
    assert_eq!(beams(last).0[4], 1 << 39);
    let max = &frames[frames.len() - 2];
    let y = beamform::beams(&max.x, &beamform::steering(M, 4));
    assert!(y[4].iter().all(|&v| v == 4 * 32767));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_beamformer_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let frames = frames();
    frames_reach_their_cases(&frames);
    let random = 5;
    assert_eq!(frames[random].seq, 6);
    for (k, f) in frames.iter().enumerate() {
        let want = format!(" out {:?}", packet(f));
        let opts = if k == random {
            &[None, Some("--opt")][..]
        } else {
            &[None][..]
        };
        for &opt in opts {
            let out = run(f, opt);
            for engine in ["mir", "emu"] {
                let line = out
                    .lines()
                    .find(|l| l.starts_with(&format!("{engine}: ")))
                    .unwrap_or_else(|| panic!("{engine} in {out}"));
                assert!(line.ends_with(&want), "seq {}, {opt:?}, {engine}", f.seq);
            }
            assert!(out.contains("engines: match"), "seq {}, {opt:?}", f.seq);
            assert_eq!(named(&out, "device_key"), f.key);
            assert_eq!(named(&out, "link_nonce"), f.link);
            assert_eq!(named(&out, "samples"), [0; M * N]);
            let next = f.seq.wrapping_add(1).to_string();
            assert!(out.lines().any(|l| l == format!("frame_seq = {next}")));
        }
    }
    let receiver = receiver();
    for f in [&frames[0], &frames[frames.len() - 1]] {
        opens_and_refuses_a_changed_bit(&receiver, f);
    }
}

#[test]
fn app_beamformer_is_canonical_documented_and_erases_only_its_samples() {
    let app = app();
    let app = app.as_str();
    for args in [
        vec!["check", app],
        vec!["doc", app, "--json"],
        vec!["lint", app, "--json"],
        vec!["fmt", "--check", app],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let procedures = erased(app);
    for (name, bits) in &procedures {
        let want = if name == "main" { 32 * M * N } else { 0 };
        assert_eq!(*bits, want, "{name}");
    }
    let cost = recant(&["cost", app, "--json"]);
    let crossings = |io: &str| {
        cost.out
            .matches(&format!("\"io\":{io}}},\"unbounded\""))
            .count()
    };
    assert_eq!(
        crossings("155"),
        2,
        "frame and main cross the horizon 155 times"
    );
    assert_eq!(crossings("128"), 1, "read_samples crosses it 128 times");
    assert_eq!(
        crossings("0"),
        procedures.len() - 3,
        "no other procedure crosses it"
    );
    let source = std::fs::read_to_string(app).expect("the app");
    for (limit, tighter) in [
        (
            "#[budget(erased_bits <= 0, io <= M * N)]",
            "#[budget(erased_bits <= 0, io <= M * N - 1)]",
        ),
        (
            "#[budget(erased_bits <= 0, io <= M * N + REC + 4)]",
            "#[budget(erased_bits <= 0, io <= M * N + REC + 3)]",
        ),
        (
            "#[budget(erased_bits <= M * N * 32, io <= M * N + REC + 4)]",
            "#[budget(erased_bits <= M * N * 32 - 1, io <= M * N + REC + 4)]",
        ),
        (
            "#[budget(erased_bits <= M * N * 32, io <= M * N + REC + 4)]",
            "#[budget(erased_bits <= M * N * 32, io <= M * N + REC + 3)]",
        ),
    ] {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
        let file = Temp::with("beamformer.rc", &source.replace(limit, tighter));
        let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn app_beamformer_stops_on_a_sample_word_outside_q15() {
    let app = app();
    let first_windows = vec!["0"; (M - 1) * N].join(",");
    for (word, stop) in [
        ("65535", "SAssert"),
        ("2147483647", "SAssert"),
        ("32768", "SAssert"),
        ("0xFFFF7FFF", "SAssert"),
        ("32767", "SIn"),
        ("0xFFFF8000", "SIn"),
    ] {
        for input in [word.to_owned(), format!("{first_windows},{word}")] {
            let mut args = vec!["run", &app, "--engine", "both", "--input", &input];
            args.extend(LIMITS);
            let result = recant(&args);
            assert_ne!(result.code, Exit::Ok, "{input}: {result:?}");
            for engine in ["mir", "emu"] {
                let line = format!("{engine}: stop {stop}");
                assert!(result.out.contains(&line), "{input}: {result:?}");
            }
        }
    }
}
