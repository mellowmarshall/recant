//! `std/hmac.rc` (#2183): HMAC-SHA-256 against `recant_workloads::hmac` bit
//! for bit on R-MIR and PISA-T. Tier 1 runs the inner data block
//! `hmac_data_block` for every supported length 1 to 55 (and 1 to 4 with a
//! one-word message) against `recant_workloads::sha256::pad` as run lines,
//! forward and backward, with and without `--opt`; the const references on
//! every Tier 2 case (RFC 4231 cases 1 to 5 are the first five); the SAssert
//! stops on a length of 0, 56 or more than `4 N`, on a nonzero tag and on a
//! nonzero `ok`; and docs, lint, format and zero erasure. Tier 2 runs the
//! whole HMAC through `recant run` with round trips: RFC 4231
//! cases 1 to 5 (the ones with a key of at most 64 bytes), the shortest and
//! the longest message, both sides of the word boundary at 52 bytes, an
//! empty key, a key of exactly 64 bytes, random keys and messages, and the
//! longest message of a one-word buffer; and `hmac_sha256_verify` accepts
//! a tag and refuses it with one bit changed. One HMAC takes about 965,000
//! PISA-T steps, four SHA-256 compressions forward and back, so the full
//! HMAC does not run with `--opt` here; `app_authenticator.rs` runs it once
//! with `--opt`.

#[cfg(feature = "opt-in")]
use crate::stdlib_fips::named;
use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::{hmac, sha256};

/// Words of the message buffer of the generated HMAC programs: 55 bytes.
const N: usize = 14;
/// The longest supported message in bytes.
const MAX_LEN: usize = 55;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// The big-endian words of `bytes`, the last one padded with zero bytes.
fn be_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_be_bytes(w)
        })
        .collect()
}

/// One HMAC case: a key of at most 64 bytes and a message buffer of `n`
/// words whose first `len` bytes are the message. The bytes past `len` are
/// not zero, so the module must mask them.
struct Mac {
    key: Vec<u8>,
    buf: Vec<u8>,
    len: usize,
    n: usize,
}

impl Mac {
    fn new(key: Vec<u8>, msg: &[u8], n: usize, g: &mut Lcg) -> Mac {
        let mut buf = msg.to_vec();
        buf.extend(g.bytes(4 * n - msg.len()));
        Mac {
            key,
            buf,
            len: msg.len(),
            n,
        }
    }

    fn k0(&self) -> Vec<u32> {
        be_words(&hmac::key_block(&self.key))
    }

    fn msg(&self) -> Vec<u32> {
        be_words(&self.buf)
    }

    fn tag(&self) -> Vec<u32> {
        be_words(&hmac::hmac_sha256(&self.key, &self.buf[..self.len]))
    }
}

/// The Tier 2 cases: RFC 4231 cases 1 to 5, then the edges, then random
/// keys and messages, then the longest message of a one-word buffer.
fn macs() -> Vec<Mac> {
    let mut g = Lcg(2183);
    let mut out = vec![
        Mac::new(vec![0x0b; 20], b"Hi There", N, &mut g),
        Mac::new(b"Jefe".to_vec(), b"what do ya want for nothing?", N, &mut g),
        Mac::new(vec![0xaa; 20], &[0xdd; 50], N, &mut g),
        Mac::new((1..=25).collect(), &[0xcd; 50], N, &mut g),
        Mac::new(vec![0x0c; 20], b"Test With Truncation", N, &mut g),
    ];
    for (klen, len) in [(64, 1), (33, MAX_LEN), (0, 44), (64, 52), (17, 53), (1, 2)] {
        let key = g.bytes(klen);
        let msg = g.bytes(len);
        out.push(Mac::new(key, &msg, N, &mut g));
    }
    for _ in 0..2 {
        let klen = (g.next() % 65) as usize;
        let len = 1 + (g.next() % MAX_LEN as u32) as usize;
        let key = g.bytes(klen);
        let msg = g.bytes(len);
        out.push(Mac::new(key, &msg, N, &mut g));
    }
    let key = g.bytes(64);
    let msg = g.bytes(4);
    out.push(Mac::new(key, &msg, 1, &mut g));
    out
}

/// `hmac_sha256::<n>` on the arrays `k0`, `msg`, `len` and `tag`.
fn hmac_program(n: usize) -> Program {
    Program::new(
        "hmac.rc",
        &[
            ("secret k0", "u32", 16),
            ("msg", "u32", n),
            ("len", "u32", 1),
            ("tag", "u32", 8),
        ],
        &format!("  cant lib::hmac_sha256::<{n}>(&k0, &msg, &len[0], &mut tag)"),
    )
}

/// `hmac_sha256_verify::<N>` on the arrays `k0`, `msg`, `len`, `tag` and
/// `ok`.
fn verify_program() -> Program {
    Program::new(
        "hmac.rc",
        &[
            ("secret k0", "u32", 16),
            ("msg", "u32", N),
            ("len", "u32", 1),
            ("tag", "u32", 8),
            ("ok", "u32", 1),
        ],
        &format!("  cant lib::hmac_sha256_verify::<{N}>(&k0, &msg, &len[0], &tag, &mut ok[0])"),
    )
}

