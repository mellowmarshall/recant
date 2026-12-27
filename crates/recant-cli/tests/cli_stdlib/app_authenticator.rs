//! `spec/apps/authenticator.rc` (#2183), the challenge-response edge
//! authenticator, on the real `recant` binary. Each response is compared
//! word by word with a Rust reference built from `recant_workloads::hmac`
//! (HMAC-SHA-256 of the device identifier, the counter and the challenge)
//! on R-MIR and PISA-T: the run of `spec/apps/README.md`, a key of exactly
//! 64 bytes, a key of 4 bytes, an empty key, a zero identifier and
//! challenge, the counter at 0xFFFFFFFF (it wraps to 0) and the next run
//! with the same challenge at counter 0, and a random run. Only the random
//! run also runs with `--opt`. Two runs with the same challenge and
//! different counters give different tags. A verifier that calls
//! `std/hmac.rc` `hmac_sha256_verify` accepts the responses of two runs on
//! both engines, and refuses each with one tag bit changed and with a
//! changed counter. One run takes about 980,000 PISA-T steps, so the runs
//! are in Tier 2 through `recant run --steps`. Tier 1 checks format, lint,
//! docs, the `#[budget]` limits (each refused one below), the erased bits
//! and I/O crossings of every procedure, the stop on a nonzero challenge
//! word before a run and the stop when the input has fewer than 8 words.

use crate::stdlib_fips::erased;
#[cfg(feature = "opt-in")]
use crate::stdlib_fips::{Program, named};
use crate::support::root;
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use recant_workloads::hmac;

const CH: usize = 8;
#[cfg(feature = "opt-in")]
const MSG: usize = 11;
const LIMITS: [&str; 6] = [
    "--steps", "10000000", "--fuel", "10000000", "--budget", "10000000",
];

#[cfg(feature = "opt-in")]
struct Auth {
    key: Vec<u8>,
    id: [u32; 2],
    counter: u32,
    challenge: [u32; CH],
}

