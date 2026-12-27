//! `spec/apps/spike_sorter.rc` (#2180), the multi-channel neural spike
//! sorter with a wavelet seizure flag, on the real `recant` binary. Each
//! frame's packet is compared bit for bit with a Rust reference built from
//! `recant_workloads` (`spike::sort` on each channel with the app's
//! templates, `spike::detail_energy` of channel 0 over
//! `wavelet::d4_forward_int_inplace`, and `aead::seal`, the RFC 8439
//! AEAD_CHACHA20_POLY1305, with the frame number XORed into nonce word 2) on
//! R-MIR and PISA-T: the frame of `spec/apps/README.md` (one spike of each
//! class), quiet noise (no spike on any channel), the two ends of the
//! alignment range with crossings only outside it and a span cut at its
//! end, a tie of templates 0 and 1 with a sample at the threshold and one
//! below it, a seizure energy of `LIMIT - 1`, `LIMIT` and `LIMIT + 1`
//! (windows made by the exact inverse lifting from chosen coefficients), an
//! oscillation that sets the seizure flag, a full-range random frame, zero
//! input, and full scale of each sign, the last one under a random key at
//! the last frame number. Only the random frame also runs with `--opt`. A
//! receiver that calls `std/aead.rc` `aead_open` opens the packets of the
//! first and the last frame on both engines, and refuses each packet with
//! one ciphertext bit or one tag bit changed. One frame takes about 1.2
//! million PISA-T steps, more than the one million of `recant test`, so the
//! frames run in Tier 2 through `recant run --steps`. Tier 1 checks format,
//! lint, docs, the `#[budget]` limits (each refused one below), the erased
//! bits and I/O crossings of every procedure, and the stop on a sample word
//! of the first or the last window that is not a sign-extended Q15 value.

use crate::stdlib_fips::erased;
use crate::support::root;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const C: usize = 4;
const N: usize = 32;
const LIMITS: [&str; 6] = [
    "--steps", "10000000", "--fuel", "10000000", "--budget", "10000000",
];

