//! `spec/apps/grid_phasor.rc` (#2046), the grid power-quality monitor, on
//! the real `recant` binary. Each frame is compared bit for bit with a Rust
//! reference built from `recant_workloads` (`fft::fft_q15`, `harmonic`'s
//! powers and IEEE 519 limits, `crc32::checksum`, `chacha20::encrypt`) on
//! R-MIR and PISA-T: the four `harmonic` test waveforms and three that trip
//! only bit 3, only bit 7 and only the THD bit, under the RFC 8439 section
//! 2.4.2 key and nonce, and a full-range random frame under a random key at
//! the last frame number. The optimizer leaves this program unchanged, so
//! only the random frame also runs with `--opt`. One frame takes about 1.2
//! million PISA-T steps, more than the one million of `recant test`, so the
//! frames run in Tier 2 through `recant run --steps`. Tier 1 checks format,
//! lint, docs, the `#[budget]` limits (each refused one below), the erased
//! bits and I/O crossings of every procedure, and the stop on a sample word
//! that is not a sign-extended Q15 value.

use crate::stdlib_fips::{erased, named};
use crate::support::{Temp, csv, recant};
use crate::tiers::root;
use recant_cli::exit::Exit;
use recant_workloads::fft::fft_q15;
use recant_workloads::harmonic::{
    Component, FUNDAMENTAL, IEEE519, TEST_WAVEFORMS, exceeds, power, real_input, waveform,
};
use recant_workloads::{chacha20, crc32};

const N: usize = 64;
const BINS: [usize; 4] = [1, 3, 5, 7];
const REC_TAG: u32 = 0x0001_0040;
const LIMITS: [&str; 6] = [
    "--steps", "10000000", "--fuel", "10000000", "--budget", "10000000",
];

struct Frame {
    samples: Vec<i16>,
    key: [u32; 8],
    nonce: [u32; 3],
    seq: u32,
}