fn app() -> String {
    let path = root().join("spec/apps/authenticator.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

#[cfg(feature = "opt-in")]
fn be_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| u32::from_be_bytes(c.try_into().expect("4 bytes")))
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

/// The key of the run of `spec/apps/README.md`: the 32 bytes 0x00 to 0x1F.
#[cfg(feature = "opt-in")]
fn readme_key() -> Vec<u8> {
    (0..32).collect()
}

/// The challenge of the run of `spec/apps/README.md`: 1 to 8.
const README_CHALLENGE: [u32; CH] = [1, 2, 3, 4, 5, 6, 7, 8];

#[cfg(feature = "opt-in")]
fn auths() -> Vec<Auth> {
    let mut g = Lcg(2183);
    let id = [0x0011_2233, 0x4455_6677];
    let wrap_challenge = std::array::from_fn(|_| g.next());
    let full: Vec<u8> = (0..64).map(|_| g.next() as u8).collect();
    vec![
        Auth {
            key: readme_key(),
            id,
            counter: 1,
            challenge: README_CHALLENGE,
        },
        Auth {
            key: full,
            id,
            counter: 2,
            challenge: std::array::from_fn(|_| g.next()),
        },
        Auth {
            key: b"Jefe".to_vec(),
            id,
            counter: 3,
            challenge: std::array::from_fn(|_| g.next()),
        },
        Auth {
            key: Vec::new(),
            id: [0, 0],
            counter: 4,
            challenge: [0; CH],
        },
        Auth {
            key: readme_key(),
            id,
            counter: u32::MAX,
            challenge: wrap_challenge,
        },
        Auth {
            key: readme_key(),
            id,
            counter: 0,
            challenge: wrap_challenge,
        },
        Auth {
            key: (0..g.next() % 65).map(|_| g.next() as u8).collect(),
            id: [g.next(), g.next()],
            counter: g.next(),
            challenge: std::array::from_fn(|_| g.next()),
        },
    ]
}

/// The message of the run: the identifier, the counter `counter` and the
/// challenge, 44 bytes.
#[cfg(feature = "opt-in")]
fn message(a: &Auth, counter: u32) -> Vec<u32> {
    let mut m = a.id.to_vec();
    m.push(counter);
    m.extend(a.challenge);
    m
}

#[cfg(feature = "opt-in")]
fn msg_bytes(m: &[u32]) -> Vec<u8> {
    m.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// The response of the run: the counter, then the eight tag words.
#[cfg(feature = "opt-in")]
fn response(a: &Auth) -> Vec<u32> {
    let tag = hmac::hmac_sha256(&a.key, &msg_bytes(&message(a, a.counter)));
    let mut out = vec![a.counter];
    out.extend(be_words(&tag));
    out
}

#[cfg(feature = "opt-in")]
fn run(a: &Auth, opt: Option<&str>) -> String {
    let app = app();
    let input = csv(&a.challenge);
    let k0 = be_words(&hmac::key_block(&a.key));
    let mut sets: Vec<String> = k0
        .iter()
        .enumerate()
        .map(|(i, w)| format!("device_key[{i}]={w}"))
        .collect();
    sets.extend(
        a.id.iter()
            .enumerate()
            .map(|(i, w)| format!("device_id[{i}]={w}")),
    );
    sets.push(format!("counter={}", a.counter));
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

/// The words that the `engine` line of `out` committed.
#[cfg(feature = "opt-in")]
fn committed(out: &str, engine: &str) -> Vec<u32> {
    let line = out
        .lines()
        .find(|l| l.starts_with(&format!("{engine}: ")))
        .unwrap_or_else(|| panic!("{engine} in {out}"));
    let list = line.split(" out [").nth(1).expect("an out list");
    list.trim_end_matches(']')
        .split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

/// A verifier: `std/hmac.rc` `hmac_sha256_verify` on three responses of
/// one run, under the device key.
#[cfg(feature = "opt-in")]
fn verifier() -> Program {
    let mut arrays = vec![("secret k0", "u32", 16), ("len", "u32", 1)];
    let names: Vec<[String; 3]> = (0..3)
        .map(|p| [format!("msg{p}"), format!("tag{p}"), format!("ok{p}")])
        .collect();
    for [msg, tag, ok] in &names {
        arrays.extend([
            (msg.as_str(), "u32", MSG),
            (tag.as_str(), "u32", 8),
            (ok.as_str(), "u32", 1),
        ]);
    }
    let body: Vec<String> = (0..3)
        .map(|p| format!("  cant lib::hmac_sha256_verify::<{MSG}>(&k0, &msg{p}, &len[0], &tag{p}, &mut ok{p}[0])"))
        .collect();
    Program::new("hmac.rc", &arrays, &body.join("\n"))
}

/// The verifier accepts the response of the run, and refuses it with tag
/// bit 0 of word 1 changed and with the counter changed by 1: the verifier
/// builds the message from the received counter. One run on both engines.
#[cfg(feature = "opt-in")]
fn verifies_and_refuses(verifier: &Program, a: &Auth) {
    let sent = response(a);
    let mut bit = sent.clone();
    bit[1] ^= 1;
    let mut ctr = sent.clone();
    ctr[0] = ctr[0].wrapping_add(1);
    let mut start = vec![be_words(&hmac::key_block(&a.key)), vec![4 * MSG as u32]];
    for r in [&sent, &bit, &ctr] {
        start.extend([message(a, r[0]), r[1..].to_vec(), vec![0]]);
    }
    let out = verifier.named_run(&start, &[]);
    let oks: Vec<u32> = (0..3).map(|p| named(&out, &format!("ok{p}"))[0]).collect();
    assert_eq!(oks, [1, 0, 0], "counter {}", a.counter);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn app_authenticator_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let auths = auths();
    let random = 6;
    assert_eq!(auths[1].key.len(), 64);
    assert_eq!(auths[4].counter, u32::MAX);
    assert_eq!(auths[4].challenge, auths[5].challenge);
    assert_ne!(response(&auths[4])[1..], response(&auths[5])[1..]);
    for (k, a) in auths.iter().enumerate() {
        let want = response(a);
        let opts = if k == random {
            &[None, Some("--opt")][..]
        } else {
            &[None][..]
        };
        for &opt in opts {
            let out = run(a, opt);
            for engine in ["mir", "emu"] {
                let got = committed(&out, engine);
                assert_eq!(got.len(), 1 + 8, "counter {}, {opt:?}, {engine}", a.counter);
                for (w, (g, e)) in got.iter().zip(&want).enumerate() {
                    assert_eq!(g, e, "counter {}, {opt:?}, {engine}, word {w}", a.counter);
                }
            }
            assert!(
                out.contains("engines: match"),
                "counter {}, {opt:?}",
                a.counter
            );
            assert_eq!(
                named(&out, "device_key"),
                be_words(&hmac::key_block(&a.key))
            );
            assert_eq!(named(&out, "device_id"), a.id);
            assert_eq!(named(&out, "challenge"), [0; CH]);
            let next = a.counter.wrapping_add(1).to_string();
            assert!(out.lines().any(|l| l == format!("counter = {next}")));
        }
    }
    let verifier = verifier();
    for a in [&auths[0], &auths[4]] {
        verifies_and_refuses(&verifier, a);
    }
}

#[test]
fn app_authenticator_is_canonical_documented_and_erases_only_its_challenge() {
    let app = app();
    let app = app.as_str();
    for args in [
        vec!["check", app],
        vec!["doc", app, "--check", "--deny-missing-docs"],
        vec!["lint", app, "--json"],
        vec!["fmt", "--check", app],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let procedures = erased(app);
    for (name, bits) in &procedures {
        let want = if name == "main" { 32 * CH } else { 0 };
        assert_eq!(*bits, want, "{name}");
    }
    let cost = recant(&["cost", app, "--json"]);
    let crossings = |io: &str| {
        cost.out
            .matches(&format!("\"io\":{io}}},\"unbounded\""))
            .count()
    };
    assert_eq!(
        crossings("17"),
        2,
        "authenticate and main cross the horizon 17 times"
    );
    assert_eq!(crossings("8"), 1, "read_challenge crosses it 8 times");
    assert_eq!(
        crossings("0"),
        procedures.len() - 3,
        "no other procedure crosses it"
    );
    let source = std::fs::read_to_string(app).expect("the app");
    for (limit, tighter) in [
        (
            "#[budget(erased_bits <= 0, io <= CH)]",
            "#[budget(erased_bits <= 0, io <= CH - 1)]",
        ),
        (
            "#[budget(erased_bits <= 0, io <= CH + 9)]",
            "#[budget(erased_bits <= 0, io <= CH + 8)]",
        ),
        (
            "#[budget(erased_bits <= CH * 32, io <= CH + 9)]",
            "#[budget(erased_bits <= CH * 32 - 1, io <= CH + 9)]",
        ),
        (
            "#[budget(erased_bits <= CH * 32, io <= CH + 9)]",
            "#[budget(erased_bits <= CH * 32, io <= CH + 8)]",
        ),
    ] {
        assert_eq!(source.matches(limit).count(), 1, "{limit}");
        let file = Temp::with("authenticator.rc", &source.replace(limit, tighter));
        let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
        assert_eq!(result.code, Exit::Diagnostics, "{tighter}: {result:?}");
        assert!(result.err.contains("R-NRG-003"), "{tighter}: {result:?}");
    }
}

#[test]
fn app_authenticator_stops_on_a_stale_challenge_or_a_short_input() {
    let app = app();
    let full = csv(&README_CHALLENGE);
    let short = csv(&README_CHALLENGE[..CH - 1]);
    for (input, set, stop) in [
        (full.as_str(), "challenge[0]=1", "SAssert"),
        (full.as_str(), "challenge[7]=4294967295", "SAssert"),
        (short.as_str(), "counter=1", "SIn"),
    ] {
        let mut args = vec![
            "run", &app, "--engine", "both", "--input", input, "--set", set,
        ];
        args.extend(LIMITS);
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{set}: {result:?}");
        for engine in ["mir", "emu"] {
            let line = format!("{engine}: stop {stop}");
            assert!(result.out.contains(&line), "{set}: {result:?}");
        }
    }
}