fn app() -> String {
    let path = root().join("spec/apps/spike_sorter.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_spike_sorter_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    use crate::stdlib_fips::{Program, named};
    use crate::support::csv;
    use recant_workloads::spike::{self, Shape};
    use recant_workloads::{aead, wavelet};

    const THR: i32 = -8000;
    const LEVELS: usize = 3;
    const BAND: usize = 1;
    const LIMIT: u64 = 1_000_000_000;
    const REC: usize = 5 * C + 5;
    const REC_TAG: u32 = 0x0108_4320;
    const SHAPE: Shape = Shape {
        w: 8,
        pre: 2,
        span: 4,
    };
    const TEMPLATES: [[i16; 8]; 3] = [
        [-1500, -7000, -20000, -9000, 4000, 7000, 4000, 1000],
        [-500, -3500, -11000, -8000, -3000, 1500, 2500, 1000],
        [-3000, -9000, -14000, -12000, -6000, 5000, 10000, 6000],
    ];

    /// The alignment point and class of each channel, `None` for no spike.
    type Spikes = [Option<(usize, usize)>; C];

    struct Frame {
        x: Vec<Vec<i16>>,
        key: [u32; 8],
        link: [u32; 3],
        seq: u32,
        spikes: Option<Spikes>,
        seizure: Option<bool>,
    }

    fn templates() -> Vec<Vec<i16>> {
        TEMPLATES.iter().map(|t| t.to_vec()).collect()
    }

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
            .collect()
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

    /// Quiet noise from `seed`, at most 2^15 >> `shift` in magnitude.
    fn noise(seed: u64, shift: u32) -> Vec<i16> {
        let mut g = Lcg(seed);
        (0..N).map(|_| (g.next() as i16) >> shift).collect()
    }

    /// A window of quiet noise with `snippet` placed so that its sample `P` is
    /// at `at`.
    fn placed(seed: u64, snippet: &[i16], at: usize) -> Vec<i16> {
        let mut x = noise(seed, 6);
        x[at - 2..at + 6].copy_from_slice(snippet);
        x
    }

    /// The frame of `spec/apps/README.md`: hashed noise below 2^9 in magnitude
    /// on every channel, and on channel `c < 3` template `c` added with its
    /// trough at sample `6 + 7 c`.
    fn readme() -> Vec<Vec<i16>> {
        let mut x: Vec<i32> = (0..(C * N) as u64)
            .map(|n| ((((n * 2_654_435_761) >> 8) & 0xFFFF) as i32 - 32768) >> 6)
            .collect();
        for (c, t) in TEMPLATES.iter().enumerate() {
            for (k, &v) in t.iter().enumerate() {
                x[N * c + 4 + 7 * c + k] += i32::from(v);
            }
        }
        x.chunks(N)
            .map(|w| w.iter().map(|&v| v as i16).collect())
            .collect()
    }

    /// The inverse of `spike::d4_levels`: level `l`, from `LEVELS - 1` down to
    /// 0, runs `wavelet::d4_inverse_int` on the samples `y[k 2^l]`.
    fn inverse_levels(y: &[i32]) -> Vec<i32> {
        let mut x = y.to_vec();
        for l in (0..LEVELS).rev() {
            let s = 1 << l;
            let sub: Vec<i32> = x.iter().step_by(s).copied().collect();
            let a: Vec<i32> = sub.iter().step_by(2).copied().collect();
            let d: Vec<i32> = sub.iter().skip(1).step_by(2).copied().collect();
            for (k, v) in wavelet::d4_inverse_int(&a, &d).into_iter().enumerate() {
                x[k * s] = v;
            }
        }
        x
    }

    /// A Q15 window whose seizure energy is exactly `target`: the twelve
    /// counted details (levels 1 and 2) take the greedy squares of `target`,
    /// each at most 16000, with alternating signs, the other coefficients are
    /// zero, and the exact inverse lifting gives the samples.
    fn seizure_window(target: u64) -> Vec<i16> {
        let mut y = vec![0i32; N];
        let mut left = target;
        for (k, i) in [2, 18, 10, 26, 6, 22, 14, 30, 4, 20, 12, 28]
            .into_iter()
            .enumerate()
        {
            let c = left.isqrt().min(16_000);
            left -= c * c;
            y[i] = if k % 2 == 0 { c as i32 } else { -(c as i32) };
        }
        assert_eq!(left, 0, "{target} is a sum of twelve greedy squares");
        let x: Vec<i16> = inverse_levels(&y)
            .into_iter()
            .map(|v| i16::try_from(v).expect("a Q15 sample"))
            .collect();
        assert_eq!(spike::detail_energy(&x, LEVELS, BAND), target);
        x
    }

    fn frames() -> Vec<Frame> {
        let key = std::array::from_fn(|i| {
            let b = 4 * i as u32;
            b | (b + 1) << 8 | (b + 2) << 16 | (b + 3) << 24
        });
        let link = [0, 0x4a00_0000, 0];
        let frame =
            |x: Vec<Vec<i16>>, seq: u32, spikes: Option<Spikes>, seizure: Option<bool>| Frame {
                x,
                key,
                link,
                seq,
                spikes,
                seizure,
            };
        let t = TEMPLATES;
        let quiet = |seed: u64| {
            (0..C as u64)
                .map(|c| noise(seed + c, 4))
                .collect::<Vec<_>>()
        };
        let mut outside = vec![0i16; N];
        outside[..2].copy_from_slice(&[-30000, -20000]);
        outside[27..].copy_from_slice(&[-20000; 5]);
        let mut cut = outside.clone();
        cut[26] = -9000;
        let mid: Vec<i16> = t[0].iter().zip(&t[1]).map(|(&a, &b)| (a + b) / 2).collect();
        let mut at = vec![0i16; N];
        at[10] = -8000;
        let mut below = at.clone();
        below[17] = -8001;
        let wave: Vec<i16> = (0..N)
            .map(|n| [0, 8485, 12000, 8485, 0, -8485, -12000, -8485][n % 8])
            .collect();
        let mut out = vec![
            frame(
                readme(),
                1,
                Some([Some((6, 0)), Some((13, 1)), Some((20, 2)), None]),
                Some(false),
            ),
            frame(quiet(10), 2, Some([None; C]), Some(false)),
            frame(
                vec![placed(5, &t[2], 2), placed(6, &t[0], 26), outside, cut],
                3,
                Some([Some((2, 2)), Some((26, 0)), None, Some((26, 1))]),
                None,
            ),
            frame(
                vec![placed(7, &mid, 12), at, below, placed(8, &t[1], 26)],
                4,
                Some([Some((12, 0)), None, Some((17, 1)), Some((26, 1))]),
                None,
            ),
        ];
        for (seq, target, flag) in [
            (5, LIMIT - 1, false),
            (6, LIMIT, false),
            (7, LIMIT + 1, true),
        ] {
            let mut x = quiet(seq as u64);
            x[0] = seizure_window(target);
            out.push(frame(x, seq, None, Some(flag)));
        }
        let mut x = quiet(8);
        x[0] = wave;
        out.push(frame(x, 8, None, Some(true)));
        let mut g = Lcg(2180);
        let random = (0..C)
            .map(|_| (0..N).map(|_| g.next() as i16).collect())
            .collect();
        out.push(frame(random, 9, None, None));
        out.push(frame(vec![vec![0; N]; C], 10, Some([None; C]), Some(false)));
        out.push(frame(vec![vec![i16::MAX; N]; C], 11, Some([None; C]), None));
        out.push(Frame {
            key: std::array::from_fn(|_| g.next()),
            link: std::array::from_fn(|_| g.next()),
            ..frame(
                vec![vec![i16::MIN; N]; C],
                u32::MAX,
                Some([Some((2, 1)); C]),
                None,
            )
        });
        out
    }

    /// The seizure energy of the frame, from channel 0.
    fn energy(f: &Frame) -> u64 {
        spike::detail_energy(&f.x[0], LEVELS, BAND)
    }

    fn record(f: &Frame) -> Vec<u32> {
        let mut rec = vec![REC_TAG, f.seq];
        for w in &f.x {
            match spike::sort(w, THR, &templates(), SHAPE) {
                Some(s) => rec.extend([
                    1,
                    s.align as u32,
                    s.class as u32,
                    s.dist as u32,
                    (s.dist >> 32) as u32,
                ]),
                None => rec.extend([0; 5]),
            }
        }
        let e = energy(f);
        rec.extend([e as u32, (e >> 32) as u32, u32::from(e > LIMIT)]);
        rec
    }

    /// The AEAD nonce of the frame: `link_nonce` with the frame number XORed
    /// into word 2.
    fn nonce(f: &Frame) -> [u32; 3] {
        [f.link[0], f.link[1], f.link[2] ^ f.seq]
    }

    /// The packet of the frame: the ciphertext words of its record, then the
    /// four tag words.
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
    const CHANGES: [Option<(usize, u32)>; 3] = [None, Some((4, 13)), Some((REC + 2, 31))];

    /// A receiver: `std/aead.rc` `aead_open` on three packets of the app's
    /// shape, under one key and nonce.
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

    /// The reference frames reach what they are meant to: the spikes and
    /// classes of each frame, the tie, the seizure flag, and the two-word
    /// distance of the last frame.
    fn frames_reach_their_cases(frames: &[Frame]) {
        for f in frames {
            if let Some(want) = f.spikes {
                let got: Vec<Option<(usize, usize)>> = f
                    .x
                    .iter()
                    .map(|w| spike::sort(w, THR, &templates(), SHAPE).map(|s| (s.align, s.class)))
                    .collect();
                assert_eq!(got, want, "seq {}", f.seq);
            }
            if let Some(want) = f.seizure {
                assert_eq!(energy(f) > LIMIT, want, "seq {}: {}", f.seq, energy(f));
            }
        }
        let d = spike::distances(&frames[3].x[0][10..18], &templates());
        assert_eq!(d[0], d[1], "the tie of templates 0 and 1");
        let energies: Vec<u64> = frames[4..7].iter().map(energy).collect();
        assert_eq!(energies, [LIMIT - 1, LIMIT, LIMIT + 1]);
        let last = &frames[frames.len() - 1];
        let s = spike::sort(&last.x[0], THR, &templates(), SHAPE).expect("a spike");
        assert!(s.dist >> 32 != 0, "the distance needs its high word");
    }

    let frames = frames();
    frames_reach_their_cases(&frames);
    let random = 8;
    assert_eq!(frames[random].seq, 9);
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
            assert_eq!(named(&out, "samples"), [0; C * N]);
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
fn app_spike_sorter_is_canonical_documented_and_erases_only_its_samples() {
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
        let want = if name == "main" { 32 * C * N } else { 0 };
        assert_eq!(*bits, want, "{name}");
    }
    let cost = recant(&["cost", app, "--json"]);
    let crossings = |io: &str| {
        cost.out
            .matches(&format!("\"io\":{io}}},\"unbounded\""))
            .count()
    };
    assert_eq!(
        crossings("157"),
        2,
        "frame and main cross the horizon 157 times"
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
            "#[budget(erased_bits <= 0, io <= C * N)]",
            "#[budget(erased_bits <= 0, io <= C * N - 1)]",
        ),
        (
            "#[budget(erased_bits <= 0, io <= C * N + REC + 4)]",
            "#[budget(erased_bits <= 0, io <= C * N + REC + 3)]",
        ),
        (
            "#[budget(erased_bits <= C * N * 32, io <= C * N + REC + 4)]",
            "#[budget(erased_bits <= C * N * 32 - 1, io <= C * N + REC + 4)]",
        ),
        (
            "#[budget(erased_bits <= C * N * 32, io <= C * N + REC + 4)]",
            "#[budget(erased_bits <= C * N * 32, io <= C * N + REC + 3)]",
        ),
    ] {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
        let file = Temp::with("spike_sorter.rc", &source.replace(limit, tighter));
        let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn app_spike_sorter_stops_on_a_sample_word_outside_q15() {
    let app = app();
    let first_windows = vec!["0"; (C - 1) * N].join(",");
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