fn app() -> String {
    let path = root().join("spec/apps/grid_phasor.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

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

fn part(h: usize, amp: i16, phase: usize) -> Component {
    Component { h, amp, phase }
}

fn frames() -> Vec<Frame> {
    let key = std::array::from_fn(|i| {
        let b = 4 * i as u32;
        b | (b + 1) << 8 | (b + 2) << 16 | (b + 3) << 24
    });
    let nonce = [0, 0x4a00_0000, 0];
    let fundamental = part(1, FUNDAMENTAL, 0);
    let flag_waveforms: [&[Component]; 3] = [
        &[fundamental, part(3, 1573, 700)],
        &[fundamental, part(7, 1573, 1500)],
        &[
            fundamental,
            part(3, 1258, 0),
            part(5, 1258, 900),
            part(7, 1258, 2500),
        ],
    ];
    let mut out: Vec<Frame> = TEST_WAVEFORMS
        .iter()
        .map(|(_, parts)| *parts)
        .chain(flag_waveforms)
        .zip(1..)
        .map(|(parts, seq)| Frame {
            samples: waveform(parts, N),
            key,
            nonce,
            seq,
        })
        .collect();
    let mut lcg = Lcg(2046);
    out.push(Frame {
        samples: (0..N).map(|_| lcg.next() as i16).collect(),
        key: std::array::from_fn(|_| lcg.next()),
        nonce: std::array::from_fn(|_| lcg.next()),
        seq: u32::MAX,
    });
    out
}

fn record(f: &Frame) -> Vec<u32> {
    let y = fft_q15(&real_input(&f.samples));
    let p: Vec<u32> = BINS.iter().map(|&b| power(y[b])).collect();
    let lim = &IEEE519[0];
    let harmonics = p[1..].iter().map(|&x| u64::from(x)).sum();
    let mut flags = u32::from(exceeds(harmonics, p[0], lim.thd));
    for (k, &x) in p.iter().enumerate().skip(1) {
        flags |= u32::from(exceeds(x.into(), p[0], lim.individual)) << (2 * k + 1);
    }
    let mut rec = vec![REC_TAG, f.seq];
    for &b in &BINS {
        rec.extend([i32::from(y[b].re) as u32, i32::from(y[b].im) as u32]);
    }
    rec.extend(&p);
    rec.push(flags);
    rec.push(crc32::checksum(&bytes(&rec)));
    rec
}

fn packet(f: &Frame) -> Vec<u32> {
    let key: [u8; 32] = bytes(&f.key).try_into().expect("32 bytes");
    let nonce: [u8; 12] = bytes(&f.nonce).try_into().expect("12 bytes");
    let ct = chacha20::encrypt(&key, f.seq, &nonce, &bytes(&record(f)));
    ct.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
        .collect()
}

fn run(f: &Frame, opt: Option<&str>) -> String {
    let app = app();
    let input = csv(&f
        .samples
        .iter()
        .map(|&s| i32::from(s) as u32)
        .collect::<Vec<_>>());
    let mut sets: Vec<String> = f
        .key
        .iter()
        .enumerate()
        .map(|(i, w)| format!("device_key[{i}]={w}"))
        .collect();
    sets.extend(
        f.nonce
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

#[test]
#[ignore = "tier2"]
fn tier2_app_grid_phasor_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let _budget = recant_meter_budgets::budget!();
    let frames = frames();
    let flags: Vec<u32> = frames.iter().map(|f| record(f)[14]).collect();
    assert_eq!(flags[..7], [0, 1 << 5, 0, 1 | 1 << 5, 1 << 3, 1 << 7, 1]);
    let last = frames.len() - 1;
    for (k, f) in frames.iter().enumerate() {
        let want = format!(" out {:?}", packet(f));
        let opts = if k == last {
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
            assert_eq!(named(&out, "link_nonce"), f.nonce);
            assert_eq!(named(&out, "samples"), [0; N]);
            let next = f.seq.wrapping_add(1).to_string();
            assert!(out.lines().any(|l| l == format!("frame_seq = {next}")));
        }
    }
}

#[test]
fn app_grid_phasor_is_canonical_documented_and_erases_only_its_samples() {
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
        let want = if name == "main" { 32 * N } else { 0 };
        assert_eq!(*bits, want, "{name}");
    }
    let cost = recant(&["cost", app, "--json"]);
    let crossings = |io: &str| {
        cost.out
            .matches(&format!("\"io\":{io}}},\"unbounded\""))
            .count()
    };
    assert_eq!(
        crossings("80"),
        2,
        "frame and main cross the horizon 80 times"
    );
    assert_eq!(
        crossings("0"),
        procedures.len() - 2,
        "no other procedure crosses it"
    );
    let source = std::fs::read_to_string(app).expect("the app");
    for (limit, tighter) in [
        (
            "#[budget(erased_bits <= 0, io <= N + 16)]",
            "#[budget(erased_bits <= 0, io <= N + 15)]",
        ),
        (
            "#[budget(erased_bits <= N * 32, io <= N + 16)]",
            "#[budget(erased_bits <= N * 32 - 1, io <= N + 16)]",
        ),
    ] {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
        let file = Temp::with("grid_phasor.rc", &source.replace(limit, tighter));
        let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn app_grid_phasor_stops_on_a_sample_word_outside_q15() {
    let app = app();
    for (word, stop) in [
        ("65535", "SAssert"),
        ("2147483647", "SAssert"),
        ("32768", "SAssert"),
        ("0xFFFF7FFF", "SAssert"),
        ("32767", "SIn"),
        ("0xFFFF8000", "SIn"),
    ] {
        let result = recant(&["run", &app, "--engine", "both", "--input", word]);
        assert_ne!(result.code, Exit::Ok, "{word}: {result:?}");
        for engine in ["mir", "emu"] {
            let line = format!("{engine}: stop {stop}");
            assert!(result.out.contains(&line), "{word}: {result:?}");
        }
    }
}
