//! `spec/apps/leak_locator.rc` (#2171), the acoustic leak locator, on the
//! real `recant` binary. Each frame's packet is compared bit for bit with a
//! Rust reference built from `recant_workloads` (`fir::filter` with the
//! app's band-pass taps, `xcorr::direct` and its `peak_lag`, and
//! `aead::seal`, the RFC 8439 AEAD_CHACHA20_POLY1305, with the frame number
//! XORed into nonce word 2) on R-MIR and PISA-T: a noise burst and its copy
//! delayed by 6, -5 and 0 samples, a delayed copy with added noise, two
//! windows with no common signal, and a full-range random frame, under the
//! RFC 8439 section 2.4.2 key and nonce, and a delayed copy under a random
//! key at the last frame number. Only the random frame also runs with
//! `--opt`. A receiver that calls `std/aead.rc` `aead_open` opens the
//! packets of the first and the last frame on both engines, and refuses
//! each packet with one ciphertext bit or one tag bit changed. One frame
//! takes about two million PISA-T steps, more than the one million of
//! `recant test`, so the frames run in Tier 2 through `recant run --steps`.
//! Tier 1 checks format, lint, docs, the `#[budget]` limits (each refused
//! one below), the erased bits and I/O crossings of every procedure, and the
//! stop on a sample word of either window that is not a sign-extended Q15
//! value.

use crate::stdlib_fips::erased;
#[cfg(feature = "opt-in")]
use crate::stdlib_fips::{Program, named};
#[cfg(feature = "opt-in")]
use crate::support::csv;
use crate::support::root;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use recant_workloads::{aead, fir, xcorr};

const N: usize = 32;
#[cfg(feature = "opt-in")]
const REC: usize = 9;
#[cfg(feature = "opt-in")]
const REC_TAG: u32 = 0x0001_0020;
#[cfg(feature = "opt-in")]
const TAPS: [i16; 13] = [
    -144, 0, -840, -3709, -2578, 7385, 14313, 7385, -2578, -3709, -840, 0, -144,
];
const LIMITS: [&str; 6] = [
    "--steps", "10000000", "--fuel", "10000000", "--budget", "10000000",
];

#[cfg(feature = "opt-in")]
struct Frame {
    a: Vec<i16>,
    b: Vec<i16>,
    key: [u32; 8],
    link: [u32; 3],
    seq: u32,
    lag: Option<isize>,
}

fn app() -> String {
    let path = root().join("spec/apps/leak_locator.rc");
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

    /// `len` samples at `1 / 2^shift` of full scale.
    fn noise(&mut self, len: usize, shift: u32) -> Vec<i16> {
        (0..len).map(|_| (self.next() as i16) >> shift).collect()
    }
}

/// The windows of sensors A and B on a noise burst of 16 samples from
/// `seed`: B sees it from sample 8, and A `delay` samples later.
#[cfg(feature = "opt-in")]
fn burst(delay: isize, seed: u64) -> (Vec<i16>, Vec<i16>) {
    let noise = Lcg(seed).noise(16, 1);
    let at = |start: isize| -> Vec<i16> {
        (0..N as isize)
            .map(|n| {
                usize::try_from(n - start)
                    .ok()
                    .and_then(|i| noise.get(i).copied())
                    .unwrap_or_default()
            })
            .collect()
    };
    (at(8 + delay), at(8))
}

#[cfg(feature = "opt-in")]
fn frames() -> Vec<Frame> {
    let key = std::array::from_fn(|i| {
        let b = 4 * i as u32;
        b | (b + 1) << 8 | (b + 2) << 16 | (b + 3) << 24
    });
    let link = [0, 0x4a00_0000, 0];
    let frame = |(a, b): (Vec<i16>, Vec<i16>), seq: u32, lag: Option<isize>| Frame {
        a,
        b,
        key,
        link,
        seq,
        lag,
    };
    let mut out: Vec<Frame> = [6, -5, 0]
        .into_iter()
        .zip(1..)
        .map(|(d, seq)| frame(burst(d, 2171), seq, Some(d)))
        .collect();
    let mut g = Lcg(2171);
    let (a, b) = burst(3, 2172);
    let a = a
        .iter()
        .zip(g.noise(N, 4))
        .map(|(&s, e)| s.saturating_add(e))
        .collect();
    out.push(frame((a, b), 4, Some(3)));
    out.push(frame((g.noise(N, 1), g.noise(N, 1)), 5, None));
    out.push(frame((g.noise(N, 0), g.noise(N, 0)), 6, None));
    out.push(Frame {
        key: std::array::from_fn(|_| g.next()),
        link: std::array::from_fn(|_| g.next()),
        ..frame(burst(-2, 2173), u32::MAX, Some(-2))
    });
    out
}

