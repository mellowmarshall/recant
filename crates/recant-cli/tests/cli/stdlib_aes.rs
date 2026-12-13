//! `std/aes.rc` (#2000): the FIPS 197 key-expansion run lines of the
//! module, the Appendix B and C.1 ciphertexts and their decryption, and
//! every key-schedule step, against `recant_workloads::aes128` on R-MIR and
//! PISA-T, without and with `--opt`, with round trips; zero erasure.

use crate::stdlib_fips::{LIMITS, Program, erased, module, named};
use crate::support::{csv, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_workloads::aes128;

/// FIPS 197 Appendix B: the cipher key, the input and the output.
const B: [&str; 3] = [
    "2b7e151628aed2a6abf7158809cf4f3c",
    "3243f6a8885a308d313198a2e0370734",
    "3925841d02dc09fbdc118597196a0b32",
];
/// FIPS 197 Appendix C.1: the AES-128 key, plaintext and ciphertext.
const C1: [&str; 3] = [
    "000102030405060708090a0b0c0d0e0f",
    "00112233445566778899aabbccddeeff",
    "69c4e0d86a7b0430d8cdb78070b4c55a",
];
/// The key-schedule round constants `rcon_1` to `rcon_10`.
const RCON: [u32; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

fn bytes(hex: &str) -> [u8; 16] {
    std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.iter().map(|&b| u32::from(b)).collect()
}

/// The eleven round keys of `key`, sixteen bytes each, as one word list.
fn round_keys(key: &str) -> Vec<u32> {
    words(aes128::expand_key(&bytes(key)).as_flattened())
}

fn holds(store: &[u32], part: &[u32]) -> bool {
    store.windows(part.len()).any(|w| w == part)
}

#[test]
fn stdlib_aes_fips_197_key_expansion_run_lines_on_both_engines() {
    let last = words(&bytes("d014f9a8c9ee2589e13f0cc8b6630ca6"));
    assert_eq!(round_keys(B[0])[160..], last);
    let path = module("aes.rc");
    let result = recant(&["check", &path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for opt in [None, Some("--opt")] {
        let mut args = vec!["test", &path, "--engine", "both"];
        args.extend(opt);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(
            result.out.contains("2/2 vectors passed (0 failed)"),
            "{result:?}"
        );
    }
    let lines = runs(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(lines.len(), 2);
    for (run, key) in lines.iter().zip([B[0], C1[0]]) {
        let Outcome::Ok(end) = &run.want else {
            panic!("{run:?}")
        };
        assert!(holds(&run.start, &words(&bytes(key))), "{key}");
        assert!(holds(end, &round_keys(key)), "{key}");
        let store = csv(&run.start);
        let mut args = vec!["run", &path, "--store", &store, "--engine", "both"];
        args.push("--round-trip");
        args.extend(LIMITS);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    }
    for (name, bits) in erased(&path) {
        assert_eq!(bits, 0, "{name}");
    }
}

const CIPHER: &str = "  with {
    let rk1: [u8; 176]
    let rk2: [u8; 176]
    cant lib::aes128_expand_key(&mut rk1, &k1)
    cant lib::aes128_expand_key(&mut rk2, &k2)
  } do {
    cant lib::aes128_encrypt_block(&mut p1, &rk1)
    cant lib::aes128_encrypt_block(&mut p2, &rk2)
    cant lib::aes128_decrypt_block(&mut c1, &rk1)
    cant lib::aes128_decrypt_block(&mut c2, &rk2)
  }";

#[test]
fn stdlib_aes_fips_197_ciphertexts_and_decryption_on_both_engines_with_and_without_opt() {
    for [key, plain, cipher] in [B, C1] {
        let (key, plain, cipher) = (bytes(key), bytes(plain), bytes(cipher));
        assert_eq!(aes128::encrypt_block(&key, &plain), cipher);
        assert_eq!(aes128::decrypt_block(&key, &cipher), plain);
    }
    let arrays = ["k1", "k2", "p1", "p2", "c1", "c2"].map(|name| (name, "u8", 16));
    let program = Program::new("aes.rc", &arrays, CIPHER);
    let start = [B[0], C1[0], B[1], C1[1], B[2], C1[2]].map(|hex| words(&bytes(hex)));
    for extra in [&[][..], &["--opt"]] {
        let out = program.round_trip(&start, extra);
        assert_eq!(named(&out, "p1"), words(&bytes(B[2])), "{out}");
        assert_eq!(named(&out, "p2"), words(&bytes(C1[2])), "{out}");
        assert_eq!(named(&out, "c1"), words(&bytes(B[1])), "{out}");
        assert_eq!(named(&out, "c2"), words(&bytes(C1[1])), "{out}");
    }
    let costs = erased(program.path());
    assert!(costs.len() >= 5, "{costs:?}");
    for (name, bits) in costs {
        assert_eq!(bits, 0, "{name}");
    }
}

#[test]
fn stdlib_aes_key_step_gives_each_round_key_and_recant_the_previous() {
    let mut program = Program::new(
        "aes.rc",
        &[("k", "u8", 16), ("rcon", "u8", 1)],
        "  cant lib::aes128_key_step(&mut k, &rcon[0])",
    );
    let mut cases = Vec::new();
    for key in [B[0], C1[0]] {
        let rk = round_keys(key);
        for (r, rcon) in RCON.iter().enumerate() {
            let before = rk[16 * r..16 * r + 16].to_vec();
            let after = rk[16 * r + 16..16 * r + 32].to_vec();
            cases.push((vec![before, vec![*rcon]], vec![after, vec![*rcon]]));
        }
    }
    program.expect(&cases);
    program.verify();
}