/// `hmac_data_block::<n>` on the arrays `msg`, `len` and `blk`.
fn block_program(n: usize) -> Program {
    Program::new(
        "hmac.rc",
        &[
            ("msg", "u32", n),
            ("len", "u32", 1),
            ("secret blk", "u32", 16),
        ],
        &format!("  cant lib::hmac_data_block::<{n}>(&msg, &len[0], &mut blk)"),
    )
}

/// The inner data block of `len` bytes of `buf` from `recant_workloads`:
/// the second padded SHA-256 block of a key block and the message.
fn data_block(buf: &[u8], len: usize) -> Vec<u32> {
    let mut inner = vec![0u8; 64];
    inner.extend(&buf[..len]);
    let blocks = sha256::pad(&inner);
    assert_eq!(blocks.len(), 2, "{len} bytes fit one data block");
    be_words(&blocks[1])
}

#[test]
fn stdlib_hmac_data_block_matches_recant_workloads_for_every_length_with_and_without_opt() {
    let mut g = Lcg(55);
    for (n, lens) in [(N, 1..=MAX_LEN), (1, 1..=4)] {
        let mut program = block_program(n);
        let cases: Vec<Case> = lens
            .map(|len| {
                let buf = g.bytes(4 * n);
                let before = vec![be_words(&buf), vec![len as u32], vec![0; 16]];
                let after = vec![be_words(&buf), vec![len as u32], data_block(&buf, len)];
                (before, after)
            })
            .collect();
        program.expect(&cases);
        program.verify();
    }
}

#[test]
fn stdlib_hmac_stops_on_an_unsupported_length_or_a_nonzero_output() {
    let mut g = Lcg(7);
    let k0 = be_words(&g.bytes(64));
    let msg = be_words(&g.bytes(4 * N));
    let zero = vec![0; 8];
    let program = hmac_program(N);
    for len in [0, MAX_LEN as u32 + 1, u32::MAX] {
        let start = vec![k0.clone(), msg.clone(), vec![len], zero.clone()];
        program.stops(&start, &[], "SAssert");
        program.stops(&start, &["--backward"], "SAssert");
    }
    let mut tag = zero.clone();
    tag[7] = 1;
    program.stops(&[k0.clone(), msg.clone(), vec![8], tag], &[], "SAssert");
    let one = hmac_program(1);
    let start = vec![k0.clone(), vec![msg[0]], vec![5], zero.clone()];
    one.stops(&start, &[], "SAssert");
    one.stops(&start, &["--backward"], "SAssert");
    let verify = verify_program();
    for len in [0, MAX_LEN as u32 + 1] {
        let start = vec![k0.clone(), msg.clone(), vec![len], zero.clone(), vec![0]];
        verify.stops(&start, &[], "SAssert");
        verify.stops(&start, &["--backward"], "SAssert");
    }
    let start = vec![k0, msg, vec![8], zero, vec![1]];
    verify.stops(&start, &[], "SAssert");
    let blocks = block_program(N);
    for len in [0, MAX_LEN as u32 + 1, u32::MAX] {
        let start = vec![be_words(&g.bytes(4 * N)), vec![len], vec![0; 16]];
        blocks.stops(&start, &[], "SAssert");
        blocks.stops(&start, &["--backward"], "SAssert");
    }
}

#[test]
fn stdlib_hmac_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/hmac.rc\" as lib\n".to_owned();
    for m in macs() {
        source += &format!(
            "const assert lib::hmac_sha256_ref::<{}>({:?}, {:?}, {}) == {:?}\n",
            m.n,
            m.k0(),
            m.msg(),
            m.len,
            m.tag()
        );
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-hmac-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_hmac_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("hmac.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let mut procedures = erased(hmac_program(N).path());
    procedures.extend(erased(verify_program().path()));
    for name in [
        "hmac_data_block",
        "hmac_sha256_keep",
        "hmac_sha256",
        "hmac_sha256_verify",
        "sha256_compress_ct",
        "sha256_schedule_ct",
        "sha256_round_ct",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_hmac_matches_recant_workloads_on_both_engines() {
    let macs = macs();
    let rfc4231_tag_5 = [0xa3b6_1674, 0x7310_0ee0, 0x6e0c_796c, 0x2955_552b];
    assert_eq!(macs[4].tag()[..4], rfc4231_tag_5);
    assert_eq!(macs[5].len, 1);
    assert_eq!(macs[6].len, MAX_LEN);
    assert!(macs[5].key.len() == 64 && macs[7].key.is_empty());
    let (full, one) = (hmac_program(N), hmac_program(1));
    for m in &macs {
        let program = if m.n == N { &full } else { &one };
        let start = vec![m.k0(), m.msg(), vec![m.len as u32], vec![0; 8]];
        let out = program.round_trip(&start, &[]);
        assert_eq!(
            named(&out, "tag"),
            m.tag(),
            "key {:?}, len {}",
            m.key,
            m.len
        );
    }
    let verify = verify_program();
    for m in [&macs[0], &macs[6]] {
        for (bit, ok) in [(None, 1), (Some(0), 0), (Some(255), 0)] {
            let mut tag = m.tag();
            if let Some(b) = bit {
                tag[b / 32] ^= 1 << (b % 32);
            }
            let start = vec![m.k0(), m.msg(), vec![m.len as u32], tag, vec![0]];
            let out = verify.round_trip(&start, &[]);
            assert_eq!(named(&out, "ok"), [ok], "len {}, bit {bit:?}", m.len);
        }
    }
}