/// The filtered windows of the frame.
#[cfg(feature = "opt-in")]
fn filtered(f: &Frame) -> (Vec<i16>, Vec<i16>) {
    (fir::filter(&TAPS, &f.a), fir::filter(&TAPS, &f.b))
}

/// The sum of the squares of a filtered window.
#[cfg(feature = "opt-in")]
fn energy(v: &[i16]) -> u64 {
    v.iter()
        .map(|&s| (i64::from(s) * i64::from(s)) as u64)
        .sum()
}

#[cfg(feature = "opt-in")]
fn record(f: &Frame) -> Vec<u32> {
    let (fa, fb) = filtered(f);
    let c = xcorr::direct(&fa, &fb);
    let lag = c.peak_lag();
    let value = c.values[(lag - c.first_lag) as usize];
    let (ea, eb) = (energy(&fa), energy(&fb));
    vec![
        REC_TAG,
        f.seq,
        lag as i32 as u32,
        value as u32,
        (value >> 32) as u32,
        ea as u32,
        (ea >> 32) as u32,
        eb as u32,
        (eb >> 32) as u32,
    ]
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
    let samples: Vec<u32> =
        f.a.iter()
            .chain(&f.b)
            .map(|&s| i32::from(s) as u32)
            .collect();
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_leak_locator_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let frames = frames();
    for f in &frames {
        let lag = record(f)[2] as i32 as isize;
        if let Some(want) = f.lag {
            assert_eq!(lag, want, "seq {}: the frame is meant to peak there", f.seq);
        }
    }
    let random = frames.len() - 2;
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
            assert_eq!(named(&out, "samples_a"), [0; N]);
            assert_eq!(named(&out, "samples_b"), [0; N]);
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
fn app_leak_locator_is_canonical_documented_and_erases_only_its_samples() {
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
        let want = if name == "main" { 2 * 32 * N } else { 0 };
        assert_eq!(*bits, want, "{name}");
    }
    let cost = recant(&["cost", app, "--json"]);
    let crossings = |io: &str| {
        cost.out
            .matches(&format!("\"io\":{io}}},\"unbounded\""))
            .count()
    };
    assert_eq!(
        crossings("77"),
        2,
        "frame and main cross the horizon 77 times"
    );
    assert_eq!(
        crossings("32"),
        2,
        "read_window, once for each window, crosses it 32 times"
    );
    assert_eq!(
        crossings("0"),
        procedures.len() - 4,
        "no other procedure crosses it"
    );
    let source = std::fs::read_to_string(app).expect("the app");
    for (limit, tighter) in [
        (
            "#[budget(erased_bits <= 0, io <= N)]",
            "#[budget(erased_bits <= 0, io <= N - 1)]",
        ),
        (
            "#[budget(erased_bits <= 0, io <= 2 * N + REC + 4)]",
            "#[budget(erased_bits <= 0, io <= 2 * N + REC + 3)]",
        ),
        (
            "#[budget(erased_bits <= 2 * N * 32, io <= 2 * N + REC + 4)]",
            "#[budget(erased_bits <= 2 * N * 32 - 1, io <= 2 * N + REC + 4)]",
        ),
        (
            "#[budget(erased_bits <= 2 * N * 32, io <= 2 * N + REC + 4)]",
            "#[budget(erased_bits <= 2 * N * 32, io <= 2 * N + REC + 3)]",
        ),
    ] {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
        let file = Temp::with("leak_locator.rc", &source.replace(limit, tighter));
        let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn app_leak_locator_stops_on_a_sample_word_outside_q15() {
    let app = app();
    let window_a = vec!["0"; N].join(",");
    for (word, stop) in [
        ("65535", "SAssert"),
        ("2147483647", "SAssert"),
        ("32768", "SAssert"),
        ("0xFFFF7FFF", "SAssert"),
        ("32767", "SIn"),
        ("0xFFFF8000", "SIn"),
    ] {
        for input in [word.to_owned(), format!("{window_a},{word}")] {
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
